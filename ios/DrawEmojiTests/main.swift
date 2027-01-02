// The picture of an emoji made from a drawing (ios/Nosnya/DrawEmoji.swift), on the Mac host.
import CoreGraphics
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}

/// red, green, blue, alpha at (x, y) from the top left
func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> [UInt8] {
    let data = image.dataProvider!.data! as Data
    let i = y * image.bytesPerRow + x * 4
    return Array(data[i..<(i + 4)])
}

let red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
let white = CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1)
let blue = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)
let canvas = CGSize(width: 800, height: 800)

func picture(_ rects: [(CGRect, CGColor)], size: CGSize = canvas, grid: DrawEmojiFrame.Grid? = nil, paper: CGColor? = nil) -> CGImage? {
    DrawEmojiFrame.picture(size: size, grid: grid, paper: paper) { ctx in
        for (r, c) in rects { ctx.setFillColor(c); ctx.fill(r) }
    }
}

// nothing to see
check(picture([]) == nil, "nothing drawn")
check(picture([], paper: blue) == nil, "paper alone")
check(picture([(CGRect(x: 900, y: 900, width: 50, height: 50), red)]) == nil, "drawn beside the paper")

// margins, shape and size
let wide = picture([(CGRect(x: 100, y: 300, width: 400, height: 100), red)])!
check(wide.width == 256 && wide.height == 64, "wide: \(wide.width)x\(wide.height)")
for (x, y) in [(0, 0), (255, 0), (0, 63), (255, 63)] { check(pixel(wide, x, y)[0] > 200 && pixel(wide, x, y)[3] > 200, "no margin at \(x),\(y)") }
let tall = picture([(CGRect(x: 700, y: 0, width: 50, height: 800), red)])!
check(tall.width == 16 && tall.height == 256, "tall: \(tall.width)x\(tall.height)")
let small = picture([(CGRect(x: 401.3, y: 77.7, width: 3, height: 3), red)])!
check(small.width >= 250 && small.height >= 250 && pixel(small, 8, 8)[3] > 200, "small: \(small.width)x\(small.height)")
let over = picture([(CGRect(x: 600, y: 600, width: 400, height: 400), red)])!
check(over.width == 256 && over.height == 256 && pixel(over, 255, 255)[3] > 200, "cut off where the paper ends")

// two marks: the paper between them is transparent, painted white is not
let marks = [(CGRect(x: 0, y: 0, width: 200, height: 800), red), (CGRect(x: 600, y: 0, width: 200, height: 800), white)]
let clear = picture(marks)!
check(pixel(clear, 128, 128) == [0, 0, 0, 0], "paper is transparent")
check(pixel(clear, 10, 10) == [255, 0, 0, 255], "ink")
check(pixel(clear, 250, 10) == [255, 255, 255, 255], "painted white stays")
let kept = picture(marks, paper: blue)!
check(kept.width == clear.width && kept.height == clear.height, "the paper does not change the size")
check(pixel(kept, 128, 128) == [0, 0, 255, 255], "paper is kept")

// pixel art: cells are whole pixels, whatever their number
for n in [1, 3, 7, 16, 24, 32, 48, 100, 128] {
    let cell = CGFloat(800) / CGFloat(n)
    let grid = DrawEmojiFrame.Grid(cell: cell, origin: .zero)
    let used = max(1, n / 2), at = n / 4
    // a checkerboard of `used` cells each way
    let image = DrawEmojiFrame.picture(size: canvas, grid: grid, paper: nil) { ctx in
        ctx.setShouldAntialias(false)
        for y in 0..<used { for x in 0..<used where (x + y) % 2 == 0 || y == 0 || x == 0 || y == used - 1 || x == used - 1 {
            ctx.setFillColor((x + y) % 2 == 0 ? red : blue)
            ctx.fill(CGRect(x: CGFloat(at + x) * cell, y: CGFloat(at + y) * cell, width: cell, height: cell))
        } }
    }!
    let each = 256 / used
    check(image.width == used * each && image.height == used * each, "grid \(n): \(image.width)x\(image.height)")
    var clean = true
    for y in 0..<image.height { for x in 0..<image.width {
        let (cx, cy) = (x / each, y / each)
        let edge = cx == 0 || cy == 0 || cx == used - 1 || cy == used - 1
        let want: [UInt8] = (cx + cy) % 2 == 0 ? [255, 0, 0, 255] : (edge ? [0, 0, 255, 255] : [0, 0, 0, 0])
        if pixel(image, x, y) != want { clean = false }
    } }
    check(clean, "grid \(n): every pixel is of one cell")
}
// the cells stay whole pixels when the canvas is not square or a line goes past them
let grid = DrawEmojiFrame.Grid(cell: 20, origin: CGPoint(x: 133.3, y: 0))
let f = DrawEmojiFrame.frame(CGRect(x: 133.3 - 7, y: 40, width: 107, height: 60), side: 256, grid: grid)
check(abs(f.scale * 20 - (f.scale * 20).rounded()) < 0.001, "cell in pixels: \(f.scale * 20)")
let shift = (133.3 - f.origin.x) * f.scale
check(abs(shift - shift.rounded()) < 0.001, "cells start on a pixel: \(shift)")
check(f.width <= 256 && f.height <= 256, "within the side")

if failures > 0 { exit(1) }
print("OK")
