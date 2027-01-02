package io.kojira.nosnya

import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Where a drawing goes in the picture of an emoji: its empty margins are cut off and the longer side is
 * [SIDE] pixels at most (iOS DrawEmojiFrame). Tested on the host (scripts/draw-emoji-test-android.sh).
 */
object DrawEmoji {
    const val SIDE = 256

    /** the drawing is searched for its margins at this size */
    const val SEARCH_SIDE = 1024

    data class Area(val left: Double, val top: Double, val right: Double, val bottom: Double) {
        val width get() = right - left
        val height get() = bottom - top
    }

    /** The cells of pixel art, in drawing units. */
    class Grid(val cell: Double, val x: Double, val y: Double)

    /** [x], [y]: the point of the drawing at the top left of the picture. */
    data class Frame(val scale: Double, val x: Double, val y: Double, val width: Int, val height: Int)

    /** The largest picture of [area] within [side]. With a grid a cell takes whole pixels. */
    fun frame(area: Area, side: Int, grid: Grid?): Frame {
        if (grid != null) {
            val left = (area.left - grid.x) / grid.cell
            val top = (area.top - grid.y) / grid.cell
            val right = (area.right - grid.x) / grid.cell
            val bottom = (area.bottom - grid.y) / grid.cell
            val most = maxOf(up(right) - down(left), up(bottom) - down(top), 1.0)
            val pixels = floor(side / most)
            if (pixels >= 1) {
                val x = down(left * pixels)
                val y = down(top * pixels)
                val scale = pixels / grid.cell
                return Frame(scale, grid.x + x / scale, grid.y + y / scale, max(1, (up(right * pixels) - x).toInt()), max(1, (up(bottom * pixels) - y).toInt()))
            }
        }
        val scale = side / max(area.width, area.height)
        return Frame(scale, area.left, area.top, max(1, (area.width * scale).roundToInt()), max(1, (area.height * scale).roundToInt()))
    }

    // what is on a line but for the rounding belongs to neither side of it
    private fun down(v: Double) = floor(v + 0.001)
    private fun up(v: Double) = ceil(v - 0.001)

    /**
     * The picture's place, or null when nothing can be seen on the paper of [width] x [height].
     * `draw` paints the drawing without its paper and gives the pixels (ARGB).
     */
    fun find(width: Double, height: Double, grid: Grid?, draw: (Frame) -> IntArray): Frame? {
        var area = Area(0.0, 0.0, width, height)
        // the second time closer, where the first was too coarse for a small drawing
        repeat(if (grid == null) 2 else 1) {
            val f = frame(area, SEARCH_SIDE, grid)
            val ink = ink(draw(f), f.width) ?: return null
            area = Area(max(0.0, f.x + ink.left / f.scale), max(0.0, f.y + ink.top / f.scale), min(width, f.x + ink.right / f.scale), min(height, f.y + ink.bottom / f.scale))
            if (area.width <= 0 || area.height <= 0) return null
        }
        return frame(area, SIDE, grid)
    }

    /** The part that is not transparent, in pixels. */
    private fun ink(pixels: IntArray, width: Int): Area? {
        var left = width
        var right = -1
        var top = -1
        var bottom = -1
        for (i in pixels.indices) {
            if (pixels[i] ushr 24 == 0) continue
            val x = i % width
            if (x < left) left = x
            if (x > right) right = x
            if (top < 0) top = i / width
            bottom = i / width
        }
        return if (right < 0) null else Area(left.toDouble(), top.toDouble(), right + 1.0, bottom + 1.0)
    }
}
