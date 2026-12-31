package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.drawable.AnimationDrawable
import android.graphics.drawable.BitmapDrawable
import coil3.ImageLoader
import coil3.asImage
import coil3.decode.DecodeResult
import coil3.decode.Decoder
import coil3.fetch.SourceFetchResult
import coil3.request.Options
import coil3.size.pxOrElse
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.util.zip.CRC32
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt
import okio.ByteString.Companion.encodeUtf8

/**
 * Animated PNG (ImageDecoder shows only its first frame), with the frame budget of
 * iOS ImageLoader.animation: at most 90 frames (skipping evenly) and about 12 MB of
 * bitmaps (24 MB when shown at 1024 px or more), smaller frames for long animations.
 * Each frame is cut out as a plain PNG, decoded by the platform and composed as the
 * APNG spec says (dispose / blend).
 */
class ApngDecoder(private val result: SourceFetchResult, private val options: Options) : Decoder {
    override suspend fun decode(): DecodeResult? {
        // read a peek: when this is not a usable APNG, the next decoder still gets the whole file
        val bytes = result.source.source().peek().readByteArray()
        val png = parse(bytes) ?: return null
        val count = png.frames.size
        val maxPixel = max(options.size.width.pxOrElse { max(png.width, png.height) }, options.size.height.pxOrElse { max(png.width, png.height) })
        val budget = if (maxPixel >= 1024) 24_000_000 else 12_000_000
        val stride = ceil(count / MAX_FRAMES.toDouble()).toInt().coerceAtLeast(1)
        val used = (count + stride - 1) / stride
        val side = min(maxPixel, sqrt(budget / 4.0 / used).toInt())
        if (side < 48) return null
        val scale = min(1.0, side.toDouble() / max(png.width, png.height))
        val outW = (png.width * scale).roundToInt().coerceAtLeast(1)
        val outH = (png.height * scale).roundToInt().coerceAtLeast(1)

        val canvasBitmap = Bitmap.createBitmap(png.width, png.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(canvasBitmap)
        val source = Paint().apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC) }
        val over = Paint()
        val clear = Paint().apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.CLEAR) }
        val anim = AnimationDrawable().apply { isOneShot = false }
        val res = options.context.resources
        var shown: Bitmap? = null
        var shownDelay = 0.0
        png.frames.forEachIndexed { i, f ->
            val area = Rect(f.x, f.y, f.x + f.width, f.y + f.height)
            val before = if (f.dispose == DISPOSE_PREVIOUS && i > 0) Bitmap.createBitmap(canvasBitmap, f.x, f.y, f.width, f.height) else null
            val frame = BitmapFactory.decodeByteArray(f.png, 0, f.png.size) ?: return null
            canvas.drawBitmap(frame, null, area, if (f.blend == BLEND_SOURCE) source else over)
            frame.recycle()
            if (i % stride == 0) {
                shown?.let { anim.addFrame(BitmapDrawable(res, it), (shownDelay * 1000).roundToInt()) }
                shown = Bitmap.createScaledBitmap(canvasBitmap, outW, outH, true)
                shownDelay = 0.0
            }
            shownDelay += f.delay
            when {
                f.dispose == DISPOSE_BACKGROUND || (f.dispose == DISPOSE_PREVIOUS && before == null) -> canvas.drawRect(area, clear)
                before != null -> { canvas.drawBitmap(before, null, area, source); before.recycle() }
            }
        }
        shown?.let { anim.addFrame(BitmapDrawable(res, it), (shownDelay * 1000).roundToInt()) }
        canvasBitmap.recycle()
        if (anim.numberOfFrames < 2) return null
        return DecodeResult(anim.asImage(shareable = false), isSampled = scale < 1.0)
    }

    class Factory : Decoder.Factory {
        override fun create(result: SourceFetchResult, options: Options, imageLoader: ImageLoader): Decoder? {
            // an APNG says so (acTL) before its first image data (IDAT)
            val peek = result.source.source().peek()
            peek.request(HEAD_BYTES)
            val head = peek.buffer.snapshot(min(HEAD_BYTES, peek.buffer.size).toInt())
            if (!head.startsWith(PNG_SIGNATURE)) return null
            val actl = head.indexOf(ACTL)
            if (actl < 0) return null
            val idat = head.indexOf(IDAT)
            return if (idat < 0 || actl < idat) ApngDecoder(result, options) else null
        }
    }

    private class Frame(val width: Int, val height: Int, val x: Int, val y: Int, val delay: Double, val dispose: Int, val blend: Int, val png: ByteArray)

    private class Apng(val width: Int, val height: Int, val frames: List<Frame>)

    private companion object {
        const val MAX_FRAMES = 90
        const val HEAD_BYTES = 256L * 1024
        /** larger canvases are left to the still decoder */
        const val MAX_CANVAS_PIXELS = 4096 * 4096
        const val DISPOSE_BACKGROUND = 1
        const val DISPOSE_PREVIOUS = 2
        const val BLEND_SOURCE = 0
        val PNG_SIGNATURE = byteArrayOf(-119, 80, 78, 71, 13, 10, 26, 10).let { okio.ByteString.of(*it) }
        val ACTL = "acTL".encodeUtf8()
        val IDAT = "IDAT".encodeUtf8()
        /** chunks every frame's PNG needs (colours, palette, transparency) */
        val SHARED = setOf("PLTE", "tRNS", "gAMA", "cHRM", "sRGB", "iCCP", "sBIT")

        /** The frames of an APNG as stand-alone PNGs, or null if it is not one. */
        fun parse(bytes: ByteArray): Apng? {
            val buf = ByteBuffer.wrap(bytes)
            if (bytes.size < 8 || !PNG_SIGNATURE.rangeEquals(0, bytes, 0, 8)) return null
            buf.position(8)
            var ihdr: ByteArray? = null
            var animated = false
            val shared = ArrayList<Pair<String, ByteArray>>()
            val frames = ArrayList<Frame>()
            var control: IntArray? = null
            var delay = 0.0
            val data = ByteArrayOutputStream()
            fun finish() {
                val c = control ?: return
                val head = ihdr ?: return
                frames += Frame(c[0], c[1], c[2], c[3], delay, c[4], c[5], framePng(head, c[0], c[1], shared, data.toByteArray()))
                data.reset()
                control = null
            }
            while (buf.remaining() >= 12) {
                val length = buf.int
                if (length < 0 || length > buf.remaining() - 8) return null
                val type = String(bytes, buf.position(), 4, Charsets.US_ASCII)
                val start = buf.position() + 4
                buf.position(start + length + 4)
                when (type) {
                    "IHDR" -> ihdr = bytes.copyOfRange(start, start + length)
                    "acTL" -> animated = true
                    "fcTL" -> {
                        finish()
                        if (length < 26) return null
                        val c = ByteBuffer.wrap(bytes, start, length)
                        c.int // sequence number
                        val w = c.int; val h = c.int; val x = c.int; val y = c.int
                        val num = c.short.toInt() and 0xffff
                        val den = (c.short.toInt() and 0xffff).let { if (it == 0) 100 else it }
                        val dispose = c.get().toInt(); val blend = c.get().toInt()
                        control = intArrayOf(w, h, x, y, dispose, blend)
                        // very short delays play at 0.1 s like browsers do (iOS ImageLoader.delay)
                        delay = (num.toDouble() / den).let { if (it < 0.011) 0.1 else it }
                    }
                    "IDAT" -> if (control != null) data.write(bytes, start, length)
                    "fdAT" -> if (length > 4) data.write(bytes, start + 4, length - 4)
                    "IEND" -> break
                    else -> if (type in SHARED) shared += type to bytes.copyOfRange(start, start + length)
                }
            }
            finish()
            val head = ihdr ?: return null
            val hb = ByteBuffer.wrap(head)
            val width = hb.int
            val height = hb.int
            if (!animated || frames.size < 2 || width <= 0 || height <= 0 || width.toLong() * height > MAX_CANVAS_PIXELS) return null
            // a frame must lie inside the canvas
            if (frames.any { it.x < 0 || it.y < 0 || it.width <= 0 || it.height <= 0 || it.x + it.width > width || it.y + it.height > height }) return null
            return Apng(width, height, frames)
        }

        fun framePng(ihdr: ByteArray, width: Int, height: Int, shared: List<Pair<String, ByteArray>>, data: ByteArray): ByteArray {
            val out = ByteArrayOutputStream()
            out.write(PNG_SIGNATURE.toByteArray())
            val head = ihdr.copyOf()
            ByteBuffer.wrap(head).putInt(width).putInt(height)
            chunk(out, "IHDR", head)
            shared.forEach { chunk(out, it.first, it.second) }
            chunk(out, "IDAT", data)
            chunk(out, "IEND", ByteArray(0))
            return out.toByteArray()
        }

        fun chunk(out: ByteArrayOutputStream, type: String, body: ByteArray) {
            val t = type.toByteArray(Charsets.US_ASCII)
            out.write(ByteBuffer.allocate(4).putInt(body.size).array())
            out.write(t)
            out.write(body)
            val crc = CRC32().apply { update(t); update(body) }
            out.write(ByteBuffer.allocate(4).putInt(crc.value.toInt()).array())
        }
    }
}
