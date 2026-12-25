import CoreGraphics
import CoreText
import Foundation

/// Non-destructive crop of a photo edit. `rect` is in the unrotated photo's
/// drawing coordinates (y down), so strokes, mosaics and stamps keep their
/// coordinates; the quarter turns are applied to the cropped result.
struct PhotoCrop: Equatable {
    var rect: CGRect
    /// counterclockwise quarter turns (0...3)
    var turns = 0

    static func full(_ size: CGSize) -> PhotoCrop { PhotoCrop(rect: CGRect(origin: .zero, size: size)) }

    /// exported size in drawing units
    var outputSize: CGSize { turns % 2 == 0 ? rect.size : CGSize(width: rect.height, height: rect.width) }

    /// drawing coordinates → exported image (y down, `scale` output units per drawing unit)
    func outputTransform(scale: CGFloat = 1) -> CGAffineTransform {
        let w = rect.width, h = rect.height
        let turn: CGAffineTransform
        switch (turns % 4 + 4) % 4 {
        case 1: turn = CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: w)
        case 2: turn = CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: w, ty: h)
        case 3: turn = CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: h, ty: 0)
        default: turn = .identity
        }
        return CGAffineTransform(translationX: -rect.minX, y: -rect.minY)
            .concatenating(turn)
            .concatenating(CGAffineTransform(scaleX: scale, y: scale))
    }

    /// drawing coordinates → the whole photo turned like this crop (the crop screen's space)
    func turnedTransform(photo: CGSize) -> CGAffineTransform {
        PhotoCrop(rect: CGRect(origin: .zero, size: photo), turns: turns).outputTransform()
    }

    /// the crop rectangle in the turned photo's space
    func turnedRect(photo: CGSize) -> CGRect { rect.applying(turnedTransform(photo: photo)).standardized }

    /// a crop from a rectangle in the turned photo's space
    static func fromTurned(_ r: CGRect, turns: Int, photo: CGSize) -> PhotoCrop {
        let t = PhotoCrop(rect: CGRect(origin: .zero, size: photo), turns: turns).outputTransform()
        return PhotoCrop(rect: r.applying(t.inverted()).standardized, turns: turns)
    }

    /// one more counterclockwise quarter turn of the result
    func turned() -> PhotoCrop { PhotoCrop(rect: rect, turns: (turns + 1) % 4) }
}

/// Crop frame aspect choices (width / height of the exported image).
enum CropAspect: String, CaseIterable, Identifiable {
    case free, original, square, r4x3, r3x4, r16x9, r9x16
    var id: String { rawValue }

    /// nil: free; `photo` is the turned photo's size
    func ratio(photo: CGSize) -> CGFloat? {
        switch self {
        case .free: return nil
        case .original: return photo.width / max(photo.height, 1)
        case .square: return 1
        case .r4x3: return 4.0 / 3
        case .r3x4: return 3.0 / 4
        case .r16x9: return 16.0 / 9
        case .r9x16: return 9.0 / 16
        }
    }

    /// the same shape after a quarter turn
    var turned: CropAspect {
        switch self {
        case .r4x3: return .r3x4
        case .r3x4: return .r4x3
        case .r16x9: return .r9x16
        case .r9x16: return .r16x9
        default: return self
        }
    }
}

/// Which frame edges a drag moves (a corner moves two).
struct CropHandle: OptionSet {
    let rawValue: Int
    static let left = CropHandle(rawValue: 1)
    static let right = CropHandle(rawValue: 2)
    static let top = CropHandle(rawValue: 4)
    static let bottom = CropHandle(rawValue: 8)
}

/// Crop frame geometry, all in one space (the turned photo's).
enum CropGeometry {
    /// largest rectangle of `aspect` centred in `r`
    static func fit(aspect: CGFloat, in r: CGRect) -> CGRect {
        var w = r.width, h = w / aspect
        if h > r.height { h = r.height; w = h * aspect }
        return CGRect(x: r.midX - w / 2, y: r.midY - h / 2, width: w, height: h)
    }

    /// slide `r` (no larger than `bounds`) back inside `bounds`
    static func clamp(_ r: CGRect, in bounds: CGRect) -> CGRect {
        var o = r.origin
        o.x = min(max(o.x, bounds.minX), bounds.maxX - r.width)
        o.y = min(max(o.y, bounds.minY), bounds.maxY - r.height)
        return CGRect(origin: o, size: r.size)
    }

    /// Drag `handle` of `r` by `d`, staying inside `bounds`, no smaller than `minSide`,
    /// and keeping `aspect` when set (the opposite corner or edge stays put).
    static func resize(_ r: CGRect, handle: CropHandle, by d: CGPoint, bounds: CGRect, aspect: CGFloat?, minSide: CGFloat) -> CGRect {
        var minX = r.minX, maxX = r.maxX, minY = r.minY, maxY = r.maxY
        if handle.contains(.left) { minX = min(max(bounds.minX, minX + d.x), maxX - minSide) }
        if handle.contains(.right) { maxX = max(min(bounds.maxX, maxX + d.x), minX + minSide) }
        if handle.contains(.top) { minY = min(max(bounds.minY, minY + d.y), maxY - minSide) }
        if handle.contains(.bottom) { maxY = max(min(bounds.maxY, maxY + d.y), minY + minSide) }
        guard let aspect else { return CGRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY) }
        let horizontal = handle.contains(.left) || handle.contains(.right)
        let vertical = handle.contains(.top) || handle.contains(.bottom)
        // room from the fixed side(s) to the bounds
        let roomW = handle.contains(.left) ? r.maxX - bounds.minX : handle.contains(.right) ? bounds.maxX - r.minX
            : 2 * min(r.midX - bounds.minX, bounds.maxX - r.midX)
        let roomH = handle.contains(.top) ? r.maxY - bounds.minY : handle.contains(.bottom) ? bounds.maxY - r.minY
            : 2 * min(r.midY - bounds.minY, bounds.maxY - r.midY)
        var w: CGFloat
        if horizontal && vertical { w = max(maxX - minX, (maxY - minY) * aspect) }
        else if horizontal { w = maxX - minX }
        else { w = (maxY - minY) * aspect }
        w = min(w, roomW, roomH * aspect)
        w = max(w, minSide * max(1, aspect))
        let h = w / aspect
        let x = handle.contains(.left) ? r.maxX - w : handle.contains(.right) ? r.minX : r.midX - w / 2
        let y = handle.contains(.top) ? r.maxY - h : handle.contains(.bottom) ? r.minY : r.midY - h / 2
        return clamp(CGRect(x: x, y: y, width: w, height: h), in: bounds)
    }
}

/// Where a photo is shown in a view: view = point * zoom + pan.
struct PhotoPlacement: Equatable {
    var zoom: CGFloat
    var pan: CGPoint

    /// the whole of `content` centred in `view`
    static func fit(_ content: CGSize, in view: CGSize) -> PhotoPlacement {
        let z = min(view.width / content.width, view.height / content.height)
        return PhotoPlacement(zoom: z, pan: CGPoint(x: (view.width - content.width * z) / 2, y: (view.height - content.height * z) / 2))
    }

    /// The same part of `content`, as much enlarged over its fit as before, after
    /// the view changed size (a fitted photo stays fitted).
    func resized(_ content: CGSize, from old: CGSize, to new: CGSize) -> PhotoPlacement {
        let z = zoom * Self.fit(content, in: new).zoom / Self.fit(content, in: old).zoom
        let middle = CGPoint(x: (old.width / 2 - pan.x) / zoom, y: (old.height / 2 - pan.y) / zoom)
        return PhotoPlacement(zoom: z, pan: CGPoint(x: new.width / 2 - middle.x * z, y: new.height / 2 - middle.y * z))
    }
}

/// An emoji stamp on a photo edit, in drawing coordinates (y down).
struct PhotoStamp: Equatable, Identifiable {
    let id: UUID
    /// the emoji, or a custom emoji's `:shortcode:`
    var emoji: String
    /// custom emoji: its (still) picture
    var image: CGImage?
    var center: CGPoint
    /// font size in drawing units
    var size: CGFloat
    /// clockwise radians
    var angle: CGFloat

    init(id: UUID = UUID(), emoji: String, image: CGImage? = nil, center: CGPoint, size: CGFloat, angle: CGFloat = 0) {
        self.id = id
        self.emoji = emoji
        self.image = image
        self.center = center
        self.size = size
        self.angle = angle
    }

    static let minSize: CGFloat = 8

    /// a custom emoji's drawn size: its own shape, covering as much as an ordinary emoji
    var imageSize: CGSize? {
        guard let image, image.width > 0, image.height > 0 else { return nil }
        let shape = (CGFloat(image.width) / CGFloat(image.height)).squareRoot()
        return CGSize(width: size * 1.1 * shape, height: size * 1.1 / shape)
    }

    /// half the sides of the box that touches pick the stamp in
    var reach: CGSize {
        guard let s = imageSize else { return CGSize(width: size * 0.6, height: size * 0.6) }
        return CGSize(width: s.width / 2 + size * 0.05, height: s.height / 2 + size * 0.05)
    }

    /// is `p` (drawing coordinates) on this stamp, with at least `slop` of reach
    func contains(_ p: CGPoint, slop: CGFloat = 0) -> Bool {
        let dx = p.x - center.x, dy = p.y - center.y
        let c = cos(-angle), s = sin(-angle)
        let x = dx * c - dy * s, y = dx * s + dy * c
        return abs(x) <= max(reach.width, slop) && abs(y) <= max(reach.height, slop)
    }

    /// Draw the emoji centred on `center` in a y-down context.
    func draw(in ctx: CGContext) {
        if let image, let s = imageSize {
            ctx.saveGState()
            ctx.translateBy(x: center.x, y: center.y)
            ctx.rotate(by: angle)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(x: -s.width / 2, y: -s.height / 2, width: s.width, height: s.height))
            ctx.restoreGState()
            return
        }
        let font = CTFontCreateWithName("AppleColorEmoji" as CFString, size, nil)
        let text = NSAttributedString(string: emoji, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font])
        let line = CTLineCreateWithAttributedString(text)
        let box = CTLineGetBoundsWithOptions(line, [])
        ctx.saveGState()
        ctx.translateBy(x: center.x, y: center.y)
        ctx.rotate(by: angle)
        // Core Text draws y-up
        ctx.scaleBy(x: 1, y: -1)
        ctx.textMatrix = .identity
        ctx.textPosition = CGPoint(x: -box.midX, y: -box.midY)
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }
}

extension PhotoCrop {
    /// export size in pixels when the drawing is drawn at `scale` pixels per unit
    func pixelSize(scale: CGFloat) -> (width: Int, height: Int) {
        (max(1, Int((outputSize.width * scale).rounded())), max(1, Int((outputSize.height * scale).rounded())))
    }

    /// Make a y-down context of `pixelSize(scale:)` take drawing coordinates, cropped and turned.
    func apply(to ctx: CGContext, scale: CGFloat) {
        ctx.concatenate(outputTransform(scale: scale))
        ctx.clip(to: rect)
    }
}
