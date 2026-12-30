// Kind and name of a saved picture or video (ios/Nosnya/MediaFile.swift), on the Mac host.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}

func kind(_ bytes: [UInt8], _ type: String? = nil) -> MediaKind? { MediaKind(head: Data(bytes), contentType: type) }
func kind(_ text: String, _ type: String? = nil) -> MediaKind? { kind(Array(text.utf8), type) }
/// an ISO media file: size, "ftyp", main brand, version, other brands
func ftyp(_ main: String, _ others: String...) -> [UInt8] {
    [0, 0, 0, UInt8(16 + 4 * others.count)] + Array("ftyp\(main)".utf8) + [0, 0, 0, 0] + others.flatMap { Array($0.utf8) }
}

// the contents decide, whatever the server says
check(kind([0xFF, 0xD8, 0xFF, 0xE1], "image/png") == .jpeg, "JPEG")
check(kind([0x89, 0x50, 0x4E, 0x47, 13, 10], "image/jpeg") == .png, "PNG")
check(kind("GIF89a") == .gif, "GIF")
check(kind(Array("RIFF".utf8) + [1, 2, 3, 4] + Array("WEBPVP8X".utf8), "image/jpeg") == .webp, "WebP")
check(kind(Array("RIFF".utf8) + [1, 2, 3, 4] + Array("AVI ".utf8)) == .otherVideo, "AVI")
check(kind([0x49, 0x49, 0x2A, 0]) == .tiff && kind([0x4D, 0x4D, 0, 0x2A]) == .tiff, "TIFF")
check(kind([0x1A, 0x45, 0xDF, 0xA3], "video/mp4") == .webm, "WebM")
check(kind(ftyp("avif", "mif1")) == .avif, "AVIF")
check(kind(ftyp("mif1", "miaf", "avif")) == .avif, "AVIF by a compatible brand")
check(kind(ftyp("heic", "mif1")) == .heic && kind(ftyp("mif1", "heic")) == .heic, "HEIC")
check(kind(ftyp("isom", "iso2", "mp41"), "application/octet-stream") == .mp4, "MP4")
check(kind(ftyp("qt  ")) == .mov && kind([0, 0, 0, 8] + Array("wide".utf8)) == .mov, "QuickTime")
check(kind(ftyp("M4V ")) == .m4v && kind(ftyp("3gp4")) == .threeGP, "M4V, 3GP")
check(kind([0xFF, 0xFF, 0xFF, 0xFF] + Array("ftyp".utf8)) == .mp4, "a cut or wrong header does not crash")
check(kind("<svg xmlns='http://www.w3.org/2000/svg'/>") == .svg, "SVG")
check(kind("\u{FEFF}\n<?xml version='1.0'?><!-- a --><svg/>", "text/plain") == .svg, "SVG after XML")

// not known by the contents: the Content-Type
check(kind([1, 2, 3], "image/x-icon") == .otherImage, "some picture")
check(kind([1, 2, 3], "Video/MP2T; a=b") == .otherVideo, "some video")
check(kind([1, 2, 3], "image/svg+xml; charset=utf-8") == .svg, "SVG by its type")

// not a picture at all
check(kind("<!DOCTYPE html><html><svg/></html>", "text/html") == nil, "a web page")
check(kind("Not found", "text/plain") == nil && kind([]) == nil && kind([1, 2, 3], "application/octet-stream") == nil, "nothing usable")

// names
func name(_ url: String) -> String { MediaFileName.base(url: url) }
check(name("https://a.example/x/photo-1_a.webp?w=100#z") == "photo-1_a", "plain")
check(name("https://a.example/x/%E7%8C%AB.jpg") == "猫", "Japanese")
check(name("https://a.example/..%2F..%2Fetc%2Fpasswd") == "______etc_passwd", "path signs")
check(name("https://a.example/a%00b%0A%5Cc%3A%E2%80%AEd.png") == "a_b__c__d", "control characters")
for u in ["https://a.example", "https://a.example/", "https://a.example/...", "https://a.example/%2F", "https://a.example/.jpg/..", "data:image/png;base64,AA/BB", "", "not a url"] {
    check(name(u) == "nosnya", "no name in \(u): \(name(u))")
}
let long = name("https://a.example/" + String(repeating: "%F0%A0%AE%B7", count: 400) + ".jpg")
check(long.unicodeScalars.count == 60 && long.utf8.count <= 240, "long")
let marks = name("https://a.example/a" + String(repeating: "%CC%81", count: 400) + ".jpg")
check(marks.utf8.count <= 240, "many marks on one letter")
for u in ["https://a.example/a%2Fb.c%2Fd", "https://a.example/%2E%2E", "https://a.example/a.b.c"] {
    check(!name(u).contains("/") && !name(u).contains("."), "no / or . from \(u)")
}

if failures > 0 { print("\(failures) failed"); exit(1) }
print("media file: ok")
