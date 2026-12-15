import SwiftUI

/// The looks built from what lingers: older frames, sparks and rings.
extension SpectrumDraw {
    static func wave(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let floor = size.height, top = size.height * 0.88
        func points(_ values: [Float]) -> [CGPoint] {
            let n = values.count
            return values.indices.map { b in
                CGPoint(x: size.width * CGFloat(b) / CGFloat(n - 1), y: floor - max(1, CGFloat(values[b]) * top))
            }
        }
        // older frames first, each fainter: the trail behind the line
        let count = f.history.count
        for (i, values) in f.history.enumerated() where i < count - 1 {
            let age = Double(count - 1 - i) / Double(max(1, count - 1))
            ctx.stroke(smooth(points(values)), with: .color(p.color(Float(age) * 0.6, 0.38 * (1 - age))), lineWidth: 1.2)
        }
        let line = smooth(points(f.levels))
        var area = line
        area.addLine(to: CGPoint(x: size.width, y: floor)); area.addLine(to: CGPoint(x: 0, y: floor)); area.closeSubpath()
        ctx.fill(area, with: .linearGradient(Gradient(colors: [p.color(0.25, p.dark ? 0.45 : 0.35), p.color(0, 0.02)]),
                                             startPoint: CGPoint(x: 0, y: floor - top), endPoint: CGPoint(x: 0, y: floor)))
        let stops = (0...6).map { p.color(Float($0) / 6) }
        glowing(ctx, p, radius: 6) { c, spread in
            c.stroke(line, with: .linearGradient(Gradient(colors: stops), startPoint: .zero, endPoint: CGPoint(x: size.width, y: 0)),
                     style: StrokeStyle(lineWidth: 2.5 + spread, lineCap: .round, lineJoin: .round))
        }
    }

    static func particles(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let n = f.levels.count, w = size.width / CGFloat(n)
        // the levels as a soft floor the sparks rise from
        for b in 0..<n {
            let h = CGFloat(f.ghost[b]) * size.height * 0.85
            ctx.fill(Path(CGRect(x: CGFloat(b) * w, y: size.height - h, width: w - 1, height: h)), with: .linearGradient(
                Gradient(colors: [p.band(b, of: n, level: f.ghost[b], 0.0), p.band(b, of: n, level: f.ghost[b], 0.22)]),
                startPoint: CGPoint(x: 0, y: size.height - h), endPoint: CGPoint(x: 0, y: size.height)))
        }
        let flash = size.height * (0.5 + 0.4 * CGFloat(f.kick)), bottom = CGPoint(x: size.width / 2, y: size.height)
        if f.kick > 0.01 {
            var light = ctx
            if p.dark { light.blendMode = .plusLighter }
            light.fill(Path(ellipseIn: CGRect(x: bottom.x - flash, y: bottom.y - flash, width: 2 * flash, height: 2 * flash)),
                       with: .radialGradient(Gradient(colors: [p.color(0.05, 0.45 * Double(f.kick)), p.color(0.05, 0)]),
                                             center: bottom, startRadius: 0, endRadius: flash))
        }
        glowing(ctx, p, radius: 4) { c, spread in
            for s in f.particles {
                let fade = Double(max(0, 1 - s.age / s.life))
                let head = CGPoint(x: CGFloat(s.x) * size.width, y: CGFloat(s.y) * size.height)
                // the streak points back along the velocity: faster, longer
                let tail = CGPoint(x: head.x - CGFloat(s.vx) * size.width * 0.09, y: head.y - CGFloat(s.vy) * size.height * 0.09)
                var streak = Path()
                streak.move(to: tail); streak.addLine(to: head)
                c.stroke(streak, with: .linearGradient(Gradient(colors: [p.color(s.hue, 0), p.color(s.hue, fade)]), startPoint: tail, endPoint: head),
                         style: StrokeStyle(lineWidth: CGFloat(s.size) * 0.8 + spread, lineCap: .round))
                let r = CGFloat(s.size) * (0.6 + 0.4 * CGFloat(fade)) + spread / 2
                c.fill(Path(ellipseIn: CGRect(x: head.x - r, y: head.y - r, width: 2 * r, height: 2 * r)), with: .color(p.color(s.hue, fade)))
            }
        }
    }

    static func rings(_ f: SpectrumFrame, _ ctx: GraphicsContext, _ size: CGSize, _ p: SpectrumPalette) {
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        let reach = hypot(size.width, size.height) / 2
        glowing(ctx, p, radius: 6) { c, spread in
            for ring in f.rings {
                let fade = Double(max(0, 1 - ring.age / ring.life)), r = CGFloat(ring.radius) * reach
                c.stroke(Path(ellipseIn: CGRect(x: center.x - r, y: center.y - r, width: 2 * r, height: 2 * r)),
                         with: .color(p.color(ring.hue, fade * Double(ring.strength))), lineWidth: 1.5 + 4 * CGFloat(ring.strength) * CGFloat(fade) + spread)
            }
        }
        // the current levels as a ring that breathes with the low notes
        let n = f.levels.count, base = min(size.width, size.height) * (0.2 + 0.06 * CGFloat(f.bass))
        func outline(_ values: [Float], scale: CGFloat) -> Path {
            let points = (0..<(2 * n)).map { i -> CGPoint in
                let v = values[i < n ? i : 2 * n - 1 - i]
                let turn: Double = Double(i) / Double(2 * n)
                let angle: Double = 2 * Double.pi * turn - Double.pi / 2 - Double(f.rotation) * 0.5
                let r: CGFloat = base + CGFloat(v) * base * scale
                return CGPoint(x: center.x + CGFloat(cos(angle)) * r, y: center.y + CGFloat(sin(angle)) * r)
            }
            return smooth(points, closed: true)
        }
        ctx.fill(outline(f.ghost, scale: 1.4), with: .color(p.color(0.2, 0.14)))
        glowing(ctx, p, radius: 9) { c, spread in
            let shape = outline(f.levels, scale: 1.4)
            if spread == 0 {
                c.fill(shape, with: .radialGradient(Gradient(colors: [p.color(0.0, 0.05), p.color(0.3, 0.4 + 0.3 * Double(f.kick))]),
                                                    center: center, startRadius: 0, endRadius: base * 2.4))
            }
            c.stroke(shape, with: .color(p.color(0.35, 0.9)), lineWidth: 1.5 + spread)
        }
    }
}
