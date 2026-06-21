package com.local.mimo

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import java.util.UUID

private const val MAX_BOOK_BYTES = 200L * 1024L * 1024L
private const val STALE_IMPORT_MILLIS = 24L * 60L * 60L * 1000L

class DocumentImporter(private val context: Context) {
  private val stagingRoot = File(context.cacheDir, "book-imports")

  fun stage(uri: Uri): String {
    cleanupStaleImports()
    val displayName = displayName(uri)
    val extension = displayName.substringAfterLast('.', "").lowercase()
    require(extension.isEmpty() || extension == "txt" || extension == "epub") { "Only TXT and EPUB files are supported" }

    val directory = File(stagingRoot, UUID.randomUUID().toString())
    check(directory.mkdirs()) { "Unable to create the import staging directory" }
    val destination = File(directory, safeFileName(displayName))

    try {
      context.contentResolver.openInputStream(uri).use { input ->
        checkNotNull(input) { "Unable to open the selected document" }
        destination.outputStream().use { output ->
          val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
          var total = 0L
          while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            total += count
            if (total > MAX_BOOK_BYTES) throw IOException("Book file cannot exceed 200 MiB")
            output.write(buffer, 0, count)
          }
        }
      }
      return destination.absolutePath
    } catch (error: Exception) {
      directory.deleteRecursively()
      throw error
    }
  }

  private fun displayName(uri: Uri): String {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
      if (cursor.moveToFirst()) {
        val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        if (index >= 0) cursor.getString(index)?.takeIf { it.isNotBlank() }?.let { return it }
      }
    }
    return uri.lastPathSegment?.substringAfterLast('/') ?: "selected-book"
  }

  private fun safeFileName(name: String): String {
    val leaf = File(name).name.replace(Regex("[\\\\/:*?\"<>|]"), "_")
    return leaf.take(180).ifBlank { "selected-book" }
  }

  private fun cleanupStaleImports() {
    if (!stagingRoot.exists()) return
    val cutoff = System.currentTimeMillis() - STALE_IMPORT_MILLIS
    stagingRoot.listFiles()?.filter { it.lastModified() < cutoff }?.forEach { it.deleteRecursively() }
  }
}
