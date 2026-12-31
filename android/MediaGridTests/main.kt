import io.kojira.nosnya.MediaGridLayout
import kotlin.system.exitProcess

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

private fun columns(width: Int) = MediaGridLayout.of(width, 1f, 10).columns
private fun side(width: Int) = MediaGridLayout.of(width, 1f, 10).side
private fun shown(width: Int, count: Int) = MediaGridLayout.of(width, 1f, count).shown

fun main() {
    // columns
    check("just too narrow for three", columns(277), 2)
    check("three", columns(278), 3)
    check("a 360 dp phone's timeline", columns(286), 3)
    check("a 360 dp phone's opened post", columns(328), 3)
    check("just too narrow for four", columns(531), 3)
    check("four", columns(532), 4)
    check("just too narrow for five", columns(665), 4)
    check("five", columns(666), 5)
    check("three on a dense screen", MediaGridLayout.of(750, 2.625f, 10).columns, 3)
    check("two on a dense screen", MediaGridLayout.of(729, 2.625f, 10).columns, 2)

    // sides
    check("two columns stay small", side(277), 118)
    check("two columns in little room", side(200), 98)
    check("two columns, exactly the limit", side(240), 118)
    check("three fill the width", side(278), 90)
    check("four fill the width", side(532), 130)

    // how many show
    for (n in 5..10) for (w in listOf(200, 300, 540, 700, 1100)) check("$n at $w", shown(w, n), n)
    check("11 in two columns", shown(240, 11), 11)
    check("13 in two columns", shown(240, 13), 12)
    check("11 in three columns", shown(300, 11), 11)
    check("12 in three columns", shown(300, 12), 12)
    check("13 in three columns", shown(300, 13), 12)
    check("13 in four columns", shown(540, 13), 12)
    check("11 in five columns", shown(700, 11), 10)
    check("13 in seven columns", shown(940, 13), 7)

    // any width: rows fit, and nothing is divided by zero or left out altogether
    for (density in listOf(1f, 2f, 2.625f, 3.5f)) for (w in 0..8000) {
        val l = MediaGridLayout.of(w, density, 40)
        val row = l.side * l.columns + l.gap * (l.columns - 1)
        if (l.side < 0 || l.shown < 1 || l.shown % l.columns != 0 || (l.side > 0 && row > w)) check("width $w at $density", l, null)
        if (l.columns > 2 && w - row >= l.columns) check("room left at $w, $density", l, null)
        if (MediaGridLayout.pictureSide(l.side, density) < l.side) check("picture too small at $w, $density", l, null)
    }

    // the size pictures are read at
    check("the timeline and the opened post share one", MediaGridLayout.pictureSide(93, 1f), MediaGridLayout.pictureSide(130, 1f))
    check("large squares", MediaGridLayout.pictureSide(133, 1f), 176)
    check("larger than any step", MediaGridLayout.pictureSide(200, 1f), 200)

    if (failed > 0) exitProcess(1)
    println("media-grid tests OK")
}
