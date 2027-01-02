package io.kojira.nosnya

import android.content.ContentResolver
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import uniffi.nosnya_core.emojiPicture
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.nio.ByteBuffer

/** Pictures chosen for a new emoji. Off the main thread. */
object EmojiPictures {
    private const val SIDE = 256
    private const val MAX_FILE = 50 * 1024 * 1024

    /** what can be chosen from the files; HEIC and JPEG are drawn again as WebP */
    val MIMES = arrayOf("image/png", "image/gif", "image/webp", "image/jpeg", "image/heic", "image/heif")

    /**
     * The file to upload, without metadata. A moving one stays as it is; a large
     * still one is made small, and keeps its transparent parts.
     */
    fun read(resolver: ContentResolver, uri: Uri): ByteArray {
        val raw = runCatching { resolver.openInputStream(uri)?.use { it.readNBytesUpTo(MAX_FILE + 1) } }.getOrNull() ?: error(EMOJI_UNREADABLE)
        if (raw.size > MAX_FILE) error(EMOJI_TOO_LARGE)
        val picture = emojiPicture(raw)
        if (!picture.redraw) return picture.data
        val small = ImageCompressor.decode(ImageDecoder.createSource(ByteBuffer.wrap(raw)), SIDE) ?: error(EMOJI_UNREADABLE)
        val webp = runCatching { ImageCompressor.webp(small, Compression.Original) }.getOrNull() ?: error(EMOJI_UNREADABLE)
        small.recycle()
        return emojiPicture(webp).data
    }

    // InputStream.readNBytes needs API 33
    private fun InputStream.readNBytesUpTo(max: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val part = ByteArray(64 * 1024)
        while (out.size() < max) {
            val n = read(part, 0, minOf(part.size, max - out.size()))
            if (n < 0) break
            out.write(part, 0, n)
        }
        return out.toByteArray()
    }

    /** A name for the emoji from that of its file. */
    fun name(resolver: ContentResolver, uri: Uri): String {
        val file = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        }.getOrNull() ?: return ""
        return file.substringBeforeLast('.').replace(Regex("[^A-Za-z0-9_]+"), "_").take(64)
    }
}
