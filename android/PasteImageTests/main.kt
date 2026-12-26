import io.kojira.nosnya.PastedImages
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import kotlin.system.exitProcess

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

fun main() {
    // text or images
    check("no text", PastedImages.winOver(emptyList()), true)
    check("blank text", PastedImages.winOver(listOf(" \n", "\uFFFC")), true)
    check("the picture's address", PastedImages.winOver(listOf("https://example.com/a.png?w=1 ")), true)
    check("a content address", PastedImages.winOver(listOf("content://media/1")), true)
    check("words", PastedImages.winOver(listOf("hello")), false)
    check("words and an address", PastedImages.winOver(listOf("see https://example.com/a.png")), false)
    check("two addresses", PastedImages.winOver(listOf("https://example.com/a https://example.com/b")), false)
    check("words in a later item", PastedImages.winOver(listOf("https://example.com/a", "hello")), false)
    check("no host", PastedImages.winOver(listOf("https://")), false)
    check("another scheme", PastedImages.winOver(listOf("nostr:npub1")), false)

    // which items
    check("order kept", PastedImages.choose(listOf("image/png", "image/gif", "image/webp"), listOf("image/*"), 10), listOf(0, 1, 2))
    check("videos and files left out", PastedImages.choose(listOf("video/mp4", "IMAGE/HEIC", "application/pdf"), listOf("video/mp4", "image/heic"), 10), listOf(1))
    check("type unknown, only images listed", PastedImages.choose(listOf(null), listOf("image/png"), 10), listOf(0))
    check("type unknown, others listed too", PastedImages.choose(listOf(null), listOf("image/png", "video/mp4"), 10), emptyList<Int>())
    check("only as many as fit", PastedImages.choose(List(12) { "image/png" }, listOf("image/png"), 3), listOf(0, 1, 2))
    check("videos take no place", PastedImages.choose(listOf("video/mp4", "image/png"), emptyList(), 1), listOf(1))
    check("no room", PastedImages.choose(listOf("image/png"), listOf("image/png"), 0), emptyList<Int>())
    check("less than no room", PastedImages.choose(listOf("image/png"), listOf("image/png"), -1), emptyList<Int>())

    // GIF, from the file
    check("GIF89a", PastedImages.isGif("GIF89a".toByteArray()), true)
    check("PNG", PastedImages.isGif("\u0089PNG\r\n".toByteArray(Charsets.ISO_8859_1)), false)
    check("too short", PastedImages.isGif("GIF".toByteArray()), false)

    // the size limit
    val data = ByteArray(200_000) { it.toByte() }
    val out = ByteArrayOutputStream()
    check("exactly the limit", PastedImages.copy(ByteArrayInputStream(data), out, 200_000), true)
    check("bytes unchanged", out.toByteArray().contentEquals(data), true)
    val over = ByteArrayOutputStream()
    check("over the limit", PastedImages.copy(ByteArrayInputStream(data), over, 199_999), false)
    check("nothing written past the limit", over.size() <= 199_999, true)
    check("given up", PastedImages.copy(ByteArrayInputStream(data), ByteArrayOutputStream(), 200_000) { true }, false)

    if (failed > 0) exitProcess(1)
    println("paste-image tests OK")
}
