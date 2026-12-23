package io.kojira.nosnya

import android.graphics.Bitmap
import coil3.ImageLoader
import coil3.asImage
import coil3.decode.DecodeResult
import coil3.decode.Decoder
import coil3.fetch.SourceFetchResult
import coil3.getExtra
import coil3.request.Options
import coil3.size.pxOrElse
import java.nio.ByteBuffer
import okio.BufferedSource
import uniffi.nosnya_core.Rgba
import uniffi.nosnya_core.renderSvg

/**
 * SVG pictures (the platform decoders cannot read them), rendered by the core
 * (resvg, nothing external loaded), as iOS ImageLoader.svg: a file whose first
 * 1 KB has "<svg" or "<?xml" is drawn to fit the size it is laid out at.
 */
class SvgDecoder(private val result: SourceFetchResult, private val options: Options) : Decoder {
    override suspend fun decode(): DecodeResult? {
        // read a peek: when the core cannot draw it, the next decoder still gets the whole file
        val bytes = result.source.source().peek().readByteArray()
        val laidOut = maxOf(options.size.width.pxOrElse { DEFAULT_PX }, options.size.height.pxOrElse { DEFAULT_PX })
        val side = if (options.getExtra(OPENED_FULL_SCREEN)) minOf(laidOut, FIRST_PX) else laidOut
        val bitmap = renderSvg(bytes, side.toUInt())?.toBitmap() ?: return null
        return DecodeResult(bitmap.asImage(), isSampled = true)
    }

    class Factory : Decoder.Factory {
        override fun create(result: SourceFetchResult, options: Options, imageLoader: ImageLoader): Decoder? =
            if (isSvg(result.source.source())) SvgDecoder(result, options) else null
    }

    private companion object {
        /** when the view gives no size (iOS asks for the size it shows at) */
        const val DEFAULT_PX = 512
    }
}

private const val HEAD_BYTES = 1024L

/** Whether a picture file is an SVG, from its start; nothing is taken from `source` (iOS ImageLoader.isSVG). */
fun isSvg(source: BufferedSource): Boolean {
    val peek = source.peek()
    peek.request(HEAD_BYTES)
    val head = peek.buffer.snapshot(minOf(HEAD_BYTES, peek.buffer.size).toInt()).utf8().lowercase()
    // a photo may have XML in its metadata
    if (head.firstOrNull { !it.isWhitespace() && it != '\uFEFF' } != '<') return false
    return "<svg" in head || "<?xml" in head
}

/** Core pixels are premultiplied RGBA, which is ARGB_8888's layout in memory. */
fun Rgba.toBitmap(): Bitmap {
    val bitmap = Bitmap.createBitmap(width.toInt(), height.toInt(), Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
    return bitmap
}
