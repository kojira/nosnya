import io.kojira.nosnya.ReplyChoice
import kotlin.system.exitProcess
import uniffi.nosnya_core.ReplyRecipient

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

private fun person(key: String, initial: Boolean = true, author: Boolean = false) = ReplyRecipient(key, key, null, initial, author, muted = false)

fun main() {
    val people = listOf(person("author", author = true), person("b"), person("c"))
    val fresh = ReplyChoice().answering("post", "me", people)
    check("everyone at first", fresh.chosen("post"), listOf("author", "b", "c"))
    check("nothing changed yet", fresh.changed, false)
    check("another post", fresh.chosen("other"), null)

    val without = fresh.toggled(people[1])
    check("one taken out", without.chosen("post"), listOf("author", "c"))
    check("changed", without.changed, true)
    check("put back", without.toggled(people[1]).changed, false)
    check("names that arrive keep it", without.answering("post", "me", people.map { it.copy(name = "new") }).chosen("post"), listOf("author", "c"))
    check("another post starts anew", without.answering("other", "me", people).chosen("other"), listOf("author", "b", "c"))
    check("another account starts anew", without.answering("post", "you", people).chosen("post"), listOf("author", "b", "c"))

    val author = fresh.withAll(false)
    check("author only", author.chosen("post"), listOf("author"))
    check("says so", author.onlyAuthor, true)
    check("everyone again", author.withAll(true).chosen("post"), listOf("author", "b", "c"))
    check("the author can go too", author.toggled(people[0]).chosen("post"), emptyList())
    check("still nobody else", author.toggled(people[0]).onlyAuthor, true)

    check("with those mentioned, once, without me", without.count(listOf("c", "d", "me"), "me"), 3)
    val nobody = author.toggled(people[0])
    check("nobody", nobody.count(emptyList(), "me"), 0)

    val channel = ReplyChoice().answering("message", "me", listOf(people[0], person("b", initial = false)))
    check("a channel: the author only", channel.chosen("message"), listOf("author"))
    check("that is no change", channel.changed, false)

    val unknown = ReplyChoice().answering("post", "me", null)
    check("not on the device", unknown.chosen("post"), null)
    check("it arrived", unknown.answering("post", "me", people).chosen("post"), listOf("author", "b", "c"))

    val restored = ReplyChoice.restored(without.saved())
    check("after the screen was made again", restored.answering("post", "me", people).chosen("post"), listOf("author", "c"))
    check("nothing to restore", ReplyChoice.restored(ReplyChoice().saved()), ReplyChoice())

    if (failed > 0) exitProcess(1)
    println("OK")
}
