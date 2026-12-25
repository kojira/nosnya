// Photo crop / stamp geometry and export (ios/Nosnya/PhotoCrop.swift), on the Mac host.
// Synthetic images only: the exported pixels must match what the editor shows.
import CoreGraphics
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}
func near(_ a: CGFloat, _ b: CGFloat, _ eps: CGFloat = 0.001) -> Bool { abs(a - b) <= eps }
func near(_ a: CGPoint, _ b: CGPoint, _ eps: CGFloat = 0.001) -> Bool { near(a.x, b.x, eps) && near(a.y, b.y, eps) }
func near(_ a: CGRect, _ b: CGRect, _ eps: CGFloat = 0.001) -> Bool { near(a.origin, b.origin, eps) && near(a.width, b.width, eps) && near(a.height, b.height, eps) }

/// y-down RGBA context, like UIGraphicsImageRenderer and the WebP encoder's context after its flip
func canvas(_ w: Int, _ h: Int) -> CGContext {
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: 1, y: -1)
    return ctx
}
/// pixel at (x, y) counted from the top-left
func pixel(_ ctx: CGContext, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8) {
    let p = ctx.data!.assumingMemoryBound(to: UInt8.self)
    let i = y * ctx.bytesPerRow + x * 4
    return (p[i], p[i + 1], p[i + 2])
}

enum Hue { case red, green, blue, white, other }
/// colour class of a pixel (colour management shifts exact values a little)
func hue(_ ctx: CGContext, _ x: Int, _ y: Int) -> Hue {
    let p = pixel(ctx, x, y)
    let hi = { (v: UInt8) in v > 200 }, lo = { (v: UInt8) in v < 80 }
    if hi(p.r) && hi(p.g) && hi(p.b) { return .white }
    if hi(p.r) && p.g < 140 && p.b < 140 { return .red }
    if lo(p.r) && hi(p.g) && lo(p.b) { return .green }
    if lo(p.r) && lo(p.g) && hi(p.b) { return .blue }
    return .other
}

/// synthetic 400×300 photo: four coloured quadrants, y-down (red top-left, green top-right,
/// blue bottom-left, white bottom-right)
func quadrants() -> CGImage {
    let ctx = canvas(400, 300)
    let fills: [(CGRect, CGColor)] = [
        (CGRect(x: 0, y: 0, width: 200, height: 150), CGColor(red: 1, green: 0, blue: 0, alpha: 1)),
        (CGRect(x: 200, y: 0, width: 200, height: 150), CGColor(red: 0, green: 1, blue: 0, alpha: 1)),
        (CGRect(x: 0, y: 150, width: 200, height: 150), CGColor(red: 0, green: 0, blue: 1, alpha: 1)),
        (CGRect(x: 200, y: 150, width: 200, height: 150), CGColor(red: 1, green: 1, blue: 1, alpha: 1)),
    ]
    for (r, c) in fills { ctx.setFillColor(c); ctx.fill(r) }
    return ctx.makeImage()!
}

/// export like PhotoMarkup.export: photo, then stamps, through the crop (y-down image drawing)
func export(_ photo: CGImage, crop: PhotoCrop, stamps: [PhotoStamp], scale: CGFloat) -> CGContext {
    let px = crop.pixelSize(scale: scale)
    let ctx = canvas(px.width, px.height)
    ctx.saveGState()
    crop.apply(to: ctx, scale: scale)
    let r = CGRect(x: 0, y: 0, width: photo.width, height: photo.height)
    ctx.saveGState()
    ctx.translateBy(x: 0, y: r.height)
    ctx.scaleBy(x: 1, y: -1)
    ctx.draw(photo, in: r)
    ctx.restoreGState()
    for s in stamps { s.draw(in: ctx) }
    ctx.restoreGState()
    return ctx
}

let photo = quadrants()
let size = CGSize(width: 400, height: 300)

// no crop: same image
do {
    let c = PhotoCrop.full(size)
    check(c.outputSize == size, "full size")
    let out = export(photo, crop: c, stamps: [], scale: 1)
    check(hue(out, 10, 10) == .red, "top-left red")
    check(hue(out, 390, 10) == .green, "top-right green")
    check(hue(out, 10, 290) == .blue, "bottom-left blue")
}

// crop to the green quadrant
do {
    let c = PhotoCrop(rect: CGRect(x: 200, y: 0, width: 200, height: 150))
    let out = export(photo, crop: c, stamps: [], scale: 1)
    check(out.width == 200 && out.height == 150, "crop size")
    check(hue(out, 0, 0) == .green && hue(out, 199, 149) == .green, "only green")
}

// quarter turns of the whole photo: where does the red (top-left) quadrant go
do {
    // counterclockwise: top-left → bottom-left
    let one = export(photo, crop: PhotoCrop(rect: CGRect(origin: .zero, size: size), turns: 1), stamps: [], scale: 1)
    check(one.width == 300 && one.height == 400, "turned size")
    check(hue(one, 10, 390) == .red, "1 turn: red bottom-left")
    check(hue(one, 10, 10) == .green, "1 turn: green top-left")
    let two = export(photo, crop: PhotoCrop(rect: CGRect(origin: .zero, size: size), turns: 2), stamps: [], scale: 1)
    check(hue(two, 390, 290) == .red, "2 turns: red bottom-right")
    let three = export(photo, crop: PhotoCrop(rect: CGRect(origin: .zero, size: size), turns: 3), stamps: [], scale: 1)
    check(hue(three, 290, 10) == .red, "3 turns: red top-right")
    check(hue(three, 290, 390) == .green, "3 turns: green bottom-right")
    check(hue(three, 10, 10) == .blue, "3 turns: blue top-left")
}

// crop + turn + scale: the turned crop's top-left is the crop's top-right
do {
    let c = PhotoCrop(rect: CGRect(x: 100, y: 50, width: 200, height: 200), turns: 1)
    let out = export(photo, crop: c, stamps: [], scale: 0.5)
    check(out.width == 100 && out.height == 100, "scaled turned crop size")
    check(hue(out, 5, 5) == .green, "turned crop top-left green")
    check(hue(out, 5, 95) == .red, "turned crop bottom-left red")
    check(hue(out, 95, 95) == .blue, "turned crop bottom-right blue")
}

// transforms map points the way the export draws them
do {
    let c = PhotoCrop(rect: CGRect(x: 100, y: 50, width: 200, height: 120), turns: 1)
    let t = c.outputTransform()
    check(near(CGPoint(x: 300, y: 50).applying(t), CGPoint(x: 0, y: 0)), "top-right → top-left")
    check(near(CGPoint(x: 100, y: 170).applying(t), CGPoint(x: 120, y: 200)), "bottom-left → bottom-right")
    // turned space round trip
    for turns in 0..<4 {
        let crop = PhotoCrop(rect: CGRect(x: 30, y: 40, width: 150, height: 90), turns: turns)
        let back = PhotoCrop.fromTurned(crop.turnedRect(photo: size), turns: turns, photo: size)
        check(near(back.rect, crop.rect) && back.turns == turns, "turned round trip \(turns)")
        check(near(crop.turned().turned().turned().turned().rect, crop.rect), "four turns")
    }
}

// stamps: position, size and angle land where the editor puts them
do {
    let star = PhotoStamp(emoji: "🟥", center: CGPoint(x: 300, y: 225), size: 60)
    let plain = export(photo, crop: .full(size), stamps: [], scale: 1)
    let stamped = export(photo, crop: .full(size), stamps: [star], scale: 1)
    check(hue(plain, 300, 225) == .white && hue(stamped, 300, 225) == .red, "stamp painted at its centre")
    check(hue(stamped, 300, 290) == .white, "nothing below the stamp")
    check(hue(stamped, 360, 225) == .white, "nothing right of the stamp")
    // through a crop and a turn: the same photo point, mapped by the transform
    let crop = PhotoCrop(rect: CGRect(x: 200, y: 150, width: 200, height: 150), turns: 3)
    let out = export(photo, crop: crop, stamps: [star], scale: 2)
    let at = star.center.applying(crop.outputTransform(scale: 2))
    check(near(at, CGPoint(x: 150, y: 200)), "stamp centre mapped")
    check(hue(out, Int(at.x), Int(at.y)) == .red, "stamp at the mapped point")
    // 60 units at scale 2: red within ±45 px, white beyond ±75 px
    check(hue(out, Int(at.x) + 45, Int(at.y)) == .red && hue(out, Int(at.x), Int(at.y) - 45) == .red, "stamp size scaled")
    check(hue(out, Int(at.x) + 75, Int(at.y)) == .white && hue(out, Int(at.x), Int(at.y) - 75) == .white, "stamp no larger")
    check(hue(out, 5, 5) == .white, "rest stays white")
    // hit testing follows the angle
    let tilted = PhotoStamp(emoji: "😺", center: .zero, size: 100, angle: .pi / 4)
    check(tilted.contains(CGPoint(x: 0, y: 80)), "rotated reach along the diagonal")
    check(!tilted.contains(CGPoint(x: 58, y: 58)), "rotated corner is outside")
    check(PhotoStamp(emoji: "😺", center: .zero, size: 100).contains(CGPoint(x: 58, y: 58)), "unrotated corner inside")
}

// custom emoji stamps: own shape, right way up, transparent parts show the photo
do {
    // 300×100, y-down: left third red, middle clear, right third blue over green
    let c = canvas(300, 100)
    for (r, col) in [(CGRect(x: 0, y: 0, width: 100, height: 100), CGColor(red: 1, green: 0, blue: 0, alpha: 1)),
                     (CGRect(x: 200, y: 0, width: 100, height: 50), CGColor(red: 0, green: 0, blue: 1, alpha: 1)),
                     (CGRect(x: 200, y: 50, width: 100, height: 50), CGColor(red: 0, green: 1, blue: 0, alpha: 1))] { c.setFillColor(col); c.fill(r) }
    let blank = canvas(400, 300)
    blank.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1)); blank.fill(CGRect(origin: .zero, size: size))
    let white = blank.makeImage()!
    let s = PhotoStamp(emoji: ":wide:", image: c.makeImage()!, center: CGPoint(x: 200, y: 150), size: 60)
    let box = s.imageSize!
    check(near(box.width / box.height, 3, 0.01), "stamp keeps the picture's shape")
    check(near(box.width * box.height, 66 * 66, 1), "covers as much as an ordinary emoji")
    let out = export(white, crop: .full(size), stamps: [s], scale: 1)
    let dx = Int(box.width / 3), dy = Int(box.height / 4)
    check(hue(out, 200 - dx, 150) == .red, "left part")
    check(hue(out, 200, 150) == .white, "clear part shows the photo")
    check(hue(out, 200 + dx, 150 - dy) == .blue && hue(out, 200 + dx, 150 + dy) == .green, "right way up")
    check(hue(out, 200 - dx, 150 - Int(box.height / 2) - 3) == .white, "no taller than its shape")
    // through a crop and a turn it stays on the same photo point
    let crop = PhotoCrop(rect: CGRect(x: 100, y: 50, width: 200, height: 200), turns: 1)
    let turned = export(white, crop: crop, stamps: [s], scale: 2)
    let at = CGPoint(x: 200 - box.width / 3, y: 150).applying(crop.outputTransform(scale: 2))
    check(hue(turned, Int(at.x), Int(at.y)) == .red, "turned with the photo")
    check(s.contains(CGPoint(x: 200 + box.width / 2, y: 150)) && !s.contains(CGPoint(x: 200, y: 150 + box.width / 2)), "touched where it is drawn")
    // undo compares stamps to see whether a gesture changed anything
    var moved = s; moved.center.x += 1
    check(s == s && s != moved, "stamp equality")
}

// the photo keeps its shape and place when the view around it changes size
do {
    let tall = CGSize(width: 900, height: 1600), wide = CGSize(width: 1600, height: 900)
    let full = CGSize(width: 386, height: 591), low = CGSize(width: 386, height: 237)
    for photo in [tall, wide] {
        let fitted = PhotoPlacement.fit(photo, in: full)
        let small = fitted.resized(photo, from: full, to: low), want = PhotoPlacement.fit(photo, in: low)
        check(near(small.zoom, want.zoom) && near(small.pan, want.pan), "fitted stays fitted")
        let back = small.resized(photo, from: low, to: full)
        check(near(back.zoom, fitted.zoom) && near(back.pan, fitted.pan), "and comes back")
        // zoomed in: the middle of the view stays on the same point of the photo
        let zoomed = PhotoPlacement(zoom: fitted.zoom * 3, pan: CGPoint(x: -100, y: -250))
        let z = zoomed.resized(photo, from: full, to: low)
        check(near((full.width / 2 - zoomed.pan.x) / zoomed.zoom, (low.width / 2 - z.pan.x) / z.zoom)
              && near((full.height / 2 - zoomed.pan.y) / zoomed.zoom, (low.height / 2 - z.pan.y) / z.zoom), "same middle")
        check(near(z.zoom / want.zoom, 3), "same enlargement")
    }
}

// frame resizing
do {
    let bounds = CGRect(origin: .zero, size: size)
    let r = CGRect(x: 100, y: 100, width: 100, height: 100)
    // free: right edge follows, stops at the photo
    check(near(CropGeometry.resize(r, handle: .right, by: CGPoint(x: 50, y: 0), bounds: bounds, aspect: nil, minSide: 20),
               CGRect(x: 100, y: 100, width: 150, height: 100)), "free right edge")
    check(near(CropGeometry.resize(r, handle: .right, by: CGPoint(x: 999, y: 0), bounds: bounds, aspect: nil, minSide: 20).maxX, 400), "edge stops at photo")
    check(near(CropGeometry.resize(r, handle: [.left, .top], by: CGPoint(x: 999, y: 999), bounds: bounds, aspect: nil, minSide: 20),
               CGRect(x: 180, y: 180, width: 20, height: 20)), "minimum size")
    // fixed ratio: the opposite corner stays, the ratio holds, inside the photo
    for aspect: CGFloat in [1, 4.0 / 3, 9.0 / 16] {
        for h: CropHandle in [.left, .right, .top, .bottom, [.left, .top], [.right, .bottom], [.left, .bottom]] {
            for d in [CGPoint(x: 80, y: -40), CGPoint(x: -500, y: 300), CGPoint(x: 10, y: 10)] {
                let out = CropGeometry.resize(r, handle: h, by: d, bounds: bounds, aspect: aspect, minSide: 20)
                check(near(out.width / out.height, aspect, 0.01), "ratio \(aspect) \(h.rawValue)")
                check(bounds.insetBy(dx: -0.01, dy: -0.01).contains(out), "inside \(aspect) \(h.rawValue) \(out)")
                if h == [.right, .bottom] { check(near(out.origin, r.origin), "top-left fixed") }
            }
        }
    }
    let fit = CropGeometry.fit(aspect: 1, in: bounds)
    check(near(fit, CGRect(x: 50, y: 0, width: 300, height: 300)), "fit square")
    check(near(CropAspect.original.ratio(photo: size)!, 4.0 / 3), "original ratio")
    check(CropAspect.r16x9.turned == .r9x16 && CropAspect.square.turned == .square, "turned aspects")
}

if failures > 0 { print("photo crop: \(failures) failure(s)"); exit(1) }
print("photo crop: ok")
