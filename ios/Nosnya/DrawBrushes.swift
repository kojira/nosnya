import SwiftUI
import UIKit

// Bake speed and grain into ordinary ND paths. Even readers without gesture
// grouping can paint these: no clock, random state or local texture at replay.
enum InkBrush: String, CaseIterable {
    case round = "丸ペン", pencil = "鉛筆", marker = "マーカー", ink = "筆", air = "エアブラシ", crayon = "クレヨン"

    func strokes(_ points: [Point], times: [TimeInterval], color: String, width: Float) -> [Stroke] {
        guard let first = points.first else { return [] }
        var lines = [Stroke]()
        func line(_ path: [Point], _ size: Float, _ alpha: Float) {
            lines.append(Stroke(paint: lines.isEmpty ? 0 : 1, color: color,
                                width: max(0.5, (size * 2).rounded() / 2), opacity: alpha, points: path))
        }
        switch self {
        case .round: line(points, width, 1)
        case .marker: line(points, width * 2.5, 0.38)
        case .air:
            for i in (1...12).reversed() {
                let radius = Float(i) / 12
                line(points, width * 5 * radius, 0.08 * (1 - radius * radius) + 0.009)
            }
        case .ink:
            if points.count == 1 { line(points, width, 1) }
            var weight: Float = 1
            for i in points.indices.dropFirst() {
                let a = points[i - 1], b = points[i]
                let dt = times.count == points.count ? max(0.001, times[i] - times[i - 1]) : 1.0 / 60
                let speed = hypot(b.x - a.x, b.y - a.y) / Float(dt)
                weight = weight * 0.65 + 0.35 * (0.25 + 1.65 / (1 + speed / 420))
                let taper = min(1, Float(points.count - i) / min(7, Float(points.count) * 0.35))
                line([a, b], width * weight * taper, 1)
            }
        case .pencil, .crayon:
            let wax = self == .crayon
            let size = max(1, width * (wax ? 3 : 0.65))
            line(points, size, wax ? 0.32 : 0.45)
            // Sample by distance, not touch frequency. Store small irregular
            // pigment dashes in clusters, leaving the paper between them visible.
            var seed = first.x.bitPattern ^ first.y.bitPattern ^ 0x61309d
            func random() -> Float {
                seed = seed &* 1664525 &+ 1013904223
                return Float(seed >> 8) / 16777216
            }
            let spacing = max(1.4, size * 0.23)
            var next: Float = 0
            var a = first
            for b in points {
                let dx = b.x - a.x, dy = b.y - a.y, length = hypot(dx, dy)
                while next <= length && lines.count < 8192 {
                    let t = next / max(0.001, length)
                    for _ in 0..<(wax ? 6 : 3) {
                        let angle = random() * 2 * Float.pi, r = sqrt(random()) * size * 0.5
                        let x = a.x + dx * t + cos(angle) * r, y = a.y + dy * t + sin(angle) * r
                        let grain = max(0.5, size * (0.07 + random() * 0.12))
                        line([Point(x: x, y: y), Point(x: x + grain, y: y - grain * 0.65)], grain, wax ? 0.68 : 0.52)
                    }
                    next += spacing
                }
                next -= length
                a = b
            }
        }
        return lines
    }
}

struct BrushSheet: View {
    @ObservedObject var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List(InkBrush.allCases, id: \.self) { brush in
                Button {
                    doc.ink = brush
                    doc.tool = .pen
                    dismiss()
                } label: {
                    HStack {
                        Text(L(brush.rawValue)).foregroundStyle(.primary)
                        Spacer()
                        Image(uiImage: brush.sample(color: doc.color))
                            .resizable().aspectRatio(contentMode: .fit).frame(maxWidth: 154, maxHeight: 44)
                            .background(Color.white).clipShape(RoundedRectangle(cornerRadius: 8))
                            .accessibilityHidden(true)
                        Image(systemName: "checkmark").opacity(doc.ink == brush ? 1 : 0)
                    }
                }
                .accessibilityAddTraits(doc.ink == brush ? .isSelected : [])
            }
            .navigationTitle("ブラシ").navigationBarTitleDisplayMode(.inline)
        }
        .presentationDetents([.height(500), .large])
    }
}

extension InkBrush {
    func sample(color: String) -> UIImage {
        let points = (0...64).map { i in Point(x: 18 + Float(i) * 1.85, y: 22 + sin(Float(i) / 10) * 8) }
        let lines = strokes(points, times: [], color: color.lowercased() == "#ffffff" ? "#333333" : color, width: 6)
        return UIGraphicsImageRenderer(size: CGSize(width: 154, height: 44)).image { c in
            DrawRender.paint(lines[...], in: c.cgContext)
        }
    }
}

extension DrawDocument {
    /// Sample the visible composite once. Store the selected connected area,
    /// not the sampling image or references to other (possibly locked) layers.
    func bucket(at point: CGPoint) {
        let w = Int(drawing.width), h = Int(drawing.height)
        guard activeLayer?.visible == true, !isBase(active), !activeIsPixel,
              point.x >= 0, point.y >= 0, point.x < CGFloat(w), point.y < CGFloat(h),
              w * h <= 4096 * 4096,
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let data = ctx.data else { return }
        // Match UIKit’s top-left canvas origin to the first row in memory.
        ctx.translateBy(x: 0, y: CGFloat(h))
        ctx.scaleBy(x: 1, y: -1)
        DrawRender.draw(drawing, in: ctx)
        let pixels = data.assumingMemoryBound(to: UInt32.self)
        let start = Int(point.y) * w + Int(point.x), target = pixels[start]
        let visited = ~target
        var stack = [start], lines = [Stroke]()
        while let index = stack.popLast() {
            guard pixels[index] == target else { continue }
            let row = index / w, left = row * w, right = left + w - 1
            var lo = index, hi = index
            while lo > left && pixels[lo - 1] == target { lo -= 1 }
            while hi < right && pixels[hi + 1] == target { hi += 1 }
            for i in lo...hi { pixels[i] = visited }
            for offset in [-w, w] where lo + offset >= 0 && hi + offset < w * h {
                var inside = false
                for j in (lo + offset)...(hi + offset) {
                    let match = pixels[j] == target
                    if match && !inside { stack.append(j) }
                    inside = match
                }
            }
            guard lines.count < 32768 else { notice = L("上限を超えています"); return }
            let y = Float(row) + 0.5
            let a = Point(x: Float(lo - left) + 0.5, y: y)
            let b = Point(x: Float(hi - left) + 0.5, y: y)
            lines.append(Stroke(paint: lines.isEmpty ? 2 : 3, color: color, width: 1, opacity: 1, points: lo == hi ? [a] : [a, b]))
        }
        add(strokes: lines)
    }
}
