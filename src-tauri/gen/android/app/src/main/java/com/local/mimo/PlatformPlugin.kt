package com.local.mimo

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.activity.result.ActivityResult
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

private const val KEY_ALIAS = "mimo-reader-master"
private const val PREFS_NAME = "mimo_secure_credentials"
private const val ANDROID_KEYSTORE = "AndroidKeyStore"
private const val AES_GCM = "AES/GCM/NoPadding"
private const val GCM_TAG_BITS = 128

@InvokeArg
class CredentialArgs {
  lateinit var account: String
  var value: String? = null
}

@InvokeArg
class AudioDataArgs {
  lateinit var data: String
}

@InvokeArg
class AudioSegmentArgs {
  var index: Int = 0
}

@InvokeArg
class AudioSpeedArgs {
  var speed: Float = 1.0f
}

@TauriPlugin
class PlatformPlugin(private val activity: Activity) : Plugin(activity) {
  private val prefs by lazy {
    activity.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
  }
  private val audioEngine by lazy {
    MimoAudioEngine(
      activity,
      onSegment = { index -> trigger("segmentChanged", JSObject().apply { put("index", index) }) },
      onEnded = { trigger("playbackEnded", JSObject()) },
    )
  }

  @Command
  fun audioPlay(invoke: Invoke) {
    requestNotificationPermissionIfNeeded()
    audioEngine.play(resolve(invoke), reject(invoke, "Unable to start playback"))
  }

  @Command
  fun audioPause(invoke: Invoke) {
    audioEngine.pause(resolve(invoke), reject(invoke, "Unable to pause playback"))
  }

  @Command
  fun audioClear(invoke: Invoke) {
    audioEngine.clear(resolve(invoke), reject(invoke, "Unable to clear playback"))
  }

  @Command
  fun audioPushBase64(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(AudioDataArgs::class.java)
      audioEngine.pushBase64(args.data, resolve(invoke), reject(invoke, "Unable to queue audio"))
    } catch (ex: Exception) {
      invoke.reject("Invalid audio data", "audio.data", ex)
    }
  }

  @Command
  fun audioMarkSegment(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(AudioSegmentArgs::class.java)
      audioEngine.markSegment(args.index, resolve(invoke), reject(invoke, "Unable to mark audio segment"))
    } catch (ex: Exception) {
      invoke.reject("Invalid segment marker", "audio.segment", ex)
    }
  }

  @Command
  fun audioFinish(invoke: Invoke) {
    audioEngine.finish(resolve(invoke), reject(invoke, "Unable to finish the playback queue"))
  }

  @Command
  fun audioSetSpeed(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(AudioSpeedArgs::class.java)
      require(args.speed in 0.5f..3.0f) { "Playback speed is out of range" }
      audioEngine.setSpeed(args.speed, resolve(invoke), reject(invoke, "Unable to change playback speed"))
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "Invalid playback speed", "audio.speed", ex)
    }
  }

  @Command
  fun pickBook(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = "*/*"
      putExtra(
        Intent.EXTRA_MIME_TYPES,
        arrayOf("text/plain", "application/epub+zip", "application/octet-stream")
      )
    }
    startActivityForResult(invoke, intent, "pickBookResult")
  }

  @ActivityCallback
  fun pickBookResult(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode == Activity.RESULT_CANCELED) {
      invoke.resolve(JSObject().apply { put("path", JSONObject.NULL) })
      return
    }
    if (result.resultCode != Activity.RESULT_OK) {
      invoke.reject("Unable to select the book", "book.pick")
      return
    }

    try {
      val uri = result.data?.data
      if (uri == null) {
        invoke.reject("The document picker did not return a file", "book.uri")
        return
      }
      val path = DocumentImporter(activity).stage(uri)
      invoke.resolve(JSObject().apply { put("path", path) })
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "Unable to import the selected book", "book.import", ex)
    }
  }

  @Command
  fun credentialGet(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(CredentialArgs::class.java)
      val encrypted = prefs.getString(preferenceKey(args.account), null)
      val result = JSObject()

      if (encrypted == null) {
        result.put("value", JSONObject.NULL)
      } else {
        result.put("value", decrypt(encrypted))
      }

      invoke.resolve(result)
    } catch (ex: Exception) {
      invoke.reject("Failed to read credential", "credential.get", ex)
    }
  }

  @Command
  fun credentialSet(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(CredentialArgs::class.java)
      val value = args.value
      if (value.isNullOrEmpty()) {
        invoke.reject("Credential value is required", "credential.value")
        return
      }

      prefs.edit()
        .putString(preferenceKey(args.account), encrypt(value))
        .apply()
      invoke.resolve()
    } catch (ex: Exception) {
      invoke.reject("Failed to store credential", "credential.set", ex)
    }
  }

  @Command
  fun credentialDelete(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(CredentialArgs::class.java)
      prefs.edit().remove(preferenceKey(args.account)).apply()
      invoke.resolve()
    } catch (ex: Exception) {
      invoke.reject("Failed to delete credential", "credential.delete", ex)
    }
  }

  private fun encrypt(value: String): String {
    val cipher = Cipher.getInstance(AES_GCM)
    cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
    val iv = cipher.iv
    val cipherText = cipher.doFinal(value.toByteArray(StandardCharsets.UTF_8))

    val payload = JSONObject()
    payload.put("iv", Base64.encodeToString(iv, Base64.NO_WRAP))
    payload.put("ciphertext", Base64.encodeToString(cipherText, Base64.NO_WRAP))
    return payload.toString()
  }

  private fun decrypt(payload: String): String {
    val json = JSONObject(payload)
    val iv = Base64.decode(json.getString("iv"), Base64.NO_WRAP)
    val cipherText = Base64.decode(json.getString("ciphertext"), Base64.NO_WRAP)
    val cipher = Cipher.getInstance(AES_GCM)
    cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
    return String(cipher.doFinal(cipherText), StandardCharsets.UTF_8)
  }

  private fun getOrCreateKey(): SecretKey {
    val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE)
    keyStore.load(null)

    val existing = keyStore.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry
    if (existing != null) {
      return existing.secretKey
    }

    val keyGenerator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
    val spec = KeyGenParameterSpec.Builder(
      KEY_ALIAS,
      KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    )
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setRandomizedEncryptionRequired(true)
      .setKeySize(256)
      .build()

    keyGenerator.init(spec)
    return keyGenerator.generateKey()
  }

  private fun preferenceKey(account: String): String {
    val digest = MessageDigest.getInstance("SHA-256")
      .digest(account.toByteArray(StandardCharsets.UTF_8))
    return "credential_" + Base64.encodeToString(digest, Base64.NO_WRAP)
  }

  private fun resolve(invoke: Invoke): () -> Unit = { invoke.resolve() }

  private fun reject(invoke: Invoke, message: String): (Exception) -> Unit = { error ->
    invoke.reject(message, "audio.playback", error)
  }

  private fun requestNotificationPermissionIfNeeded() {
    if (
      Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      ContextCompat.checkSelfPermission(activity, android.Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(
        activity,
        arrayOf(android.Manifest.permission.POST_NOTIFICATIONS),
        7012,
      )
    }
  }
}
