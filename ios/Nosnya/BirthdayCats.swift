import SwiftUI

/// Birthday celebration: cat-face balloons float up the screen (like Twitter's
/// birthday balloons). Drawn with Canvas + TimelineView, no images, ~5 seconds,
/// does not take touches.
struct BirthdayCats: View {
    @State private var start = Date()
    @State private var cats: [Cat] = []
    private let duration: Double = 5.5

    struct Cat {
        let x: CGFloat          // 0...1 across
        let delay: Double       // seconds before it starts
        let speed: Double       // screens per second
        let size: CGFloat
        let color: Color
        let sway: Double        // phase
        let face: Int           // expression
    }

    static let palette: [Color] = [
        Color(red: 1.00, green: 0.62, blue: 0.70), Color(red: 1.00, green: 0.80, blue: 0.40),
        Color(red: 0.55, green: 0.80, blue: 1.00), Color(red: 0.70, green: 0.62, blue: 1.00),
        Color(red: 0.50, green: 0.88, blue: 0.70), Color(red: 1.00, green: 0.70, blue: 0.45),
        Color(red: 0.95, green: 0.95, blue: 0.95),
    ]

    var body: some View {
        SwiftUI.TimelineView(.animation) { tl in
            let t = tl.date.timeIntervalSince(start)
            Canvas { ctx, size in
                for c in cats {
                    let lt = t - c.delay
                    guard lt > 0 else { continue }
                    let y = size.height + c.size * 1.6 - CGFloat(lt * c.speed) * size.height
                    guard y > -c.size * 3 else { continue }
                    let x = c.x * size.width + CGFloat(sin(lt * 2.1 + c.sway)) * 18
                    let fade = min(1, max(0, (duration - t) / 0.8))
                    drawCat(&ctx, at: CGPoint(x: x, y: y), size: c.size, color: c.color, face: c.face, tilt: sin(lt * 1.7 + c.sway) * 0.12, alpha: fade)
                }
            }
        }
        .allowsHitTesting(false)
        .ignoresSafeArea()
        .onAppear {
            start = Date()
            cats = (0..<24).map { i in
                Cat(x: CGFloat.random(in: 0.06...0.94),
                    delay: Double(i) * 0.12 + Double.random(in: 0...0.3),
                    speed: Double.random(in: 0.28...0.42),
                    size: CGFloat.random(in: 38...62),
                    color: Self.palette[i % Self.palette.count],
                    sway: Double.random(in: 0...6.28),
                    face: Int.random(in: 0...2))
            }
        }
    }

    /// A cat-face balloon: round head with ears, face, and a string.
    private func drawCat(_ ctx: inout GraphicsContext, at p: CGPoint, size s: CGFloat, color: Color, face: Int, tilt: Double, alpha: Double) {
        var g = ctx
        g.opacity = alpha
        // string
        var string = Path()
        string.move(to: CGPoint(x: p.x, y: p.y + s * 0.5))
        string.addCurve(to: CGPoint(x: p.x + 4, y: p.y + s * 1.5), control1: CGPoint(x: p.x - 8, y: p.y + s * 0.85), control2: CGPoint(x: p.x + 10, y: p.y + s * 1.15))
        g.stroke(string, with: .color(.white.opacity(0.55)), lineWidth: 1.2)
        g.translateBy(x: p.x, y: p.y)
        g.rotate(by: .radians(tilt))
        // ears
        for side in [-1.0, 1.0] {
            var ear = Path()
            ear.move(to: CGPoint(x: side * s * 0.42, y: -s * 0.15))
            ear.addLine(to: CGPoint(x: side * s * 0.36, y: -s * 0.62))
            ear.addLine(to: CGPoint(x: side * s * 0.08, y: -s * 0.40))
            ear.closeSubpath()
            g.fill(ear, with: .color(color))
        }
        // head
        let head = Path(ellipseIn: CGRect(x: -s / 2, y: -s * 0.46, width: s, height: s * 0.92))
        g.fill(head, with: .color(color))
        // shine
        g.fill(Path(ellipseIn: CGRect(x: -s * 0.30, y: -s * 0.32, width: s * 0.16, height: s * 0.10)), with: .color(.white.opacity(0.5)))
        let ink = GraphicsContext.Shading.color(Color(red: 0.18, green: 0.16, blue: 0.24))
        // eyes
        for side in [-1.0, 1.0] {
            var eye = Path()
            let cx = side * s * 0.19, cy = -s * 0.02
            if face == 1 {
                eye.addEllipse(in: CGRect(x: cx - s * 0.05, y: cy - s * 0.06, width: s * 0.10, height: s * 0.12))
                g.fill(eye, with: ink)
            } else {
                // happy closed eyes ^ ^
                eye.move(to: CGPoint(x: cx - s * 0.08, y: cy + s * 0.03))
                eye.addQuadCurve(to: CGPoint(x: cx + s * 0.08, y: cy + s * 0.03), control: CGPoint(x: cx, y: cy - s * 0.08))
                g.stroke(eye, with: ink, style: StrokeStyle(lineWidth: max(1.5, s * 0.05), lineCap: .round))
            }
        }
        // nose + ω mouth
        var mouth = Path()
        mouth.move(to: CGPoint(x: -s * 0.12, y: s * 0.16))
        mouth.addQuadCurve(to: CGPoint(x: 0, y: s * 0.15), control: CGPoint(x: -s * 0.06, y: s * 0.25))
        mouth.addQuadCurve(to: CGPoint(x: s * 0.12, y: s * 0.16), control: CGPoint(x: s * 0.06, y: s * 0.25))
        g.stroke(mouth, with: ink, style: StrokeStyle(lineWidth: max(1.3, s * 0.04), lineCap: .round))
        g.fill(Path(ellipseIn: CGRect(x: -s * 0.035, y: s * 0.09, width: s * 0.07, height: s * 0.05)), with: .color(Color(red: 1, green: 0.5, blue: 0.6)))
        // whiskers
        for side in [-1.0, 1.0] {
            for k in [-1.0, 1.0] {
                var w = Path()
                w.move(to: CGPoint(x: side * s * 0.28, y: s * 0.12 + k * s * 0.03))
                w.addLine(to: CGPoint(x: side * s * 0.50, y: s * 0.10 + k * s * 0.07))
                g.stroke(w, with: .color(Color(red: 0.18, green: 0.16, blue: 0.24).opacity(0.5)), lineWidth: 1)
            }
        }
    }
}
