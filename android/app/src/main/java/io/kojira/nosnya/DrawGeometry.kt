package io.kojira.nosnya

import androidx.compose.ui.geometry.Offset
import uniffi.nosnya_core.PixelGrid
import uniffi.nosnya_core.Point
import uniffi.nosnya_core.Stroke

/** Hit tests of vector strokes for the eraser (iOS DrawDocument). */
object StrokeHits {
    fun hits(s: Stroke, p: Offset, r: Float): Boolean {
        val rr = r + s.width / 2
        val pts = s.points
        if (pts.isEmpty()) return false
        if (pts.size == 1) return Offset(pts[0].x - p.x, pts[0].y - p.y).getDistance() <= rr
        return pts.zipWithNext().any { (a, b) -> segDist(p, a, b) <= rr }
    }

    private fun segDist(p: Offset, a: Point, b: Point): Float {
        val dx = b.x - a.x
        val dy = b.y - a.y
        val len2 = dx * dx + dy * dy
        if (len2 <= 0f) return Offset(p.x - a.x, p.y - a.y).getDistance()
        val t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).coerceIn(0f, 1f)
        return Offset(p.x - (a.x + t * dx), p.y - (a.y + t * dy)).getDistance()
    }
}

/** A pixel grid being changed: cells copied once, the paint order kept as in iOS DrawDocument.set. */
internal class GridEdit(source: PixelGrid) {
    val size = source.size.toInt()
    val cells: ByteArray = source.cells.copyOf()
    val palette = source.palette.toMutableList()
    private val order = source.order.map { it.toInt() }.toMutableList()
    var changed = false
        private set
    private val paletteBefore = source.palette

    fun set(i: Int, v: Int) {
        if (i !in cells.indices) return
        val old = cells[i].toInt() and 0xFF
        if (old == v && v == 0) return
        val k = order.lastIndexOf(i)
        if (k >= 0) {
            if (old == v && k == order.size - 1) return
            order.removeAt(k)
        }
        cells[i] = v.toByte()
        if (v != 0) order.add(i)
        changed = true
    }

    fun grid(): PixelGrid = PixelGrid(size.toUInt(), if (palette == paletteBefore) paletteBefore else palette.toList(), cells, order.map { it.toUInt() })
}
