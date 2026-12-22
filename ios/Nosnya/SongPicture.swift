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

    /// The small bitmap for light and a full-size one to enlarge it into.
    final class Glow {
        let cg: CGContext
        private let wide: UnsafeMutableRawPointer
        private let row: Int, height: Int

        /// `full`: the picture's bitmap, `size` in points.
        init?(size: CGSize, full: CGContext) {
            let w = Int(size.width.rounded(.up)), h = Int(size.height.rounded(.up))
            guard let cg = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: Pen.space,
                                     bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
            self.cg = cg
            row = full.bytesPerRow; height = full.height
            wide = .allocate(byteCount: row * height, alignment: 64)
            cg.translateBy(x: 0, y: CGFloat(h)); cg.scaleBy(x: CGFloat(w) / size.width, y: -CGFloat(h) / size.height)
        }

        deinit { wide.deallocate() }

        func lay(over full: CGContext, adding: Bool) {
            guard let base = full.data, full.bytesPerRow == row, full.height == height else { return }
            var small = vImage_Buffer(data: cg.data, height: vImagePixelCount(cg.height), width: vImagePixelCount(cg.width), rowBytes: cg.bytesPerRow)
            var light = vImage_Buffer(data: wide, height: vImagePixelCount(height), width: vImagePixelCount(full.width), rowBytes: row)
            var picture = vImage_Buffer(data: base, height: light.height, width: light.width, rowBytes: row)
            let flags = vImage_Flags(kvImageDoNotTile)
            vImageScale_ARGB8888(&small, &light, nil, flags)
            guard adding else { vImagePremultipliedAlphaBlend_BGRA8888(&light, &picture, &picture, flags); return }
            // added light: every channel up to full (a plain loop, which compiles to vector code)
            let count = row * height
            let a = wide.assumingMemoryBound(to: UInt8.self), b = base.assumingMemoryBound(to: UInt8.self)
            for i in 0..<count {
                let sum = a[i] &+ b[i]
                b[i] = sum < a[i] ? 255 : sum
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
                if missed, self.link == nil { self.draw() }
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

        /// A bitmap the screen is not reading; a third one only when both are taken.
        private func free(width: Int, height: Int) -> IOSurface? {
            for i in surfaces.indices {
                let s = surfaces[(turn + 1 + i) % surfaces.count]
                if !s.isInUse { turn = (turn + 1 + i) % surfaces.count; return s }
            }
            guard surfaces.count < 3 else { return nil }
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
