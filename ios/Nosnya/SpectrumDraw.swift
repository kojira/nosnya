import SwiftUI

/// Colours of the levels: the accent turned a little toward pink as bands sit higher
/// and play louder. Light mode is darker and drawn normally; dark mode glows.
struct SpectrumPalette {
    let dark: Bool

    func color(_ t: Float, _ alpha: Double = 1) -> Color {
        var hue = 0.70 + 0.34 * Double(min(1, max(0, t)))
        if hue > 1 { hue -= 1 }
        return Color(hue: hue, saturation: dark ? 0.58 : 0.78, brightness: dark ? 1 : 0.7, opacity: alpha)
    }

    /// Band `b` of `count` at `level`.
    func band(_ b: Int, of count: Int, level: Float, _ alpha: Double = 1) -> Color {
        color(0.65 * Float(b) / Float(max(1, count - 1)) + 0.35 * level, alpha)
    }
}

/// Draws one frame of each look; everything lingering comes from `SpectrumFrame`.
enum SpectrumDraw {
    static func draw(_ effect: SpectrumEffect, _ f: SpectrumFrame, in ctx: GraphicsContext, size: CGSize, palette p: SpectrumPalette) {
        guard !f.levels.isEmpty, size.width > 0, size.height > 0 else { return }
        switch effect {
        case .bars: bars(f, ctx, size, p)
        case .mirror: mirror(f, ctx, size, p)
        case .circle: circle(f, ctx, size, p)
        case .wave: wave(f, ctx, size, p)
        case .particles: particles(f, ctx, size, p)
        case .rings: rings(f, ctx, size, p)
        }
    }

    /// Draws `shapes` blurred underneath (added light in dark mode), then sharp on top.
    static func glowing(_ ctx: GraphicsContext, _ p: SpectrumPalette, radius: CGFloat, _ shapes: (inout GraphicsContext) -> Void) {
        var glow = ctx
        glow.blendMode = p.dark ? .plusLighter : .normal
        glow.opacity = p.dark ? 0.9 : 0.45
        glow.drawLayer { layer in
            layer.addFilter(.blur(radius: radius))
            shapes(&layer)
        }
        var sharp = ctx
        if p.dark { sharp.blendMode = .plusLighter }
        shapes(&sharp)
    }

    /// A smooth line through `points` (Catmull-Rom as cubic curves).
    static func smooth(_ points: [CGPoint], closed: Bool = false) -> Path {
        var path = Path()
        guard points.count > 1 else { return path }
        let n = points.count
        func at(_ i: Int) -> CGPoint { closed ? points[(i % n + n) % n] : points[min(n - 1, max(0, i))] }
        path.move(to: points[0])
        for i in 0..<(closed ? n : n - 1) {
            let p0 = at(i - 1), p1 = at(i), p2 = at(i + 1), p3 = at(i + 2)
            path.addCurve(to: p2,
                          control1: CGPoint(x: p1.x + (p2.x - p0.x) / 6, y: p1.y + (p2.y - p0.y) / 6),
                          control2: CGPoint(x: p2.x - (p3.x - p1.x) / 6, y: p2.y - (p3.y - p1.y) / 6))
        }
        if closed { path.closeSubpath() }
        return path
    }

    // MARK: bars, mirror, circle

    private static func bars(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let n = f.levels.count, gap: CGFloat = 2
        let w = (size.width - gap * CGFloat(n - 1)) / CGFloat(n), top = size.height * 0.92
        func rect(_ b: Int, _ v: Float) -> CGRect {
            let h = max(2, CGFloat(v) * top)
            return CGRect(x: CGFloat(b) * (w + gap), y: size.height - h, width: w, height: h)
        }
        for b in 0..<n {
            ctx.fill(Path(roundedRect: rect(b, f.ghost[b]), cornerRadius: 1.5), with: .color(p.band(b, of: n, level: f.ghost[b], 0.2)))
        }
        glowing(ctx, p, radius: 7) { c in
            for b in 0..<n {
                let r = rect(b, f.levels[b])
                c.fill(Path(roundedRect: r, cornerRadius: min(2, w / 2)), with: .linearGradient(
                    Gradient(colors: [p.band(b, of: n, level: f.levels[b], 0.35), p.band(b, of: n, level: f.levels[b])]),
                    startPoint: CGPoint(x: r.midX, y: r.maxY), endPoint: CGPoint(x: r.midX, y: r.minY)))
                let cap = size.height - max(2, CGFloat(f.caps[b]) * top) - 4
                c.fill(Path(CGRect(x: r.minX, y: cap, width: w, height: 2)), with: .color(p.band(b, of: n, level: f.caps[b], 0.95)))
            }
        }
    }

    private static func mirror(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let n = f.levels.count, gap: CGFloat = 2, mid = size.height / 2
        let w = (size.width - gap * CGFloat(n - 1)) / CGFloat(n), reach = size.height * 0.46
        for b in 0..<n {
            let h = max(1, CGFloat(f.ghost[b]) * reach), x = CGFloat(b) * (w + gap)
            ctx.fill(Path(roundedRect: CGRect(x: x, y: mid - h, width: w, height: 2 * h), cornerRadius: 1.5),
                     with: .color(p.band(b, of: n, level: f.ghost[b], 0.16)))
        }
        glowing(ctx, p, radius: 8) { c in
            for b in 0..<n {
                let v = f.levels[b], h = max(1.5, CGFloat(v) * reach), x = CGFloat(b) * (w + gap)
                let up = CGRect(x: x, y: mid - h, width: w, height: h)
                c.fill(Path(roundedRect: up, cornerRadius: min(2, w / 2)), with: .linearGradient(
                    Gradient(colors: [p.band(b, of: n, level: v, 0.5), p.band(b, of: n, level: v)]),
                    startPoint: CGPoint(x: x, y: mid), endPoint: CGPoint(x: x, y: mid - h)))
                // the reflection below fades away from the middle
                let down = CGRect(x: x, y: mid, width: w, height: h)
                c.fill(Path(roundedRect: down, cornerRadius: min(2, w / 2)), with: .linearGradient(
                    Gradient(colors: [p.band(b, of: n, level: v, 0.6), p.band(b, of: n, level: v, 0)]),
                    startPoint: CGPoint(x: x, y: mid), endPoint: CGPoint(x: x, y: mid + h)))
            }
            c.fill(Path(CGRect(x: 0, y: mid - 0.75, width: size.width, height: 1.5)),
                   with: .color(p.color(0.2, 0.35 + 0.6 * Double(f.kick))))
        }
    }

    private static func circle(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let n = f.levels.count, center = CGPoint(x: size.width / 2, y: size.height / 2)
        let radius = min(size.width, size.height) / 2
        let core = radius * 0.34 * (1 + 0.12 * CGFloat(f.bass) + 0.1 * CGFloat(f.kick))
        let spokes = 2 * n, width = max(2, 2 * .pi * core / CGFloat(spokes) * 0.55)
        func spoke(_ i: Int, _ values: [Float]) -> (Path, Int, Float) {
            // mirrored so both halves match: low notes at the top, high ones at the bottom
            let b = i < n ? i : spokes - 1 - i, v = values[b]
            let angle = Double(f.rotation) + 2 * .pi * Double(i) / Double(spokes) - .pi / 2
            let dir = CGPoint(x: cos(angle), y: sin(angle)), start = core + 3, end = start + 3 + CGFloat(v) * radius * 0.58
            var path = Path()
            path.move(to: CGPoint(x: center.x + dir.x * start, y: center.y + dir.y * start))
            path.addLine(to: CGPoint(x: center.x + dir.x * end, y: center.y + dir.y * end))
            return (path, b, v)
        }
        let halo = core * (1.6 + 0.8 * CGFloat(f.kick))
        var glow = ctx
        if p.dark { glow.blendMode = .plusLighter }
        glow.fill(Path(ellipseIn: CGRect(x: center.x - halo, y: center.y - halo, width: 2 * halo, height: 2 * halo)),
                  with: .radialGradient(Gradient(colors: [p.color(0.1, 0.25 + 0.45 * Double(f.kick)), p.color(0.1, 0)]),
                                        center: center, startRadius: 0, endRadius: halo))
        for i in 0..<spokes {
            let (path, b, v) = spoke(i, f.ghost)
            ctx.stroke(path, with: .color(p.band(b, of: n, level: v, 0.18)), style: StrokeStyle(lineWidth: width, lineCap: .round))
        }
        glowing(ctx, p, radius: 8) { c in
            for i in 0..<spokes {
                let (path, b, v) = spoke(i, f.levels)
                c.stroke(path, with: .color(p.band(b, of: n, level: v)), style: StrokeStyle(lineWidth: width, lineCap: .round))
            }
            c.stroke(Path(ellipseIn: CGRect(x: center.x - core, y: center.y - core, width: 2 * core, height: 2 * core)),
                     with: .color(p.color(0.05, 0.5 + 0.5 * Double(f.kick))), lineWidth: 1.5 + 2 * CGFloat(f.kick))
        }
    }
}
