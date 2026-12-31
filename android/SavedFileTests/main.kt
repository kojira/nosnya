import io.kojira.nosnya.SavedFile
import kotlin.system.exitProcess

private var failed = 0
private fun <T> check(what: String, got: T, want: T) {
    if (got == want) return
    println("FAILED $what: got $got, want $want")
    failed++
}

private fun name(url: String) = SavedFile.name(url)

/** the MIME type of a file that starts with `head` (one character per byte) */
private fun mime(head: String, contentType: String? = null) = SavedFile.type(head.toByteArray(Charsets.ISO_8859_1), contentType)?.mime

/** the first box of an MP4-like file */
private fun ftyp(main: String, vararg others: String) =
    "\u0000\u0000\u0000" + (16 + 4 * others.size).toChar() + "ftyp" + main + "\u0000\u0000\u0000\u0000" + others.joinToString("") + "\u0000\u0000\u0000\u0008avif"

fun main() {
    // names
    check("plain", name("https://a.example/x/photo-1_b.jpg"), "photo-1_b")
    check("query and fragment", name("https://a.example/photo.jpg?w=1/2.png#a/b"), "photo")
    check("no extension", name("https://a.example/0123abcd"), "0123abcd")
    check("dots inside", name("https://a.example/a.b.c.jpg"), "a_b_c")
    check("not an extension", name("https://a.example/v1.verylongend"), "v1_verylongend")
    check("no path", name("https://a.example"), "nosnya")
    check("only a slash", name("https://a.example/"), "nosnya")
    check("ends with a slash", name("https://a.example/dir/"), "dir")
    check("data URL", name("data:image/png;base64,AAAA/evil.png"), "nosnya")
    check("escaped path", name("https://a.example/..%2F..%2Fetc%2Fpasswd"), "etc_passwd")
    check("escaped backslash and NUL", name("https://a.example/a%5Cb%00c.png"), "a_b_c")
    check("only dots", name("https://a.example/.."), "nosnya")
    check("hidden file", name("https://a.example/.hidden"), "hidden")
    check("Japanese", name("https://a.example/%E7%8C%AB%20%E3%81%AD%E3%81%93.jpg"), "猫_ねこ")
    check("right-to-left mark", name("https://a.example/a%E2%80%AEgpj.png"), "a_gpj")
    check("broken escape", name("https://a.example/50%zz.png"), "50_zz")
    check("plus", name("https://a.example/a+b.png"), "a_b")
    check("too long", name("https://a.example/" + "a".repeat(500) + ".png"), "a".repeat(64))

    // types: by the contents, whatever the server says
    check("JPEG", mime("\u00FF\u00D8\u00FF\u00E1", "image/png"), "image/jpeg")
    check("PNG", mime("\u0089PNG\r\n\u001A\n....", "text/plain"), "image/png")
    check("GIF", mime("GIF89a.."), "image/gif")
    check("WebP", mime("RIFF\u0001\u0002\u0003\u0004WEBPVP8X"), "image/webp")
    check("other RIFF", mime("RIFF\u0001\u0002\u0003\u0004WAVEfmt "), null)
    check("BMP", mime("BM\u0001\u0002\u0003\u0004\u0000\u0000\u0000\u0000"), "image/bmp")
    check("text that starts with BM", mime("BMW is a car maker"), null)
    check("MP4", mime(ftyp("isom", "iso2", "avc1", "mp41")), "video/mp4")
    check("MOV", mime(ftyp("qt  ")), "video/quicktime")
    check("old MOV", mime("\u0000\u0000\u0000\u0008wide\u0000\u0000\u0000\u0000mdat"), "video/quicktime")
    check("3GP", mime(ftyp("3gp5", "isom")), "video/3gpp")
    check("AVIF", mime(ftyp("avif", "mif1", "miaf")), "image/avif")
    check("AVIF named second", mime(ftyp("mif1", "avif")), "image/avif")
    check("HEIC", mime(ftyp("heic", "mif1")), "image/heic")
    check("brands end with their box", mime(ftyp("mif1", "miaf")), "image/heif")
    check("the server settles an open one", mime(ftyp("mif1", "miaf"), "image/avif; q=1"), "image/avif")
    check("WebM", mime("\u001A\u0045\u00DF\u00A3\u0042\u0082\u0084webm"), "video/webm")
    check("WebM by the server", mime("\u001A\u0045\u00DF\u00A3", "Video/WebM; codecs=vp9"), "video/webm")
    check("Matroska", mime("\u001A\u0045\u00DF\u00A3\u0042\u0082\u0088matroska"), "video/x-matroska")
    check("an error page called a video", mime("<!DOCTYPE html>", "video/mp4"), null)
    check("empty", mime("", "image/jpeg"), null)
    for (n in 0..20) mime(ftyp("mif1", "avif").take(n))
    check("wrong box size", mime("\u00FF\u00FF\u00FF\u00FFftypavif"), "image/avif")

    if (failed > 0) exitProcess(1)
    println("saved-file tests OK")
}
