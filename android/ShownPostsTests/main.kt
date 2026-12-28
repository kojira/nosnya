import io.kojira.nosnya.ShownPosts
import kotlin.system.exitProcess

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

fun main() {
    val reports = mutableListOf<List<String>>()
    val shown = ShownPosts { reports.add(it) }
    fun look(now: Long): List<List<String>> { reports.clear(); shown.look(now); return reports.toList() }

    check("nothing on screen", look(0), emptyList())
    var list = listOf("a", "b")
    val source = { list }
    shown.add(source)
    check("what is on screen", look(1_000), listOf(listOf("a", "b")))
    check("not again at once", look(2_000), emptyList())
    list = listOf("b", "c", "c")
    check("only what came on screen, once", look(3_000), listOf(listOf("c")))
    val other = { listOf("c", "d") }
    shown.add(other)
    check("a second list", look(4_000), listOf(listOf("d")))
    check("a minute is not over", look(ShownPosts.AGAIN), emptyList())
    check("what stays is reported again after a minute", look(ShownPosts.AGAIN + 1), listOf(listOf("b", "c", "d")))
    shown.remove(other)
    check("a list that went away", look(ShownPosts.AGAIN * 2 + 2), listOf(listOf("b", "c")))
    shown.remove(source)
    check("none left", look(ShownPosts.AGAIN * 4), emptyList())

    if (failed > 0) exitProcess(1)
    println("OK")
}
