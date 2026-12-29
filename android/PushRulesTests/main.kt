import io.kojira.nosnya.PushRules
import io.kojira.nosnya.PushRules.Accepted
import io.kojira.nosnya.PushRules.Step
import java.net.InetAddress
import kotlin.system.exitProcess

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

fun main() {
    val now = 1_800_000_000L
    val print = PushRules.fingerprint(listOf("a", "b"))
    check("the same parts", PushRules.fingerprint(listOf("a", "b")), print)
    check("a hash", PushRules.isId(print), true)
    check("parts do not run together", PushRules.fingerprint(listOf("ab", "")) == PushRules.fingerprint(listOf("a", "b")), false)
    check("order matters", PushRules.fingerprint(listOf("b", "a")) == print, false)

    fun step(accepted: Accepted?, reading: Boolean = false, declined: String? = null) = PushRules.step(print, accepted, reading, declined, now)
    check("never registered", step(null), Step.Send)
    check("unchanged", step(Accepted(print, now - 1)), Step.Keep)
    check("unchanged for almost 7 days", step(Accepted(print, now - PushRules.LIFETIME + 1)), Step.Keep)
    check("after 7 days", step(Accepted(print, now - PushRules.LIFETIME)), Step.Send)
    check("a date in the future", step(Accepted(print, now + 1)), Step.Send)
    check("changed", step(Accepted("other", now - 1)), Step.Send)
    check("mutes still read", step(Accepted(print, now - 1), reading = true), Step.Wait)
    check("not signed", step(null, declined = print), Step.Declined)
    check("not signed, then changed", step(null, declined = "other"), Step.Send)

    check("this session", PushRules.shows("s", "s", "r", now, now), true)
    check("this registration", PushRules.shows("r", "s", "r", now, now), true)
    check("another account", PushRules.shows("x", "s", "r", now, now), false)
    check("no proof while logged out", PushRules.shows(null, null, null, now, now), false)
    check("late within the clock difference", PushRules.shows("s", "s", null, now - PushRules.CLOCK_DIFFERENCE, now), true)
    check("too late", PushRules.shows("s", "s", null, now - PushRules.CLOCK_DIFFERENCE - 1, now), false)

    check("a keyword", PushRules.validKeyword("ねこ", listOf("いぬ")), true)
    check("a keyword twice", PushRules.validKeyword("Cat", listOf("cAT")), false)
    check("an empty keyword", PushRules.validKeyword("", emptyList()), false)
    check("a keyword with a line break", PushRules.validKeyword("a\nb", emptyList()), false)
    check("the longest keyword", PushRules.validKeyword("あ".repeat(64), emptyList()), true)
    check("a keyword too long", PushRules.validKeyword("あ".repeat(64) + "a", emptyList()), false)

    for (url in listOf("https://example.com/a.jpg", "HTTPS://img.example.com/a?b=c")) check(url, PushRules.imageUrl(url), url)
    for (url in listOf(
        "http://example.com/a.jpg", "https://example.com:8443/a", "https://user@example.com/a", "https://localhost/a", "https://printer.local/a",
        "https://192.0.2.1/a", "https://[2001:db8::1]/a", "https://example.com./a", "file:///a", "not a url", "https://example.com/" + "a".repeat(1024), null,
    )) check("refused: $url", PushRules.imageUrl(url), null)

    fun public(address: String) = PushRules.isPublic(InetAddress.getByName(address))
    for (a in listOf("8.8.8.8", "1.1.1.1", "172.32.0.1", "100.128.0.1", "2606:4700::1", "2400:cb00::1")) check(a, public(a), true)
    for (a in listOf(
        "0.0.0.0", "10.0.0.1", "127.0.0.1", "100.64.0.1", "169.254.169.254", "172.16.0.1", "192.168.1.1", "192.0.2.1", "198.18.0.1", "198.51.100.1", "203.0.113.1",
        "224.0.0.1", "255.255.255.255", "::1", "::", "fe80::1", "fc00::1", "ff02::1", "2001:db8::1", "2002:a00:1::", "64:ff9b::a00:1", "::ffff:10.0.0.1",
    )) check("not public: $a", public(a), false)

    if (failed > 0) exitProcess(1)
    println("push rules: OK")
}
