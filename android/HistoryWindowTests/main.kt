// Rows that come in between, and which ones a full list lets go (scripts/history-window-test-android.sh).
import io.kojira.nosnya.inserting
import io.kojira.nosnya.rowsToKeep
import kotlin.system.exitProcess

private class Row(val id: String, val at: ULong)

private fun check(ok: Boolean, what: String) {
    if (ok) return
    println("FAILED: $what")
    exitProcess(1)
}

fun main() {
    val list = listOf(Row("a", 10u), Row("b", 20u), Row("c", 30u))
    fun ids(vararg add: Row) = inserting(add.toList(), list, { it.id }, { it.at }).joinToString("") { it.id }
    check(ids() == "abc", "nothing new")
    check(ids(Row("b", 20u)) == "abc", "known rows do not come twice")
    check(ids(Row("y", 25u), Row("x", 15u), Row("x", 15u)) == "axbyc", "in between")
    check(ids(Row("x", 20u)) == "abxc", "the same second: after the one shown")
    check(ids(Row("x", 5u), Row("y", 40u)) == "xabcy", "both ends")

    check(rowsToKeep(600, 600, 3) == 0 until 600, "fits")
    check(rowsToKeep(900, 600, null) == 300 until 900, "the newest")
    check(rowsToKeep(900, 600, 890) == 300 until 900, "reading the newest")
    check(rowsToKeep(900, 600, 2) == 0 until 600, "reading the oldest")
    check(rowsToKeep(2000, 600, 1000) == 700 until 1300, "in the middle")
    for (reading in 0 until 2000) check(reading in rowsToKeep(2000, 600, reading), "the row being read stays: $reading")
    println("OK")
}
