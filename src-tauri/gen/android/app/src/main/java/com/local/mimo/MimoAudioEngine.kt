package com.local.mimo

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.util.Base64
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import java.io.File
import java.io.RandomAccessFile
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

private const val SAMPLE_RATE = 24_000
private const val CHANNELS = 1
private const val BITS_PER_SAMPLE = 16

class MimoAudioEngine(
  context: Context,
  private val onSegment: (Int) -> Unit,
  private val onEnded: () -> Unit,
) {
  private val appContext = context.applicationContext
  private val queueDir = File(appContext.cacheDir, "native-audio-queue").apply { mkdirs() }
  private val executor = Executors.newSingleThreadExecutor()
  private val controllerFuture = MediaController.Builder(
    appContext,
    SessionToken(appContext, ComponentName(appContext, MimoPlaybackService::class.java))
  ).buildAsync()
  private var current: SegmentWriter? = null
  private var shouldPlay = false
  private var listenerAttached = false

  fun play(success: () -> Unit, failure: (Exception) -> Unit) = submit(success, failure) { controller ->
    shouldPlay = true
    controller.prepare()
    controller.play()
  }

  fun pause(success: () -> Unit, failure: (Exception) -> Unit) = submit(success, failure) { controller ->
    shouldPlay = false
    controller.pause()
  }

  fun clear(success: () -> Unit, failure: (Exception) -> Unit) = submit(success, failure) { controller ->
    current?.discard()
    current = null
    shouldPlay = false
    controller.stop()
    controller.clearMediaItems()
    queueDir.listFiles()?.forEach { it.delete() }
  }

  fun markSegment(index: Int, success: () -> Unit, failure: (Exception) -> Unit) =
    submit(success, failure) { controller ->
      finalizeCurrent(controller)
      current = SegmentWriter(File(queueDir, "${UUID.randomUUID()}-$index.wav"), index)
    }

  fun pushBase64(data: String, success: () -> Unit, failure: (Exception) -> Unit) =
    submit(success, failure) {
      val writer = checkNotNull(current) { "Audio data arrived before a segment marker" }
      writer.append(Base64.decode(data, Base64.DEFAULT))
    }

  fun finish(success: () -> Unit, failure: (Exception) -> Unit) = submit(success, failure) { controller ->
    finalizeCurrent(controller)
  }

  fun setSpeed(speed: Float, success: () -> Unit, failure: (Exception) -> Unit) =
    submit(success, failure) { controller -> controller.setPlaybackSpeed(speed) }

  private fun finalizeCurrent(controller: MediaController) {
    val writer = current ?: return
    current = null
    val file = writer.finish()
    val item = MediaItem.Builder()
      .setMediaId(writer.index.toString())
      .setUri(Uri.fromFile(file))
      .setMediaMetadata(
        MediaMetadata.Builder()
          .setTitle("声笺 · 第 ${writer.index + 1} 段")
          .setArtist("声笺")
          .build()
      )
      .build()
    controller.addMediaItem(item)
    controller.prepare()
    if (shouldPlay) controller.play()
  }

  private fun submit(
    success: () -> Unit,
    failure: (Exception) -> Unit,
    action: (MediaController) -> Unit,
  ) {
    executor.execute {
      try {
        val controller = controllerFuture.get(10, TimeUnit.SECONDS)
        attachListener(controller)
        action(controller)
        success()
      } catch (error: Exception) {
        failure(error)
      }
    }
  }

  private fun attachListener(controller: MediaController) {
    if (listenerAttached) return
    listenerAttached = true
    controller.addListener(object : Player.Listener {
      override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
        mediaItem?.mediaId?.toIntOrNull()?.let(onSegment)
      }

      override fun onPlaybackStateChanged(playbackState: Int) {
        if (playbackState == Player.STATE_ENDED) onEnded()
      }
    })
  }

  private class SegmentWriter(val file: File, val index: Int) {
    private val output = RandomAccessFile(file, "rw").apply {
      setLength(0)
      write(ByteArray(44))
    }
    private var pcmBytes = 0L

    fun append(bytes: ByteArray) {
      output.write(bytes)
      pcmBytes += bytes.size
    }

    fun finish(): File {
      output.seek(0)
      output.write(wavHeader(pcmBytes))
      output.close()
      return file
    }

    fun discard() {
      output.close()
      file.delete()
    }

    private fun wavHeader(dataSize: Long): ByteArray {
      val byteRate = SAMPLE_RATE * CHANNELS * BITS_PER_SAMPLE / 8
      val blockAlign = CHANNELS * BITS_PER_SAMPLE / 8
      return ByteArray(44).also { header ->
        fun text(offset: Int, value: String) = value.forEachIndexed { i, char -> header[offset + i] = char.code.toByte() }
        fun little(offset: Int, value: Long, bytes: Int) = repeat(bytes) { i -> header[offset + i] = (value shr (i * 8)).toByte() }
        text(0, "RIFF")
        little(4, dataSize + 36, 4)
        text(8, "WAVE")
        text(12, "fmt ")
        little(16, 16, 4)
        little(20, 1, 2)
        little(22, CHANNELS.toLong(), 2)
        little(24, SAMPLE_RATE.toLong(), 4)
        little(28, byteRate.toLong(), 4)
        little(32, blockAlign.toLong(), 2)
        little(34, BITS_PER_SAMPLE.toLong(), 2)
        text(36, "data")
        little(40, dataSize, 4)
      }
    }
  }
}
