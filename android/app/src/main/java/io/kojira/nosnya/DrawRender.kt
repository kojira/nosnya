package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import java.io.ByteArrayOutputStream
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.PixelGrid
import uniffi.nosnya_core.Stroke

/** Paints a core `Drawing` with Android Canvas, in drawing units (iOS DrawRender). */
object DrawRender {
    fun color(hex: String): Int {
        var h = hex.trim().removePrefix("#")
        if (h.length == 3) h = h.map { "$it$it" }.joinToString("")
        val v = h.toLongOrNull(16) ?: 0
        return (0xFF000000 or (v and 0xFFFFFF)).toInt()
    }

    /** "#rrggbb" of an opaque colour */
    fun hex(c: Int): String = String.format("#%06x", c and 0xFFFFFF)

    /** smooth: quadratic curves through the midpoints */
    fun path(s: Stroke): Path {
        val p = Path()
        val f = s.points.firstOrNull() ?: return p
        p.moveTo(f.x, f.y)
        if (s.points.size == 1) p.lineTo(f.x, f.y)
        if (s.points.size >= 3) {
            for (i in 1 until s.points.size - 1) {
                val a = s.points[i]
                val b = s.points[i + 1]
                p.quadTo(a.x, a.y, (a.x + b.x) / 2, (a.y + b.y) / 2)
            }
            val l = s.points.last()
            p.lineTo(l.x, l.y)
        } else {
            for (q in s.points.drop(1)) p.lineTo(q.x, q.y)
        }
        return p
    }

    /**
     * Draws `d` into `c` (drawing units). `upTo`: strokes / painted cells to draw,
     * counted across layers bottom to top (animation); null = all. `partial` (0..1):
     * how much of the next stroke to draw after `upTo`. `overlap`: how far a painted
     * cell reaches over the next ones, against gaps between them. `extra` paints more onto the layer `over`.
     */
    fun draw(d: Drawing, c: Canvas, upTo: Int? = null, partial: Float = 0f, sharp: Boolean = false, overlap: Float = 0.5f, over: Int? = null, extra: (Canvas) -> Unit = {}) {
        if (d.background.isNotEmpty()) c.drawColor(color(d.background))
        var left = upTo ?: Int.MAX_VALUE
        var part = partial
        val fill = Paint().apply { isAntiAlias = !sharp; style = Paint.Style.FILL }
        for ((i, l) in d.layers.withIndex()) {
            if (!l.visible) continue
            if (left <= 0 && part <= 0f) break
            val save = c.saveLayerAlpha(0f, 0f, d.width.toFloat(), d.height.toFloat(), (l.opacity.coerceIn(0f, 1f) * 255).toInt())
            val g = l.pixels
            if (g != null) {
                if (left <= 0) part = 0f
                left = drawPixels(g, d, c, left, fill, overlap)
            } else if (upTo == null) {
                paint(l.strokes, c)
            } else {
                for (gesture in gestures(l.strokes)) {
                    if (left <= 0) {
                        if (part <= 0f) break
                        paint(gesture, c, part)
                        part = 0f
                        break
                    }
                    paint(gesture, c)
                    left -= 1
                }
            }
            if (i == over) extra(c)
            c.restoreToCount(save)
        }
    }

    /** strokes grouped by gesture (bit 0 of `paint` continues the previous one) */
    fun gestures(strokes: List<Stroke>): List<List<Stroke>> {
        val out = mutableListOf<List<Stroke>>()
        var start = 0
        for (i in 1 until strokes.size) {
            if (strokes[i].paint.toInt() and 1 == 0) {
                out.add(strokes.subList(start, i))
                start = i
            }
        }
        if (start < strokes.size) out.add(strokes.subList(start, strokes.size))
        return out
    }

    fun paint(lines: List<Stroke>, c: Canvas, fraction: Float = 1f) {
        val p = Paint().apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }
        val count = ceil(lines.size * fraction).toInt()
        for (s0 in lines.take(count)) {
            if (s0.points.isEmpty()) continue
            val ink = (color(s0.color) and 0xFFFFFF) or ((s0.opacity.coerceIn(0f, 1f) * 255).toInt() shl 24)
            if (s0.paint.toInt() and 2 != 0) {
                // a bucket scanline: one pixel row, no smoothing
                val a = s0.points.first()
                val b = s0.points.last()
                p.isAntiAlias = false
                p.style = Paint.Style.FILL
                p.color = ink
                c.drawRect(a.x - 0.5f, a.y - 0.5f, b.x + 0.5f, a.y + 0.5f, p)
                p.style = Paint.Style.STROKE
                continue
            }
            val s = if (fraction < 1f && lines.size == 1) s0.copy(points = s0.points.take(ceil(s0.points.size * fraction).toInt())) else s0
            p.isAntiAlias = true
            p.color = ink
            p.strokeWidth = s.width
            c.drawPath(path(s), p)
        }
    }

    /** returns the steps left after these cells */
    private fun drawPixels(g: PixelGrid, d: Drawing, c: Canvas, upTo: Int, p: Paint, overlap: Float): Int {
        var left = upTo
        val n = g.size.toInt()
        val side = min(d.width, d.height).toFloat()
        val cell = side / n
        val ox = (d.width.toFloat() - side) / 2
        val oy = (d.height.toFloat() - side) / 2
        val cells: List<Int> = if (g.order.isEmpty()) (0 until n * n).toList() else g.order.map { it.toInt() }
        val colors = g.palette.map { color(it) }
        for (i in cells) {
            if (left <= 0) return 0
            if (i >= g.cells.size) continue
            val v = g.cells[i].toInt() and 0xFF
            if (v == 0 || v > colors.size) continue
            p.color = colors[v - 1]
            val x = ox + (i % n) * cell
            val y = oy + (i / n) * cell
            c.drawRect(x, y, x + cell + overlap, y + cell + overlap, p)
            left -= 1
        }
        return left
    }

    /** total animation steps: gestures plus painted cells of the visible layers */
    fun steps(d: Drawing): Int = d.layers.filter { it.visible }.sumOf { l ->
        val g = l.pixels
        if (g != null) (if (g.order.isEmpty()) g.cells.count { it.toInt() != 0 } else g.order.size)
        else l.strokes.count { it.paint.toInt() and 1 == 0 }
    }

    /** The finished drawing as the picture of an emoji (PNG); null when nothing can be seen on the paper (iOS DrawRender.emoji). */
    fun emoji(d: Drawing, keepPaper: Boolean): ByteArray? {
        val width = d.width.toDouble()
        val height = d.height.toDouble()
        val side = min(width, height)
        // the finest cells decide
        val grid = d.layers.filter { it.visible }.mapNotNull { it.pixels?.size?.toInt() }.maxOrNull()?.let { DrawEmoji.Grid(side / it, (width - side) / 2, (height - side) / 2) }
        val ink = d.copy(background = "")
        fun paint(f: DrawEmoji.Frame, paper: Int?): Bitmap {
            val bmp = Bitmap.createBitmap(f.width, f.height, Bitmap.Config.ARGB_8888)
            val c = Canvas(bmp)
            c.scale(f.scale.toFloat(), f.scale.toFloat())
            c.translate(-f.x.toFloat(), -f.y.toFloat())
            c.clipRect(0f, 0f, width.toFloat(), height.toFloat())
            if (paper != null) c.drawColor(paper)
            draw(ink, c, sharp = true, overlap = 0f)
            return bmp
        }
        val frame = DrawEmoji.find(width, height, grid) { f ->
            val bmp = paint(f, null)
            IntArray(f.width * f.height).also { bmp.getPixels(it, 0, f.width, 0, 0, f.width, f.height); bmp.recycle() }
        } ?: return null
        // a drawing without a paper colour is shown on white
        val bmp = paint(frame, if (keepPaper) (if (d.background.isEmpty()) android.graphics.Color.WHITE else color(d.background)) else null)
        return ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.PNG, 100, it); bmp.recycle() }.toByteArray()
    }

    /** The drawing fitted into `maxSide` pixels. `pixelSharp`: pixel-only drawings without smoothing. */
    fun bitmap(d: Drawing, maxSide: Float, upTo: Int? = null, partial: Float = 0f, pixelSharp: Boolean = false, white: Boolean = false): Bitmap {
        val scale = maxSide / max(d.width, d.height).toFloat().coerceAtLeast(1f)
        val w = max(1, (d.width.toFloat() * scale).toInt())
        val h = max(1, (d.height.toFloat() * scale).toInt())
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        if (white) c.drawColor(android.graphics.Color.WHITE)
        c.scale(scale, scale)
        draw(d, c, upTo, partial, sharp = pixelSharp && d.layers.all { it.pixels != null })
        return bmp
    }
}
