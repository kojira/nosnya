import CoreGraphics
import Foundation

/// Where a drawing goes in the picture of an emoji: its empty margins are cut off and the
/// longer side is `side` pixels at most. Tested on the Mac (scripts/draw-emoji-test.sh).
enum DrawEmojiFrame {
    static let side = 256
    /// the drawing is searched for its margins at this size
    private static let searchSide = 1024

    /// The cells of pixel art, in drawing units.
    struct Grid {
        let cell: CGFloat
        let origin: CGPoint
    }

    /// `origin`: the point of the drawing at the top left of the picture.
    struct Frame: Equatable {
        let scale: CGFloat
        let origin: CGPoint
        let width: Int
        let height: Int
    }

    /// The largest picture of `area` within `side`. With a grid a cell takes whole pixels.
    static func frame(_ area: CGRect, side: Int, grid: Grid?) -> Frame {
        if let grid {
            let cells = area.offsetBy(dx: -grid.origin.x, dy: -grid.origin.y).applying(CGAffineTransform(scaleX: 1 / grid.cell, y: 1 / grid.cell))
            let (left, top) = (down(cells.minX), down(cells.minY))
            let most = max(up(cells.maxX) - left, up(cells.maxY) - top, 1)
            let pixels = (CGFloat(side) / most).rounded(.down)
            if pixels >= 1 {
                let (x, y) = (down(cells.minX * pixels), down(cells.minY * pixels))
                let scale = pixels / grid.cell
                return Frame(scale: scale, origin: CGPoint(x: grid.origin.x + x / scale, y: grid.origin.y + y / scale),
                             width: max(1, Int(up(cells.maxX * pixels) - x)), height: max(1, Int(up(cells.maxY * pixels) - y)))
            }
        }
        let scale = CGFloat(side) / max(area.width, area.height)
        return Frame(scale: scale, origin: area.origin, width: max(1, Int((area.width * scale).rounded())), height: max(1, Int((area.height * scale).rounded())))
    }

    // what is on a line but for the rounding belongs to neither side of it
    private static func down(_ v: CGFloat) -> CGFloat { (v + 0.001).rounded(.down) }
    private static func up(_ v: CGFloat) -> CGFloat { (v - 0.001).rounded(.up) }

    /// The picture, or nil when nothing can be seen on the paper. `draw` paints the drawing
    /// without its paper, in drawing units; `paper` is put under it when given.
    static func picture(size: CGSize, grid: Grid?, paper: CGColor?, draw: (CGContext) -> Void) -> CGImage? {
        let canvas = CGRect(origin: .zero, size: size)
        var area = canvas
        // the second time closer, where the first was too coarse for a small drawing
        for _ in 0..<(grid == nil ? 2 : 1) {
            let f = frame(area, side: searchSide, grid: grid)
            guard let ctx = context(f, canvas: canvas) else { return nil }
            draw(ctx)
            guard let ink = ink(ctx) else { return nil }
            area = CGRect(x: f.origin.x + ink.minX / f.scale, y: f.origin.y + ink.minY / f.scale, width: ink.width / f.scale, height: ink.height / f.scale)
                .intersection(canvas)
        }
        guard !area.isEmpty, let ctx = context(frame(area, side: side, grid: grid), canvas: canvas) else { return nil }
        if let paper { ctx.setFillColor(paper); ctx.fill(canvas) }
        draw(ctx)
        return ctx.makeImage()
    }

    private static func context(_ f: Frame, canvas: CGRect) -> CGContext? {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: f.width, height: f.height, bitsPerComponent: 8, bytesPerRow: f.width * 4, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.translateBy(x: 0, y: CGFloat(f.height))
        ctx.scaleBy(x: f.scale, y: -f.scale)
        ctx.translateBy(x: -f.origin.x, y: -f.origin.y)
        ctx.clip(to: canvas)
        return ctx
    }

    /// The part that is not transparent, in pixels from the top left.
    private static func ink(_ ctx: CGContext) -> CGRect? {
        guard let data = ctx.data else { return nil }
        let bytes = data.assumingMemoryBound(to: UInt8.self)
        var (left, right, top, bottom) = (ctx.width, -1, ctx.height, -1)
        for y in 0..<ctx.height {
            let row = bytes + y * ctx.bytesPerRow
            for x in 0..<ctx.width where row[x * 4 + 3] != 0 {
                left = min(left, x); right = max(right, x)
                top = min(top, y); bottom = y
            }
        }
        return right < 0 ? nil : CGRect(x: left, y: top, width: right - left + 1, height: bottom - top + 1)
    }
}
