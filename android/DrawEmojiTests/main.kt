// Where a drawing goes in the picture of an emoji (scripts/draw-emoji-test-android.sh).
import io.kojira.nosnya.DrawEmoji
import io.kojira.nosnya.DrawEmoji.Area
import io.kojira.nosnya.DrawEmoji.Frame
import io.kojira.nosnya.DrawEmoji.Grid
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.system.exitProcess

private fun check(ok: Boolean, what: String) {
    if (ok) return
    println("FAILED: $what")
    exitProcess(1)
}

/** Paints pixels whose centre is inside one of the areas, as a canvas without smoothing does. */
private fun paint(f: Frame, areas: List<Area>, color: Int = 0xFFFF0000.toInt()) = IntArray(f.width * f.height) { i ->
    val x = f.x + (i % f.width + 0.5) / f.scale
    val y = f.y + (i / f.width + 0.5) / f.scale
    if (areas.any { x >= it.left && x < it.right && y >= it.top && y < it.bottom }) color else 0
}

private fun find(vararg areas: Area, grid: Grid? = null) = DrawEmoji.find(800.0, 800.0, grid) { paint(it, areas.toList()) }

fun main() {
    check(find() == null, "nothing drawn")
    check(find(Area(900.0, 900.0, 950.0, 950.0)) == null, "drawn beside the paper")
    check(DrawEmoji.find(800.0, 800.0, null) { paint(it, listOf(Area(0.0, 0.0, 800.0, 800.0)), 0x00FFFFFF) } == null, "transparent ink")
    check(DrawEmoji.find(800.0, 800.0, null) { paint(it, listOf(Area(0.0, 0.0, 800.0, 800.0)), 0xFFFFFFFF.toInt()) } != null, "painted white is seen")

    val wide = find(Area(100.0, 300.0, 500.0, 400.0))!!
    check(wide.width == 256 && wide.height == 64, "wide: $wide")
    check(abs(wide.x - 100) < 0.5 && abs(wide.y - 300) < 0.5, "starts at the ink: $wide")
    val tall = find(Area(700.0, 0.0, 750.0, 800.0))!!
    check(tall.width == 16 && tall.height == 256, "tall: $tall")
    val small = find(Area(401.3, 77.7, 404.3, 80.7))!!
    check(small.width >= 250 && small.height >= 250, "small: $small")
    val over = find(Area(600.0, 600.0, 1000.0, 1000.0))!!
    check(over.width == 256 && over.height == 256 && abs(over.scale - 1.28) < 0.01, "cut off where the paper ends: $over")

    // pixel art: cells are whole pixels, whatever their number
    for (n in listOf(1, 3, 7, 16, 24, 32, 48, 100, 128)) {
        val cell = 800.0 / n
        val used = maxOf(1, n / 2)
        val at = n / 4
        val areas = listOf(Area(at * cell, at * cell, (at + used) * cell, (at + used) * cell))
        val f = find(*areas.toTypedArray(), grid = Grid(cell, 0.0, 0.0))!!
        val each = 256 / used
        check(f.width == used * each && f.height == used * each, "grid $n: $f")
        check(abs(f.x - at * cell) < 0.01 && abs(f.scale * cell - each) < 0.001, "grid $n starts on a cell: $f")
        check(paint(f, areas).all { it != 0 }, "grid $n: no margin")
    }
    // the cells stay whole pixels when the canvas is not square or a line goes past them
    val f = DrawEmoji.frame(Area(133.3 - 7, 40.0, 233.3, 100.0), 256, Grid(20.0, 133.3, 0.0))
    val shift = (133.3 - f.x) * f.scale
    check(abs(f.scale * 20 - (f.scale * 20).roundToInt()) < 0.001 && abs(shift - shift.roundToInt()) < 0.001, "cells on whole pixels: $f")
    check(f.width <= 256 && f.height <= 256, "within the side: $f")
    println("OK")
}
