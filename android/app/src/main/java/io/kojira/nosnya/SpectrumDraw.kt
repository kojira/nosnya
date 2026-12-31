package io.kojira.nosnya

import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.Shader
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/**
 * Colours of the levels: the accent turned a little toward pink as bands sit higher and
 * play louder. Light mode is darker and drawn normally; dark mode glows (iOS SpectrumPalette).
 */
class SpectrumPalette(val dark: Boolean) {
    private val hsv = FloatArray(3)
    fun color(t: Float, alpha: Double = 1.0): Int {
        var hue = 0.70 + 0.34 * t.coerceIn(0f, 1f)
        if (hue > 1) hue -= 1
        hsv[0] = (hue * 360).toFloat(); hsv[1] = if (dark) 0.58f else 0.78f; hsv[2] = if (dark) 1f else 0.7f
        return android.graphics.Color.HSVToColor((alpha.coerceIn(0.0, 1.0) * 255).toInt(), hsv)
    }
    fun band(b: Int, count: Int, level: Float, alpha: Double = 1.0) = color(0.65f * b / max(1, count - 1) + 0.35f * level, alpha)
}

/** Draws one frame of each look; everything lingering comes from `SpectrumFrame` (iOS SpectrumDraw). */
object SpectrumDraw {
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }

    fun draw(e: SpectrumEffect, f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        if (f.levels.isEmpty() || w <= 0 || h <= 0) return
        when (e) {
            SpectrumEffect.Bars -> bars(f, c, w, h, p)
            SpectrumEffect.Mirror -> mirror(f, c, w, h, p)
            SpectrumEffect.Circle -> circle(f, c, w, h, p)
            SpectrumEffect.Wave -> SpectrumTrails.wave(f, c, w, h, p)
            SpectrumEffect.Particles -> SpectrumTrails.particles(f, c, w, h, p)
            SpectrumEffect.Rings -> SpectrumTrails.rings(f, c, w, h, p)
        }
    }

    /**
     * Light around shapes without an offscreen layer: drawn twice `spread` wider and faint
     * (added light in dark mode), then sharp on top with `spread` 0. `shapes` gets the alpha
     * factor and the spread.
     */
    fun glowing(p: SpectrumPalette, radius: Float, shapes: (alpha: Float, spread: Float) -> Unit) {
        val mode = if (p.dark) BlendMode.PLUS else null
        fill.blendMode = mode; line.blendMode = mode
        for ((spread, a) in listOf(radius * 1.6f to 0.12f, radius * 0.7f to 0.22f)) shapes((if (p.dark) 1f else 0.5f) * a, spread)
        shapes(1f, 0f)
        fill.blendMode = null; line.blendMode = null
    }

    fun fillPaint(color: Int, alpha: Float = 1f): Paint = fill.apply { shader = null; this.color = scaleAlpha(color, alpha) }
    fun linePaint(color: Int, width: Float, alpha: Float = 1f): Paint = line.apply { shader = null; this.color = scaleAlpha(color, alpha); strokeWidth = width }
    fun shaded(s: Shader, alpha: Float, stroke: Float = 0f): Paint = (if (stroke > 0) line.apply { strokeWidth = stroke } else fill).apply {
        shader = s; color = android.graphics.Color.argb((alpha * 255).toInt(), 255, 255, 255)
    }
    private fun scaleAlpha(c: Int, a: Float) = (c and 0xFFFFFF) or (((c ushr 24) * a).toInt() shl 24)

    /** fills `rect`; while glowing also strokes its edge `spread` wide */
    private fun rect(c: Canvas, l: Float, t: Float, r: Float, b: Float, radius: Float, paint: Paint, spread: Float) {
        c.drawRoundRect(l, t, r, b, radius, radius, paint)
        if (spread > 0) {
            val s = paint.style; val sw = paint.strokeWidth
            paint.style = Paint.Style.STROKE; paint.strokeWidth = spread
            c.drawRoundRect(l, t, r, b, radius, radius, paint)
            paint.style = s; paint.strokeWidth = sw
        }
    }

    /** a smooth line through the points (Catmull-Rom as cubic curves) */
    fun smooth(xs: FloatArray, ys: FloatArray, closed: Boolean = false): Path {
        val path = Path()
        val n = xs.size
        if (n < 2) return path
        fun at(i: Int) = if (closed) ((i % n) + n) % n else i.coerceIn(0, n - 1)
        path.moveTo(xs[0], ys[0])
        for (i in 0 until if (closed) n else n - 1) {
            val p0 = at(i - 1); val p1 = at(i); val p2 = at(i + 1); val p3 = at(i + 2)
            path.cubicTo(xs[p1] + (xs[p2] - xs[p0]) / 6, ys[p1] + (ys[p2] - ys[p0]) / 6,
                xs[p2] - (xs[p3] - xs[p1]) / 6, ys[p2] - (ys[p3] - ys[p1]) / 6, xs[p2], ys[p2])
        }
        if (closed) path.close()
        return path
    }

    private fun bars(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val n = f.levels.size
        val gap = 2f
        val bw = (w - gap * (n - 1)) / n
        val top = h * 0.92f
        for (b in 0 until n) {
            val bh = max(2f, f.ghost[b] * top); val x = b * (bw + gap)
            c.drawRoundRect(x, h - bh, x + bw, h, 1.5f, 1.5f, fillPaint(p.band(b, n, f.ghost[b], 0.2)))
        }
        glowing(p, 7f) { a, spread ->
            for (b in 0 until n) {
                val v = f.levels[b]; val bh = max(2f, v * top); val x = b * (bw + gap)
                val paint = shaded(LinearGradient(0f, h, 0f, h - bh, p.band(b, n, v, 0.35), p.band(b, n, v), Shader.TileMode.CLAMP), a)
                rect(c, x, h - bh, x + bw, h, min(2f, bw / 2), paint, spread)
                val cap = h - max(2f, f.caps[b] * top) - 4
                rect(c, x, cap, x + bw, cap + 2, 0f, fillPaint(p.band(b, n, f.caps[b], 0.95), a), spread)
            }
        }
    }

    private fun mirror(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val n = f.levels.size
        val gap = 2f
        val mid = h / 2
        val bw = (w - gap * (n - 1)) / n
        val reach = h * 0.46f
        for (b in 0 until n) {
            val bh = max(1f, f.ghost[b] * reach); val x = b * (bw + gap)
            c.drawRoundRect(x, mid - bh, x + bw, mid + bh, 1.5f, 1.5f, fillPaint(p.band(b, n, f.ghost[b], 0.16)))
        }
        glowing(p, 8f) { a, spread ->
            for (b in 0 until n) {
                val v = f.levels[b]; val bh = max(1.5f, v * reach); val x = b * (bw + gap)
                rect(c, x, mid - bh, x + bw, mid, min(2f, bw / 2), shaded(LinearGradient(0f, mid, 0f, mid - bh, p.band(b, n, v, 0.5), p.band(b, n, v), Shader.TileMode.CLAMP), a), spread)
                // the reflection below fades away from the middle
                rect(c, x, mid, x + bw, mid + bh, min(2f, bw / 2), shaded(LinearGradient(0f, mid, 0f, mid + bh, p.band(b, n, v, 0.6), p.band(b, n, v, 0.0), Shader.TileMode.CLAMP), a), spread)
            }
            rect(c, 0f, mid - 0.75f, w, mid + 0.75f, 0f, fillPaint(p.color(0.2f, 0.35 + 0.6 * f.kick), a), spread)
        }
    }

    private fun circle(f: SpectrumFrame, c: Canvas, w: Float, h: Float, p: SpectrumPalette) {
        val n = f.levels.size
        val cx = w / 2; val cy = h / 2
        val radius = min(w, h) / 2
        val core = radius * 0.34f * (1 + 0.12f * f.bass + 0.1f * f.kick)
        val spokes = 2 * n
        val width = max(2f, 2 * Math.PI.toFloat() * core / spokes * 0.55f)
        fun spoke(i: Int, values: FloatArray, paint: Paint) {
            // mirrored so both halves match: low notes at the top, high ones at the bottom
            val b = if (i < n) i else spokes - 1 - i
            val v = values[b]
            val angle = f.rotation + 2 * Math.PI * i / spokes - Math.PI / 2
            val dx = cos(angle).toFloat(); val dy = sin(angle).toFloat()
            val start = core + 3; val end = start + 3 + v * radius * 0.58f
            c.drawLine(cx + dx * start, cy + dy * start, cx + dx * end, cy + dy * end, paint)
        }
        val halo = core * (1.6f + 0.8f * f.kick)
        fill.blendMode = if (p.dark) BlendMode.PLUS else null
        c.drawCircle(cx, cy, halo, shaded(RadialGradient(cx, cy, max(1f, halo), p.color(0.1f, 0.25 + 0.45 * f.kick), p.color(0.1f, 0.0), Shader.TileMode.CLAMP), 1f))
        fill.blendMode = null
        for (i in 0 until spokes) { val b = if (i < n) i else spokes - 1 - i; spoke(i, f.ghost, linePaint(p.band(b, n, f.ghost[b], 0.18), width)) }
        glowing(p, 8f) { a, spread ->
            for (i in 0 until spokes) { val b = if (i < n) i else spokes - 1 - i; spoke(i, f.levels, linePaint(p.band(b, n, f.levels[b]), width + spread, a)) }
            c.drawCircle(cx, cy, core, linePaint(p.color(0.05f, 0.5 + 0.5 * f.kick), 1.5f + 2 * f.kick + spread, a))
        }
    }
}
