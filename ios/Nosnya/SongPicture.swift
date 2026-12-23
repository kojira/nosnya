import SwiftUI
import IOSurface
import Accelerate

/// A plain sRGB colour that needs no resolving on the drawing thread.
struct Ink {
    var r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat

    init(hue: Double, saturation s: Double, brightness v: Double, opacity: Double) {
        let h = hue * 6, i = floor(h), f = h - i
        let p = v * (1 - s), q = v * (1 - s * f), t = v * (1 - s * (1 - f))
        let c: (Double, Double, Double)
        switch Int(i) % 6 {
        case 0: c = (v, t, p)
        case 1: c = (q, v, p)
        case 2: c = (p, v, t)
        case 3: c = (p, q, v)
        case 4: c = (t, p, v)
        default: c = (v, p, q)
        }
        r = c.0; g = c.1; b = c.2; a = opacity
    }

    init(_ color: Color, dark: Bool) {
        let fixed = UIColor(color).resolvedColor(with: UITraitCollection(userInterfaceStyle: dark ? .dark : .light))
        r = 0; g = 0; b = 0; a = 1
        fixed.getRed(&r, green: &g, blue: &b, alpha: &a)
    }

    func opacity(_ k: Double) -> Ink { var c = self; c.a *= k; return c }
    var cg: CGColor { CGColor(srgbRed: r, green: g, blue: b, alpha: a) }
}

/// The few drawing calls the song pictures need, on a bitmap instead of the GPU: a SwiftUI
/// `Canvas` keeps some 25 MB of GPU buffers while it moves, whatever its size.
struct Pen {
    enum Shading {
        case color(Ink)
        case linearGradient([Ink], startPoint: CGPoint, endPoint: CGPoint)
        case radialGradient([Ink], center: CGPoint, startRadius: CGFloat, endRadius: CGFloat)
    }
    static let space = CGColorSpace(name: CGColorSpace.sRGB)!
    let cg: CGContext
    /// where soft light is drawn before it is laid over the picture
    var glow: Glow?
    var opacity: Double = 1
    var blendMode = CGBlendMode.normal

    /// Fills `path`; while glowing (`spread` > 0) also strokes its edge `spread` wide.
    func fill(_ path: Path, with shading: Shading, spread: CGFloat = 0) {
        paint(shading, solid: { cg.addPath(path.cgPath); cg.fillPath() }, clip: { cg.addPath(path.cgPath); cg.clip() })
        if spread > 0 { stroke(path, with: shading, style: StrokeStyle(lineWidth: spread, lineCap: .round, lineJoin: .round)) }
    }

    func stroke(_ path: Path, with shading: Shading, lineWidth: CGFloat) {
        stroke(path, with: shading, style: StrokeStyle(lineWidth: lineWidth))
    }

    func stroke(_ path: Path, with shading: Shading, style: StrokeStyle) {
        cg.setLineWidth(style.lineWidth); cg.setLineCap(style.lineCap); cg.setLineJoin(style.lineJoin)
        paint(shading, solid: { cg.addPath(path.cgPath); cg.strokePath() },
              clip: { cg.addPath(path.cgPath); cg.replacePathWithStrokedPath(); cg.clip() })
    }

    /// Draws `shapes` at one pixel a point and lays them over the picture enlarged: light has
    /// no fine detail, and wide strokes at full size take most of a frame's time.
    func soft(_ mode: CGBlendMode, _ shapes: (Pen) -> Void) {
        guard let glow else { return shapes(self) }
        memset(glow.cg.data!, 0, glow.cg.bytesPerRow * glow.cg.height)
        shapes(Pen(cg: glow.cg))
        glow.cg.flush(); cg.flush()
        glow.lay(over: cg, adding: mode == .plusLighter)
    }

    /// The small bitmap for light, and the same stretched sideways only: the rows between are
    /// worked out while adding, so no full-size copy is kept.
    final class Glow {
        let cg: CGContext
        private let wide: UnsafeMutablePointer<UInt8>
        private let row: Int, width: Int, height: Int

        /// `full`: the picture's bitmap, `size` in points.
        init?(size: CGSize, full: CGContext) {
            let w = Int(size.width.rounded(.up)), h = Int(size.height.rounded(.up))
            guard let cg = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: Pen.space,
                                     bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
            self.cg = cg
            width = full.width; height = full.height; row = full.width * 4
            wide = .allocate(capacity: row * h)
            cg.translateBy(x: 0, y: CGFloat(h)); cg.scaleBy(x: CGFloat(w) / size.width, y: -CGFloat(h) / size.height)
        }

        deinit { wide.deallocate() }

        func lay(over full: CGContext, adding: Bool) {
            guard let base = full.data?.assumingMemoryBound(to: UInt8.self), full.width == width, full.height == height else { return }
            var small = vImage_Buffer(data: cg.data, height: vImagePixelCount(cg.height), width: vImagePixelCount(cg.width), rowBytes: cg.bytesPerRow)
            var light = vImage_Buffer(data: wide, height: small.height, width: vImagePixelCount(width), rowBytes: row)
            vImageScale_ARGB8888(&small, &light, nil, vImage_Flags(kvImageDoNotTile))
            let step = Float(cg.height) / Float(height), last = cg.height - 1
            for y in 0..<height {
                let at = min(max((Float(y) + 0.5) * step - 0.5, 0), Float(last)), top = Int(at)
                let a = wide + top * row, b = wide + min(top + 1, last) * row
                let k = UInt16((at - Float(top)) * 255), out = base + y * full.bytesPerRow
                adding ? Self.add(a, b, k, to: out, count: row) : Self.cover(a, b, k, to: out, count: row)
            }
        }

        // Plain loops with unchecked sums, which compile to vector code. Nothing overflows:
        // the two shares add up to 256.

        /// Added light: every channel up to full.
        private static func add(_ a: UnsafePointer<UInt8>, _ b: UnsafePointer<UInt8>, _ k: UInt16, to out: UnsafeMutablePointer<UInt8>, count: Int) {
            let j = 256 &- k
            for i in 0..<count {
                let light = UInt8(truncatingIfNeeded: (UInt16(a[i]) &* j &+ UInt16(b[i]) &* k) &>> 8)
                let sum = light &+ out[i]
                out[i] = sum < light ? 255 : sum
            }
        }

        /// Premultiplied colour over the picture.
        private static func cover(_ a: UnsafePointer<UInt8>, _ b: UnsafePointer<UInt8>, _ k: UInt16, to out: UnsafeMutablePointer<UInt8>, count: Int) {
            let j = 256 &- k
            a.withMemoryRebound(to: SIMD4<UInt8>.self, capacity: count / 4) { a in
                b.withMemoryRebound(to: SIMD4<UInt8>.self, capacity: count / 4) { b in
                    out.withMemoryRebound(to: SIMD4<UInt8>.self, capacity: count / 4) { out in
                        for x in 0..<(count / 4) {
                            let light = (SIMD4<UInt16>(truncatingIfNeeded: a[x]) &* j &+ SIMD4<UInt16>(truncatingIfNeeded: b[x]) &* k) &>> 8
                            let under = SIMD4<UInt16>(truncatingIfNeeded: out[x]) &* (255 &- light.w) &+ 128
                            out[x] = SIMD4<UInt8>(truncatingIfNeeded: light &+ ((under &+ (under &>> 8)) &>> 8))
                        }
                    }
                }
            }
        }
    }

    private func paint(_ shading: Shading, solid: () -> Void, clip: () -> Void) {
        cg.setBlendMode(blendMode)
        cg.setAlpha(opacity)
        let ends: CGGradientDrawingOptions = [.drawsBeforeStartLocation, .drawsAfterEndLocation]
        switch shading {
        case .color(let c):
            cg.setFillColor(c.cg); cg.setStrokeColor(c.cg)
            solid()
        case .linearGradient(let colors, let from, let to):
            guard let g = Self.gradient(colors) else { return }
            cg.saveGState(); clip()
            cg.drawLinearGradient(g, start: from, end: to, options: ends)
            cg.restoreGState()
        case .radialGradient(let colors, let center, let from, let to):
            guard let g = Self.gradient(colors) else { return }
            cg.saveGState(); clip()
            cg.drawRadialGradient(g, startCenter: center, startRadius: from, endCenter: center, endRadius: to, options: ends)
            cg.restoreGState()
        }
    }

    private static func gradient(_ colors: [Ink]) -> CGGradient? {
        CGGradient(colorsSpace: space, colors: colors.map(\.cg) as CFArray, locations: nil)
    }
}

/// A moving picture drawn on a background thread into two bitmaps shown in turn.
struct SongPicture: UIViewRepresentable {
    /// Draws one frame; runs on the drawing thread.
    typealias Draw = (Pen, CGSize) -> Void
    /// frames a second; 0 draws once per update
    let rate: Int
    /// drawn once per `backdropKey` and size, copied under every frame
    var backdropKey = ""
    var backdrop: Draw?
    /// Called on the main thread for each frame.
    let frame: () -> Draw

    func makeUIView(context: Context) -> SongPictureView { SongPictureView() }

    func updateUIView(_ view: SongPictureView, context: Context) {
        view.picture = self
        view.refresh()
    }

    static func dismantleUIView(_ view: SongPictureView, coordinator: ()) { view.stop() }
}

final class SongPictureView: UIView {
    fileprivate var picture: SongPicture?
    private var link: CADisplayLink?
    private var drawing = false
    private var again = false
    private let studio = Studio()
    private static let queue = DispatchQueue(label: "song.picture", qos: .userInteractive)

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        layer.contentsGravity = .resize
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { stop() } else { refresh() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        refresh()
    }

    /// Follows the wanted frame rate and draws the current state.
    func refresh() {
        guard window != nil, let picture else { return }
        if picture.rate > 0 {
            if link == nil {
                let l = CADisplayLink(target: Ticker(self), selector: #selector(Ticker.tick))
                l.add(to: .main, forMode: .common)
                link = l
            }
            let rate = Float(picture.rate)
            link?.preferredFrameRateRange = CAFrameRateRange(minimum: rate, maximum: rate, preferred: rate)
        } else {
            link?.invalidate(); link = nil
        }
        draw()
    }

    func stop() {
        link?.invalidate(); link = nil
        layer.contents = nil
        let studio = studio
        Self.queue.async { studio.clear() }
    }

    fileprivate func draw() {
        guard let picture, let window, bounds.width >= 1, bounds.height >= 1 else { return }
        // still busy: skip this frame, but never lose the last state of a still picture
        if drawing { again = true; return }
        drawing = true
        let size = bounds.size, scale = window.screen.scale, paint = picture.frame(), studio = studio
        Self.queue.async { [weak self] in
            let surface = studio.render(size: size, scale: scale, key: picture.backdropKey, backdrop: picture.backdrop, paint: paint)
            DispatchQueue.main.async {
                guard let self else { return }
                self.drawing = false
                guard self.window != nil else { return }
                if let surface {
                    CATransaction.begin(); CATransaction.setDisableActions(true)
                    self.layer.contents = surface
                    CATransaction.commit()
                }
                let missed = self.again
                self.again = false
                guard self.link == nil else { return }
                if surface == nil {
                    // both bitmaps are on screen: a still picture has no next frame, so try again
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.draw() }
                } else if missed {
                    self.draw()
                }
            }
        }
    }

    /// Keeps the display link from holding the view.
    private final class Ticker: NSObject {
        weak var view: SongPictureView?
        init(_ view: SongPictureView) { self.view = view }
        @objc func tick(_ link: CADisplayLink) {
            guard let view else { link.invalidate(); return }
            MainActor.assumeIsolated { view.draw() }
        }
    }

    /// The bitmaps; used on the drawing queue only.
    private final class Studio: @unchecked Sendable {
        private var surfaces: [IOSurface] = []
        private var turn = 0
        private var pixels = (width: 0, height: 0)
        private var backdrop: (key: String, data: Data)?
        private var glow: Pen.Glow?

        func clear() { surfaces = []; backdrop = nil; glow = nil; pixels = (0, 0) }

        func render(size: CGSize, scale: CGFloat, key: String, backdrop draw: SongPicture.Draw?, paint: SongPicture.Draw) -> IOSurface? {
            let width = Int((size.width * scale).rounded()), height = Int((size.height * scale).rounded())
            if pixels != (width, height) { clear(); pixels = (width, height) }
            guard let surface = free(width: width, height: height) else { return nil }
            surface.lock(options: [], seed: nil)
            defer { surface.unlock(options: [], seed: nil) }
            let base = surface.baseAddress, row = surface.bytesPerRow, bytes = row * height
            guard let cg = CGContext(data: base, width: width, height: height, bitsPerComponent: 8, bytesPerRow: row, space: Pen.space,
                                     bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
            // y down, in points
            cg.translateBy(x: 0, y: CGFloat(height)); cg.scaleBy(x: scale, y: -scale)
            if let draw {
                if backdrop?.key != key || backdrop?.data.count != bytes {
                    memset(base, 0, bytes)
                    draw(Pen(cg: cg), size)
                    cg.flush()
                    backdrop = (key, Data(bytes: base, count: bytes))
                } else {
                    backdrop?.data.withUnsafeBytes { _ = memcpy(base, $0.baseAddress!, bytes) }
                }
            } else {
                memset(base, 0, bytes)
            }
            if glow == nil { glow = Pen.Glow(size: size, full: cg) }
            paint(Pen(cg: cg, glow: glow), size)
            cg.flush()
            return surface
        }

        /// A bitmap the screen is not reading; none when both are taken, which skips the frame.
        private func free(width: Int, height: Int) -> IOSurface? {
            for i in surfaces.indices {
                let s = surfaces[(turn + 1 + i) % surfaces.count]
                if !s.isInUse { turn = (turn + 1 + i) % surfaces.count; return s }
            }
            guard surfaces.count < 2 else { return nil }
            let row = IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, width * 4)
            guard let s = IOSurface(properties: [.width: width, .height: height, .bytesPerElement: 4, .bytesPerRow: row,
                                                 .pixelFormat: kCVPixelFormatType_32BGRA]) else { return nil }
            if let profile = Pen.space.copyPropertyList() { IOSurfaceSetValue(s, kIOSurfaceColorSpace, profile) }
            surfaces.append(s)
            turn = surfaces.count - 1
            return s
        }
    }
}
