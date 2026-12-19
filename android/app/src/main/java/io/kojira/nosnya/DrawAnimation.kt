package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import uniffi.nosnya_core.AnimWebp
import uniffi.nosnya_core.Drawing

/**
 * The timeline images of a drawing (iOS DrawAnimation): the stroke-order animation as
 * an animated WebP (≤ 6 s, 15 fps, ≤ 720 px, the finished picture held 2 s, ~2 MB),
 * or the finished picture as a PNG. Run off the main thread.
 */
object DrawAnimation {
    /** `from`: steps already there when the animation starts (additions animate only the new part) */
    fun webp(d: Drawing, pixel: Boolean, from: Int): ByteArray {
        val total = DrawRender.steps(d)
        val start = max(0, min(from, total - 1))
        var side = 720f
        var quality = 75f
        var fps = 15
        // shrink when the result is too large
        repeat(4) {
            val out = encode(d, start, total, side, quality, pixel, fps)
            if (out.size <= 2_000_000) return out
            side *= 0.75f
            quality -= 10
            fps = max(6, fps - 2)
        }
        return encode(d, start, total, side, quality, pixel, fps)
    }

    private fun encode(d: Drawing, start: Int, total: Int, side: Float, quality: Float, pixel: Boolean, fps: Int): ByteArray {
        val scale = side / max(d.width, d.height).toFloat()
        val w = max(1, (d.width.toFloat() * scale).toInt())
        val h = max(1, (d.height.toFloat() * scale).toInt())
        // drawing time: up to 4 s (a few strokes take less), then the picture stays 2 s
        val drawMs = min(4000, max(1000, (total - start) * 250))
        val frames = max(2, drawMs * fps / 1000)
        val enc = AnimWebp(w.toUInt(), h.toUInt(), quality)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        val buf = ByteBuffer.allocate(w * h * 4)
        try {
            for (f in 0..frames) {
                val pos = start + (total - start).toDouble() * f / frames
                c.save()
                c.drawColor(android.graphics.Color.WHITE)
                c.scale(scale, scale)
                DrawRender.draw(d, c, pos.toInt(), (pos - floor(pos)).toFloat(), sharp = pixel)
                c.restore()
                buf.rewind()
                // ARGB_8888 is stored as RGBA bytes; opaque, so premultiplied equals straight
                bmp.copyPixelsToBuffer(buf)
                enc.addFrame(buf.array(), f * 1000 / fps)
            }
            return enc.finish(frames * 1000 / fps + 2000)
        } finally {
            bmp.recycle()
            enc.destroy()
        }
    }

    /** the finished picture, 720 px on the long side, as PNG */
    fun png(d: Drawing, pixel: Boolean): ByteArray {
        val bmp = DrawRender.bitmap(d, 720f, pixelSharp = pixel, white = true)
        return ByteArrayOutputStream().use { out -> bmp.compress(Bitmap.CompressFormat.PNG, 100, out); bmp.recycle(); out.toByteArray() }
    }
}
