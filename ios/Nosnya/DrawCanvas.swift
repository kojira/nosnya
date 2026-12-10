import SwiftUI
import UIKit

// MARK: - Model

/// Editable drawing state for the canvas. The Rust `Drawing` record is the
/// saved form; this keeps undo history and the active layer.
@MainActor
final class DrawDocument: ObservableObject {
    @Published var drawing: Drawing
    @Published var active = 0
    @Published var tool: DrawTool = .pen
    @Published var color = "#222222"
    @Published var width: Float = 4
    /// 0..1+ share of the 100 KB budget (updated after each stroke)
    @Published var budget: Float = 0
    @Published var recentColors: [String] = ["#222222", "#e94560", "#4d96ff", "#3dd6a3", "#ffb648", "#ffffff"]

    private var undoStack: [Drawing] = []
    private var redoStack: [Drawing] = []
    let id: String

    init(id: String = UUID().uuidString, drawing: Drawing? = nil, width: UInt32 = 800, height: UInt32 = 800) {
        self.id = id
        self.drawing = drawing ?? Drawing(width: width, height: height, background: "#ffffff",
                                          layers: [Layer(name: "レイヤー 1", visible: true, opacity: 1, author: "", strokes: [], pixels: nil)])
    }

    var canUndo: Bool { !undoStack.isEmpty }
    var canRedo: Bool { !redoStack.isEmpty }
    var activeLayer: Layer? { drawing.layers.indices.contains(active) ? drawing.layers[active] : nil }

    private func snapshot() {
        undoStack.append(drawing)
        if undoStack.count > 50 { undoStack.removeFirst() }
        redoStack.removeAll()
    }

    func undo() { guard let d = undoStack.popLast() else { return }; redoStack.append(drawing); drawing = d; refresh() }
    func redo() { guard let d = redoStack.popLast() else { return }; undoStack.append(drawing); drawing = d; refresh() }

    func add(stroke: Stroke) {
        guard drawing.layers.indices.contains(active), drawing.layers[active].visible else { return }
        snapshot()
        drawing.layers[active].strokes.append(stroke)
        if !recentColors.contains(stroke.color) { recentColors.insert(stroke.color, at: 0); recentColors = Array(recentColors.prefix(8)) }
        refresh()
    }

    /// Eraser: removes whole strokes (on the active layer) that pass within `r` of `p`.
    func erase(at p: CGPoint, radius r: CGFloat) {
        guard drawing.layers.indices.contains(active) else { return }
        let strokes = drawing.layers[active].strokes
        let keep = strokes.filter { !DrawDocument.hits($0, p, r) }
        guard keep.count != strokes.count else { return }
        snapshot()
        drawing.layers[active].strokes = keep
        refresh()
    }

    static func hits(_ s: Stroke, _ p: CGPoint, _ r: CGFloat) -> Bool {
        let rr = r + CGFloat(s.width) / 2
        let pts = s.points
        if pts.count == 1 { return hypot(CGFloat(pts[0].x) - p.x, CGFloat(pts[0].y) - p.y) <= rr }
        for i in 1..<pts.count {
            let a = CGPoint(x: CGFloat(pts[i - 1].x), y: CGFloat(pts[i - 1].y))
            let b = CGPoint(x: CGFloat(pts[i].x), y: CGFloat(pts[i].y))
            if segDist(p, a, b) <= rr { return true }
        }
        return false
    }

    static func segDist(_ p: CGPoint, _ a: CGPoint, _ b: CGPoint) -> CGFloat {
        let dx = b.x - a.x, dy = b.y - a.y
        let len2 = dx * dx + dy * dy
        guard len2 > 0 else { return hypot(p.x - a.x, p.y - a.y) }
        let t = max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2))
        return hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy))
    }

    // layers
    func addLayer() {
        guard drawing.layers.count < 8 else { return }
        snapshot()
        drawing.layers.append(Layer(name: "レイヤー \(drawing.layers.count + 1)", visible: true, opacity: 1, author: "", strokes: [], pixels: nil))
        active = drawing.layers.count - 1
    }
    func deleteLayer(_ i: Int) {
        guard drawing.layers.count > 1, drawing.layers.indices.contains(i) else { return }
        snapshot()
        drawing.layers.remove(at: i)
        active = min(active, drawing.layers.count - 1)
        refresh()
    }
    func moveLayer(_ i: Int, by d: Int) {
        let j = i + d
        guard drawing.layers.indices.contains(i), drawing.layers.indices.contains(j) else { return }
        snapshot()
        drawing.layers.swapAt(i, j)
        if active == i { active = j } else if active == j { active = i }
    }
    func toggleVisible(_ i: Int) { snapshot(); drawing.layers[i].visible.toggle() }
    func setOpacity(_ i: Int, _ v: Float) { drawing.layers[i].opacity = v }

    func refresh() {
        let d = drawing
        Task.detached(priority: .utility) {
            let b = drawBudget(drawing: d)
            await MainActor.run { self.budget = b }
        }
        DrawDrafts.save(self)
    }
}

enum DrawTool { case pen, eraser }

// MARK: - Drafts (device only, never sent to relays)

enum DrawDrafts {
    static var dir: URL {
        let d = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("drafts", isDirectory: true)
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }

    @MainActor static func save(_ doc: DrawDocument) {
        let svg = drawSvg(drawing: doc.drawing)
        try? svg.write(to: dir.appendingPathComponent("\(doc.id).svg"), atomically: true, encoding: .utf8)
    }

    static func list() -> [(id: String, date: Date)] {
        let fm = FileManager.default
        let files = (try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        return files.filter { $0.pathExtension == "svg" }.compactMap { u in
            let d = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return (u.deletingPathExtension().lastPathComponent, d)
        }.sorted { $0.date > $1.date }
    }

    static func load(_ id: String) -> Drawing? {
        guard let s = try? String(contentsOf: dir.appendingPathComponent("\(id).svg"), encoding: .utf8) else { return nil }
        return drawDecode(content: s)
    }

    static func delete(_ id: String) { try? FileManager.default.removeItem(at: dir.appendingPathComponent("\(id).svg")) }
}

// MARK: - Rendering

enum DrawRender {
    static func color(_ hex: String) -> UIColor {
        var h = hex.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "#", with: "")
        if h.count == 3 { h = h.map { "\($0)\($0)" }.joined() }
        let v = UInt32(h, radix: 16) ?? 0
        return UIColor(red: CGFloat((v >> 16) & 0xff) / 255, green: CGFloat((v >> 8) & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: 1)
    }

    static func path(_ s: Stroke) -> CGPath {
        let p = CGMutablePath()
        guard let f = s.points.first else { return p }
        p.move(to: CGPoint(x: CGFloat(f.x), y: CGFloat(f.y)))
        if s.points.count == 1 { p.addLine(to: CGPoint(x: CGFloat(f.x), y: CGFloat(f.y))) }
        // smooth: quadratic curves through midpoints
        if s.points.count >= 3 {
            for i in 1..<(s.points.count - 1) {
                let a = s.points[i], b = s.points[i + 1]
                p.addQuadCurve(to: CGPoint(x: CGFloat((a.x + b.x) / 2), y: CGFloat((a.y + b.y) / 2)), control: CGPoint(x: CGFloat(a.x), y: CGFloat(a.y)))
            }
            let l = s.points[s.points.count - 1]
            p.addLine(to: CGPoint(x: CGFloat(l.x), y: CGFloat(l.y)))
        } else {
            for q in s.points.dropFirst() { p.addLine(to: CGPoint(x: CGFloat(q.x), y: CGFloat(q.y))) }
        }
        return p
    }

    /// Draws `d` into `ctx` (in drawing coordinates). `upTo`: number of strokes
    /// to draw, counted across layers bottom to top (for the animation); nil = all.
    static func draw(_ d: Drawing, in ctx: CGContext, upTo: Int? = nil) {
        if !d.background.isEmpty {
            ctx.setFillColor(color(d.background).cgColor)
            ctx.fill(CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)))
        }
        var left = upTo ?? Int.max
        for l in d.layers where l.visible {
            guard left > 0 else { break }
            ctx.saveGState()
            ctx.setAlpha(CGFloat(l.opacity))
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            if let g = l.pixels {
                drawPixels(g, d, in: ctx, upTo: &left)
            } else {
                ctx.setLineCap(.round); ctx.setLineJoin(.round)
                for s in l.strokes {
                    guard left > 0 else { break }
                    ctx.setStrokeColor(color(s.color).withAlphaComponent(CGFloat(s.opacity)).cgColor)
                    ctx.setLineWidth(CGFloat(s.width))
                    ctx.addPath(path(s))
                    ctx.strokePath()
                    left -= 1
                }
            }
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
    }

    static func drawPixels(_ g: PixelGrid, _ d: Drawing, in ctx: CGContext, upTo left: inout Int) {
        let n = Int(g.size)
        let side = CGFloat(min(d.width, d.height))
        let cell = side / CGFloat(n)
        let ox = (CGFloat(d.width) - side) / 2, oy = (CGFloat(d.height) - side) / 2
        let cells: [Int] = g.order.isEmpty ? Array(0..<(n * n)) : g.order.map(Int.init)
        for i in cells {
            guard left > 0 else { return }
            guard i < g.cells.count else { continue }
            let c = Int(g.cells[i])
            guard c > 0, c <= g.palette.count else { continue }
            ctx.setFillColor(color(g.palette[c - 1]).cgColor)
            ctx.fill(CGRect(x: ox + CGFloat(i % n) * cell, y: oy + CGFloat(i / n) * cell, width: cell + 0.5, height: cell + 0.5))
            left -= 1
        }
    }

    /// total animation steps: strokes + painted cells
    static func steps(_ d: Drawing) -> Int {
        d.layers.filter(\.visible).reduce(0) { $0 + ($1.pixels.map { $0.order.isEmpty ? $0.cells.filter { $0 > 0 }.count : $0.order.count } ?? $1.strokes.count) }
    }

    static func image(_ d: Drawing, maxSide: CGFloat, upTo: Int? = nil) -> UIImage {
        let scale = maxSide / CGFloat(max(d.width, d.height))
        let size = CGSize(width: CGFloat(d.width) * scale, height: CGFloat(d.height) * scale)
        let fmt = UIGraphicsImageRendererFormat(); fmt.scale = 1
        return UIGraphicsImageRenderer(size: size, format: fmt).image { c in
            c.cgContext.scaleBy(x: scale, y: scale)
            draw(d, in: c.cgContext, upTo: upTo)
        }
    }
}

// MARK: - Canvas view (UIKit: touches, pinch/pan, live stroke)

final class CanvasView: UIView {
    var doc: DrawDocument?
    /// drawing -> view: scale and offset (pinch / pan)
    private(set) var zoom: CGFloat = 1
    private(set) var pan: CGPoint = .zero
    private var current: [Point] = []
    private var cache: UIImage?
    private var cacheKey = -1

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = UIColor.secondarySystemBackground
        isMultipleTouchEnabled = true
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:)))
        let pan2 = UIPanGestureRecognizer(target: self, action: #selector(onPan(_:)))
        pan2.minimumNumberOfTouches = 2
        let undo2 = UITapGestureRecognizer(target: self, action: #selector(onUndo))
        undo2.numberOfTouchesRequired = 2
        let redo3 = UITapGestureRecognizer(target: self, action: #selector(onRedo))
        redo3.numberOfTouchesRequired = 3
        [pinch, pan2, undo2, redo3].forEach { $0.cancelsTouchesInView = true; addGestureRecognizer($0) }
    }
    required init?(coder: NSCoder) { fatalError() }

    func fit() {
        guard let d = doc?.drawing, bounds.width > 0 else { return }
        let s = min(bounds.width / CGFloat(d.width), bounds.height / CGFloat(d.height))
        zoom = s
        pan = CGPoint(x: (bounds.width - CGFloat(d.width) * s) / 2, y: (bounds.height - CGFloat(d.height) * s) / 2)
        setNeedsDisplay()
    }

    override func layoutSubviews() { super.layoutSubviews(); if zoom == 1 && pan == .zero { fit() } }

    private func toDrawing(_ p: CGPoint) -> CGPoint { CGPoint(x: (p.x - pan.x) / zoom, y: (p.y - pan.y) / zoom) }

    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        let c = g.location(in: self)
        let before = toDrawing(c)
        zoom = max(0.2, min(12, zoom * g.scale)); g.scale = 1
        pan = CGPoint(x: c.x - before.x * zoom, y: c.y - before.y * zoom)
        current = []
        setNeedsDisplay()
    }
    @objc private func onPan(_ g: UIPanGestureRecognizer) {
        let t = g.translation(in: self); g.setTranslation(.zero, in: self)
        pan.x += t.x; pan.y += t.y
        current = []
        setNeedsDisplay()
    }
    @objc private func onUndo() { current = []; Task { @MainActor in doc?.undo(); invalidate() } }
    @objc private func onRedo() { current = []; Task { @MainActor in doc?.redo(); invalidate() } }

    func invalidate() { cacheKey = -1; setNeedsDisplay() }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard event?.allTouches?.count == 1, let t = touches.first else { current = []; return }
        let p = toDrawing(t.location(in: self))
        if doc?.tool == .eraser { Task { @MainActor in doc?.erase(at: p, radius: 10 / zoom); invalidate() }; return }
        current = [Point(x: Float(p.x), y: Float(p.y))]
        setNeedsDisplay()
    }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard event?.allTouches?.count == 1, let t = touches.first else { current = []; setNeedsDisplay(); return }
        if doc?.tool == .eraser {
            let p = toDrawing(t.location(in: self))
            Task { @MainActor in doc?.erase(at: p, radius: 10 / zoom); invalidate() }
            return
        }
        guard !current.isEmpty else { return }
        for ct in event?.coalescedTouches(for: t) ?? [t] {
            let p = toDrawing(ct.location(in: self))
            if let l = current.last, hypot(CGFloat(l.x) - p.x, CGFloat(l.y) - p.y) < 0.6 / zoom { continue }
            current.append(Point(x: Float(p.x), y: Float(p.y)))
        }
        setNeedsDisplay()
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard !current.isEmpty, let doc else { return }
        let s = Stroke(color: doc.color, width: doc.width, opacity: 1, points: current)
        current = []
        Task { @MainActor in doc.add(stroke: s); invalidate() }
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { current = []; setNeedsDisplay() }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), let doc else { return }
        let d = doc.drawing
        ctx.saveGState()
        ctx.translateBy(x: pan.x, y: pan.y)
        ctx.scaleBy(x: zoom, y: zoom)
        ctx.setShadow(offset: CGSize(width: 0, height: 1 / zoom), blur: 6 / zoom, color: UIColor.black.withAlphaComponent(0.25).cgColor)
        ctx.setFillColor(UIColor.white.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)))
        ctx.setShadow(offset: .zero, blur: 0)
        ctx.clip(to: CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)))
        DrawRender.draw(d, in: ctx)
        if current.count > 0 {
            ctx.setLineCap(.round); ctx.setLineJoin(.round)
            ctx.setStrokeColor(DrawRender.color(doc.color).cgColor)
            ctx.setLineWidth(CGFloat(doc.width))
            ctx.addPath(DrawRender.path(Stroke(color: doc.color, width: doc.width, opacity: 1, points: current)))
            ctx.strokePath()
        }
        ctx.restoreGState()
    }
}

struct CanvasRepresentable: UIViewRepresentable {
    @ObservedObject var doc: DrawDocument
    func makeUIView(context: Context) -> CanvasView { let v = CanvasView(); v.doc = doc; return v }
    func updateUIView(_ v: CanvasView, context: Context) { v.doc = doc; v.invalidate() }
}

// MARK: - Editor screen

struct DrawEditor: View {
    @StateObject var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss
    @State private var showLayers = true
    @State private var showColors = false

    var body: some View {
        VStack(spacing: 0) {
            CanvasRepresentable(doc: doc)
            toolbar
            if showLayers { layerList }
        }
        .navigationTitle("ベクター")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("投稿") {}.disabled(true) // posting comes in step 4
            }
        }
        .sheet(isPresented: $showColors) { ColorSheet(doc: doc).presentationDetents([.medium]) }
        .onAppear { MemLog.shared.mark("draw-editor"); doc.refresh() }
    }

    private var toolbar: some View {
        VStack(spacing: 6) {
            HStack(spacing: 10) {
                toolButton("pencil.tip", on: doc.tool == .pen) { doc.tool = .pen }
                toolButton("eraser", on: doc.tool == .eraser) { doc.tool = .eraser }
                Button { showColors = true } label: {
                    Circle().fill(Color(DrawRender.color(doc.color))).frame(width: 26, height: 26)
                        .overlay(Circle().stroke(Color(.separator), lineWidth: 1))
                        .frame(width: 38, height: 38)
                }
                .accessibilityLabel("色")
                Slider(value: Binding(get: { Double(doc.width) }, set: { doc.width = Float($0) }), in: 1...40)
                    .frame(maxWidth: 120)
                Text("\(Int(doc.width))").font(.caption.monospacedDigit()).frame(width: 22)
                Spacer(minLength: 0)
                toolButton("arrow.uturn.backward", on: false) { doc.undo() }.disabled(!doc.canUndo)
                toolButton("arrow.uturn.forward", on: false) { doc.redo() }.disabled(!doc.canRedo)
                toolButton("square.3.layers.3d", on: showLayers) { withAnimation { showLayers.toggle() } }
            }
            // size budget (100 KB)
            HStack(spacing: 6) {
                ProgressView(value: min(1, Double(doc.budget)))
                    .tint(doc.budget > 0.85 ? .orange : Theme.accent)
                Text(doc.budget > 1 ? "上限を超えています" : "あと \(max(0, Int((1 - doc.budget) * 100)))%")
                    .font(.caption2.monospacedDigit()).foregroundStyle(doc.budget > 1 ? .red : .secondary)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 8)
        .background(.bar)
    }

    private func toolButton(_ sym: String, on: Bool, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Image(systemName: sym).font(.system(size: 17, weight: .semibold))
                .frame(width: 38, height: 38)
                .background(RoundedRectangle(cornerRadius: 10).fill(on ? Theme.accent : Color(.tertiarySystemFill)))
                .foregroundStyle(on ? .white : .primary)
        }
        .buttonStyle(.plain)
    }

    private var layerList: some View {
        VStack(spacing: 4) {
            ForEach(Array(doc.drawing.layers.enumerated()).reversed(), id: \.offset) { i, l in
                HStack(spacing: 8) {
                    Button { doc.toggleVisible(i) } label: { Image(systemName: l.visible ? "eye" : "eye.slash") }.buttonStyle(.plain)
                    Text(l.name).font(.footnote).lineLimit(1)
                    Text("\(l.strokes.count)").font(.caption2.monospacedDigit()).foregroundStyle(.secondary)
                    Spacer()
                    Slider(value: Binding(get: { Double(l.opacity) }, set: { doc.setOpacity(i, Float($0)) }), in: 0...1).frame(width: 80)
                    Button { doc.moveLayer(i, by: 1) } label: { Image(systemName: "chevron.up") }.buttonStyle(.plain).disabled(i == doc.drawing.layers.count - 1)
                    Button { doc.moveLayer(i, by: -1) } label: { Image(systemName: "chevron.down") }.buttonStyle(.plain).disabled(i == 0)
                    Button(role: .destructive) { doc.deleteLayer(i) } label: { Image(systemName: "trash") }.buttonStyle(.plain).disabled(doc.drawing.layers.count <= 1)
                }
                .padding(.horizontal, 10).padding(.vertical, 6)
                .background(RoundedRectangle(cornerRadius: 10).fill(i == doc.active ? Theme.accent.opacity(0.18) : Color(.secondarySystemBackground)))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(i == doc.active ? Theme.accent : .clear))
                .contentShape(Rectangle())
                .onTapGesture { doc.active = i }
            }
            if doc.drawing.layers.count < 8 {
                Button { doc.addLayer() } label: { Label("レイヤーを足す", systemImage: "plus") .font(.footnote) }
                    .padding(.top, 2)
            }
        }
        .padding(.horizontal, 10).padding(.bottom, 8)
        .background(.bar)
    }
}

struct ColorSheet: View {
    @ObservedObject var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss
    static let palette = ["#000000", "#222222", "#666666", "#aaaaaa", "#ffffff", "#e94560", "#ff6b6b", "#ff9f43", "#ffb648", "#ffe066",
                          "#3dd6a3", "#2ecc71", "#4d96ff", "#0abde3", "#8b7cff", "#a55eea", "#f78fb3", "#c8a27c", "#8d5524", "#3c2a21"]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("最近使った色").font(.caption.bold()).foregroundStyle(.secondary)
                    swatches(doc.recentColors)
                    Text("パレット").font(.caption.bold()).foregroundStyle(.secondary)
                    swatches(Self.palette)
                    ColorPicker("ほかの色", selection: Binding(
                        get: { Color(DrawRender.color(doc.color)) },
                        set: { doc.color = Self.hex(UIColor($0)) }), supportsOpacity: false)
                }
                .padding()
            }
            .navigationTitle("色").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完了") { dismiss() } } }
        }
    }

    private func swatches(_ cs: [String]) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 36), spacing: 8)], spacing: 8) {
            ForEach(cs, id: \.self) { c in
                Button { doc.color = c; dismiss() } label: {
                    Circle().fill(Color(DrawRender.color(c))).frame(width: 34, height: 34)
                        .overlay(Circle().stroke(c == doc.color ? Theme.accent : Color(.separator), lineWidth: c == doc.color ? 3 : 1))
                }
                .buttonStyle(.plain)
            }
        }
    }

    static func hex(_ c: UIColor) -> String {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        c.getRed(&r, green: &g, blue: &b, alpha: &a)
        return String(format: "#%02x%02x%02x", Int(max(0, min(1, r)) * 255), Int(max(0, min(1, g)) * 255), Int(max(0, min(1, b)) * 255))
    }
}
