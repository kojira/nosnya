package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.compose.ui.geometry.Offset
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.Point
import uniffi.nosnya_core.Stroke

/** Vector strokes from the pen shapes, and the vector bucket fill (iOS InkBrush.strokes / DrawDocument.bucket). */
object DrawBucket {
    /** the gesture as core strokes: bit 0 of `paint` continues the gesture */
    fun strokes(brush: InkBrush, points: List<Offset>, times: List<Long>, color: String, width: Float): List<Stroke> =
        brush.lines(points, times, DrawRender.color(color), width).map { l ->
            Stroke(if (l.first) 0u else 1u, color, l.width, l.alpha, l.points.map { Point(it.x, it.y) })
        }

    /**
     * The connected area of one colour under `p` over the whole picture, as one-pixel
     * row strokes; null when outside, empty when there would be too many rows.
     */
    fun rows(d: Drawing, p: Offset, color: String): List<Stroke>? {
        val w = d.width.toInt()
        val h = d.height.toInt()
        if (p.x < 0 || p.y < 0 || p.x >= w || p.y >= h || w.toLong() * h > 4096L * 4096) return null
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        DrawRender.draw(d, Canvas(bmp))
        val px = IntArray(w * h)
        bmp.getPixels(px, 0, w, 0, 0, w, h)
        bmp.recycle()
        val start = p.y.toInt() * w + p.x.toInt()
        val target = px[start]
        val visited = target.inv()
        val stack = ArrayDeque(listOf(start))
        val lines = mutableListOf<Stroke>()
        while (stack.isNotEmpty()) {
            val i = stack.removeLast()
            if (px[i] != target) continue
            val left = i / w * w
            val right = left + w - 1
            var lo = i
            var hi = i
            while (lo > left && px[lo - 1] == target) lo--
            while (hi < right && px[hi + 1] == target) hi++
            for (k in lo..hi) px[k] = visited
            for (off in intArrayOf(-w, w)) {
                if (lo + off < 0 || hi + off >= w * h) continue
                var inside = false
                for (j in lo + off..hi + off) {
                    val match = px[j] == target
                    if (match && !inside) stack.addLast(j)
                    inside = match
                }
            }
            if (lines.size >= 32768) return emptyList()
            val y = i / w + 0.5f
            val a = Point(lo - left + 0.5f, y)
            val b = Point(hi - left + 0.5f, y)
            lines.add(Stroke(if (lines.isEmpty()) 2u else 3u, color, 1f, 1f, if (lo == hi) listOf(a) else listOf(a, b)))
        }
        return lines
    }
}
