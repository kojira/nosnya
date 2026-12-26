// Which pastes become attachments (ios/Nosnya/PastedImages.swift), on the Mac host.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}

// text or images
check(PastedImages.wins(over: []), "an image alone")
check(PastedImages.wins(over: ["", " \n"]), "blank text does not count")
check(PastedImages.wins(over: ["https://example.com/cat.png"]), "the image's address")
check(PastedImages.wins(over: [" https://example.com/images?q=tbn:abc \n"]), "an address without a file name")
check(PastedImages.wins(over: ["file:///private/var/cat.png"]), "a file's address")
check(PastedImages.wins(over: ["\u{FFFC}"]), "the stand-in for a picture in rich text")
check(!PastedImages.wins(over: ["42"]), "a spreadsheet cell")
check(!PastedImages.wins(over: ["ねこの写真\nhttps://example.com/cat.png"]), "words with an address")
check(!PastedImages.wins(over: ["https://a.example/1.png https://a.example/2.png"]), "two addresses are text")
check(!PastedImages.wins(over: ["https://example.com/cat.png", "ねこ"]), "text in another item")
check(!PastedImages.wins(over: ["\u{FFFC} caption"]), "rich text with a caption")
check(!PastedImages.wins(over: ["note:cat", "https://"]), "not addresses")

// which form of an item
func picked(_ ids: String...) -> String? { PastedImages.type(among: ids)?.identifier }
check(picked("public.png") == "public.png", "png")
check(picked("public.heic", "public.jpeg") == "public.heic", "the first form is the original")
check(picked("public.jpeg", "public.png") == "public.jpeg", "order kept")
check(picked("public.png", "com.compuserve.gif") == "com.compuserve.gif", "a GIF keeps moving")
check(picked("org.webmproject.webp") == "org.webmproject.webp", "webp")
check(picked("com.apple.uikit.image", "public.png") == "public.png", "archives are skipped")
check(picked("public.url", "public.utf8-plain-text", "public.jpeg") == "public.jpeg", "an image with its address")
check(picked("public.utf8-plain-text") == nil, "text")
check(picked("public.svg-image") == nil, "not readable")
check(picked("public.mpeg-4", "public.jpeg") == nil, "a video with a still")
check(picked("com.apple.live-photo", "public.heic") == "public.heic", "a Live Photo's still")

if failures > 0 { print("\(failures) failed"); exit(1) }
print("paste image: ok")
