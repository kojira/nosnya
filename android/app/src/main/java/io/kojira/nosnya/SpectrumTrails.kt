package io.kojira.nosnya

import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.Shader
import io.kojira.nosnya.SpectrumDraw.fillPaint
import io.kojira.nosnya.SpectrumDraw.glowing
import io.kojira.nosnya.SpectrumDraw.linePaint
import io.kojira.nosnya.SpectrumDraw.shaded
import io.kojira.nosnya.SpectrumDraw.smooth
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** The looks built from what lingers: older frames, sparks and rings (iOS SpectrumDrawTrails). */
object SpectrumTrails {
    fun wave(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val top = h * 0.88f
        fun path(values: FloatArray): Path {
            val n = values.size
            return smooth(FloatArray(n) { w * it / (n - 1) }, FloatArray(n) { h - max(1f, values[it] * top) })
        }
        // older frames first, each fainter: the trail behind the line
        val count = f.history.size
        f.history.forEachIndexed { i, values ->
            if (i < count - 1) {
                val age = (count - 1 - i).toFloat() / max(1, count - 1)
                c.drawPath(path(values), linePaint(p.color(age * 0.6f, 0.38 * (1 - age)), 1.2f))
            }
        }
        val line = path(f.levels)
        val area = Path(line).apply { lineTo(w, h); lineTo(0f, h); close() }
        c.drawPath(area, shaded(LinearGradient(0f, h - top, 0f, h, p.color(0.25f, if (p.dark) 0.45 else 0.35), p.color(0f, 0.02), Shader.TileMode.CLAMP), 1f))
        val stops = IntArray(7) { p.color(it / 6f) }
        glowing(p, 6f) { a, spread ->
            c.drawPath(line, shaded(LinearGradient(0f, 0f, w, 0f, stops, null, Shader.TileMode.CLAMP), a, 2.5f + spread))
        }
    }

    fun particles(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val n = f.levels.size
        val bw = w / n
        // the levels as a soft floor the sparks rise from
        for (b in 0 until n) {
            val bh = f.ghost[b] * h * 0.85f
            if (bh <= 0) continue
            c.drawRect(b * bw, h - bh, (b + 1) * bw - 1, h, shaded(LinearGradient(0f, h - bh, 0f, h, p.band(b, n, f.ghost[b], 0.0), p.band(b, n, f.ghost[b], 0.22), Shader.TileMode.CLAMP), 1f))
        }
        val flash = h * (0.5f + 0.4f * f.kick)
        if (f.kick > 0.01f) {
            val paint = shaded(RadialGradient(w / 2, h, flash, p.color(0.05f, 0.45 * f.kick), p.color(0.05f, 0.0), Shader.TileMode.CLAMP), 1f)
            paint.blendMode = if (p.dark) BlendMode.PLUS else null
            c.drawCircle(w / 2, h, flash, paint)
            paint.blendMode = null
        }
        glowing(p, 4f) { a, spread ->
            for (s in f.particles) {
                val fade = max(0f, 1 - s.age / s.life).toDouble()
                val hx = s.x * w; val hy = s.y * h
                // the streak points back along the velocity: faster, longer
                val tx = hx - s.vx * w * 0.09f; val ty = hy - s.vy * h * 0.09f
                val streak = shaded(LinearGradient(tx, ty, hx, hy, p.color(s.hue, 0.0), p.color(s.hue, fade), Shader.TileMode.CLAMP), a, s.size * 0.8f + spread)
                c.drawLine(tx, ty, hx, hy, streak)
                val r = s.size * (0.6f + 0.4f * fade.toFloat()) + spread / 2
                c.drawCircle(hx, hy, r, fillPaint(p.color(s.hue, fade), a))
            }
        }
    }

    fun rings(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val cx = w / 2; val cy = h / 2
        val reach = hypot(w, h) / 2
        glowing(p, 6f) { a, spread ->
            for (ring in f.rings) {
                val fade = max(0f, 1 - ring.age / ring.life)
                c.drawCircle(cx, cy, ring.radius * reach, linePaint(p.color(ring.hue, (fade * ring.strength).toDouble()), 1.5f + 4 * ring.strength * fade + spread, a))
            }
        }
        // the current levels as a ring that breathes with the low notes
        val n = f.levels.size
        val base = min(w, h) * (0.2f + 0.06f * f.bass)
        fun outline(values: FloatArray): Path {
            val xs = FloatArray(2 * n); val ys = FloatArray(2 * n)
            for (i in 0 until 2 * n) {
                val v = values[if (i < n) i else 2 * n - 1 - i]
                val angle = 2 * Math.PI * i / (2 * n) - Math.PI / 2 - f.rotation * 0.5
                val r = base + v * base * 1.4f
                xs[i] = cx + cos(angle).toFloat() * r; ys[i] = cy + sin(angle).toFloat() * r
            }
            return smooth(xs, ys, closed = true)
        }
        c.drawPath(outline(f.ghost), fillPaint(p.color(0.2f, 0.14)))
        val shape = outline(f.levels)
        glowing(p, 9f) { a, spread ->
            if (spread == 0f) {
                c.drawPath(shape, shaded(RadialGradient(cx, cy, max(1f, base * 2.4f), p.color(0f, 0.05), p.color(0.3f, 0.4 + 0.3 * f.kick), Shader.TileMode.CLAMP), a))
            }
            c.drawPath(shape, linePaint(p.color(0.35f, 0.9), 1.5f + spread, a))
        }
    }
}
