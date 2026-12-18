package io.kojira.nosnya

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.net.Uri
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.roundToInt
import uniffi.nosnya_core.encodeWebp

/** Image compression presets (setting `imageCompression`, iOS Compression). */
enum class Compression(val maxPixel: Int?, val quality: Float) {
    Low(1024, 70f), Medium(1600, 80f), High(2560, 88f), Original(null, 92f);

    companion object {
        fun of(setting: Int): Compression = entries.getOrElse(setting) { Medium }
    }
}

/**
 * Photos to post (iOS ImageCompressor): decoded straight to the preset size, so a
 * large photo never becomes a full bitmap; EXIF orientation applied; encoded to
 * WebP in Rust. No EXIF / GPS is copied. GIFs are sent as they are (animation).
 * Pixels are converted to sRGB (Android exposes no ICC bytes for a wide-gamut
 * bitmap to embed).
 */
object ImageCompressor {
    /** (bytes, mime) to upload, or null when the image cannot be read. */
    fun compress(resolver: ContentResolver, uri: Uri, mime: String?, level: Compression): Pair<ByteArray, String>? {
        if (mime == "image/gif") return resolver.openInputStream(uri)?.use { it.readBytes() }?.let { it to "image/gif" }
        val bitmap = decode(resolver, uri, level.maxPixel, unpremultiplied = true) ?: return null
        try {
            val webp = encodeWebp(rgba(bitmap), bitmap.width.toUInt(), bitmap.height.toUInt(), level.quality, ByteArray(0))
            return webp to "image/webp"
        } finally {
            bitmap.recycle()
        }
    }

    /** Unpremultiplied RGBA bytes (what the WebP encoder takes). */
    private fun rgba(b: Bitmap): ByteArray {
        if (!b.isPremultiplied || !b.hasAlpha()) {
            val buf = ByteBuffer.allocate(b.byteCount)
            b.copyPixelsToBuffer(buf)
            return buf.array()
        }
        // getPixels gives unpremultiplied ARGB ints
        val px = IntArray(b.width * b.height)
        b.getPixels(px, 0, b.width, 0, 0, b.width, b.height)
        val out = ByteArray(px.size * 4)
        for (i in px.indices) {
            val c = px[i]
            out[i * 4] = (c shr 16).toByte()
            out[i * 4 + 1] = (c shr 8).toByte()
            out[i * 4 + 2] = c.toByte()
            out[i * 4 + 3] = (c ushr 24).toByte()
        }
        return out
    }

    /**
     * Decodes with the long side at most `maxPixel` (null: full size), in sRGB,
     * as a software ARGB_8888 bitmap (RGBA bytes in memory).
     */
    fun decode(resolver: ContentResolver, uri: Uri, maxPixel: Int?, unpremultiplied: Boolean = false): Bitmap? = runCatching {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
            val w = info.size.width
            val h = info.size.height
            val long = max(w, h)
            if (maxPixel != null && long > maxPixel) {
                val s = maxPixel.toFloat() / long
                decoder.setTargetSize(max(1, (w * s).roundToInt()), max(1, (h * s).roundToInt()))
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            // the decoder cannot scale unpremultiplied pixels: a scaled image is un-premultiplied by rgba()
            decoder.isUnpremultipliedRequired = unpremultiplied && !(maxPixel != null && long > maxPixel)
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        }
    }.getOrNull()?.let { b ->
        if (b.config == Bitmap.Config.ARGB_8888) b else b.copy(Bitmap.Config.ARGB_8888, false).also { b.recycle() }
    }
}
