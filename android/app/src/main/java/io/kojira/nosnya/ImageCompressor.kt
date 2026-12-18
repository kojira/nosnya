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
            val buf = ByteBuffer.allocate(bitmap.byteCount)
            bitmap.copyPixelsToBuffer(buf)
            val webp = encodeWebp(buf.array(), bitmap.width.toUInt(), bitmap.height.toUInt(), level.quality, ByteArray(0))
            return webp to "image/webp"
        } finally {
            bitmap.recycle()
        }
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
            decoder.isUnpremultipliedRequired = unpremultiplied
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        }
    }.getOrNull()?.let { b ->
        if (b.config == Bitmap.Config.ARGB_8888) b else b.copy(Bitmap.Config.ARGB_8888, false).also { b.recycle() }
    }
}
