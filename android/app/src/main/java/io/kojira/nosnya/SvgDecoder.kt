package io.kojira.nosnya

import android.graphics.Bitmap
import coil3.ImageLoader
import coil3.asImage
import coil3.decode.DecodeResult
import coil3.decode.Decoder
import coil3.fetch.SourceFetchResult
import coil3.request.Options
import coil3.size.pxOrElse
import java.nio.ByteBuffer
import okio.ByteString.Companion.encodeUtf8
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
        val side = maxOf(options.size.width.pxOrElse { DEFAULT_PX }, options.size.height.pxOrElse { DEFAULT_PX })
        val rgba = renderSvg(bytes, side.toUInt()) ?: return null
        // core pixels are premultiplied RGBA, which is ARGB_8888's layout in memory
        val bitmap = Bitmap.createBitmap(rgba.width.toInt(), rgba.height.toInt(), Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(rgba.pixels))
        return DecodeResult(bitmap.asImage(), isSampled = true)
    }

    class Factory : Decoder.Factory {
        override fun create(result: SourceFetchResult, options: Options, imageLoader: ImageLoader): Decoder? {
            val peek = result.source.source().peek()
            peek.request(HEAD_BYTES)
            val head = peek.buffer.snapshot(minOf(HEAD_BYTES, peek.buffer.size).toInt()).toAsciiLowercase()
            return if (head.indexOf(SVG_TAG) >= 0 || head.indexOf(XML_TAG) >= 0) SvgDecoder(result, options) else null
        }
    }

    private companion object {
        const val HEAD_BYTES = 1024L
        /** when the view gives no size (iOS asks for the size it shows at) */
        const val DEFAULT_PX = 512
        val SVG_TAG = "<svg".encodeUtf8()
        val XML_TAG = "<?xml".encodeUtf8()
    }
}
