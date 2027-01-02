import SwiftUI
import UIKit

// MARK: - Model

/// Editable drawing state for the canvas. The Rust `Drawing` record is the
/// saved form; this keeps undo history and the active layer.
@MainActor
final class DrawDocument: ObservableObject {
    @Published var drawing: Drawing
    @Published var active = 0 { didSet { if text != nil { changeText { _ in } } } }
    @Published var ink: InkBrush = .round
    /// another tool puts the text in first; when it cannot go in, the text tool stays
    @Published var tool: DrawTool = .pen { didSet { if oldValue == .text, tool != .text, !finishText() { tool = .text } } }
    /// the text being placed (DrawText.swift), and whether its letters are being typed
    @Published var text: DrawTextItem?
    @Published var typingText = false
    /// the look of the next text
    var lastText: DrawTextItem?
    var textCache = DrawTextCache()
    @Published var color = "#222222"
    @Published var width: Float = 4
    /// 0..1+ share of the 100 KB budget (updated after each stroke)
    @Published var budget: Float = 0
    @Published var recentColors: [String] = ["#222222", "#e94560", "#4d96ff", "#3dd6a3", "#ffb648", "#ffffff"]
    /// pixel layers: brush size in cells (1..4), grid lines, left-right mirror
    @Published var brush = 1
    @Published var showGrid = true
    @Published var mirror = false
    /// short message shown over the canvas (e.g. palette full)
    @Published var notice: String?

    // Photo masks never enter the drawing wire format or draft store.
    var photo: CGImage?
    @Published var masks: [MosaicMask] = []
    @Published var mosaicWidth: Float = 70
    @Published var blockSize: Float = 18
    /// emoji stamps and the crop of a photo edit (local only, like the masks)
    @Published var stamps: [PhotoStamp] = []
    @Published var crop: PhotoCrop?
    /// the crop frame's shape (kept for re-editing)
    @Published var cropAspect: CropAspect = .free
    /// emoji placed by the next tap in the stamp tool (see `chooseStamp`)
    @Published private(set) var stampChoice = ReactionChoice(content: "😺")
    /// the picture of a custom `stampChoice`
    private var stampImage: CGImage?
    enum StampLoad { case ready, loading, failed }
    @Published private(set) var stampLoad = StampLoad.ready
    private var stampTask: Task<Void, Never>?
    /// longest side custom emoji are read at (smaller ones keep their own size)
    private static let stampPixels = 1024
    @Published var selectedStamp: UUID?
    /// long-pressed stamp: the editor offers duplicate / delete
    @Published var stampMenu: UUID?
    private typealias Snapshot = (drawing: Drawing, masks: [MosaicMask], stamps: [PhotoStamp], crop: PhotoCrop?)
    private var current: Snapshot { (drawing, masks, stamps, crop) }
    private func restore(_ s: Snapshot) { drawing = s.drawing; masks = s.masks; stamps = s.stamps; crop = s.crop }
    private var undoStack: [Snapshot] = []
    private var redoStack: [Snapshot] = []
    /// state before the current touch; pushed to undo only when something changed
    private var pending: Drawing?
    let id: String
    /// drawn as pixel art (first layer is a pixel layer)
    let pixelArt: Bool
    /// adding onto someone's drawing: its address, and how many layers at the
    /// bottom belong to it (shown, never edited or posted)
    var parent: String = ""
    var song: String?
    var baseLayers = 0
    static let maxPalette = 64

    init(id: String = UUID().uuidString, drawing: Drawing? = nil, pixelGrid: Int? = nil) {
        self.id = id
        let d = drawing ?? Drawing(width: 800, height: 800, background: "#ffffff",
                                   layers: [DrawDocument.newLayer(L("レイヤー 1"), pixelGrid: pixelGrid)])
        self.drawing = d
        pixelArt = d.layers.first?.pixels != nil
    }

    func withSong(_ source: String?) -> DrawDocument {
        song = source
        if let source { DrawDrafts.saveMeta(id, parent: parent, baseLayers: baseLayers, song: source) }
        return self
    }

    var markup: PhotoMarkup { PhotoMarkup(drawing: drawing, masks: masks, stamps: stamps, crop: crop) }
    var photoSize: CGSize { CGSize(width: CGFloat(drawing.width), height: CGFloat(drawing.height)) }
    var cropOrFull: PhotoCrop { crop ?? .full(photoSize) }

    convenience init(photo: CGImage, previous: DrawDocument?) {
        self.init(drawing: previous?.drawing ?? Drawing(width: UInt32(photo.width), height: UInt32(photo.height), background: "",
                                                        layers: [DrawDocument.newLayer("", pixelGrid: nil)]))
        self.photo = photo
        if let previous {
            masks = previous.masks
            stamps = previous.stamps
            crop = previous.crop
            cropAspect = previous.cropAspect
            stampChoice = previous.stampChoice
            stampImage = previous.stampImage
            if stampChoice.isCustom, stampImage == nil { chooseStamp(stampChoice) }
            undoStack = previous.undoStack
            redoStack = previous.redoStack
            ink = previous.ink
            width = previous.width
            color = previous.color
        }
    }

    static func newLayer(_ name: String, pixelGrid: Int?) -> Layer {
        let g = pixelGrid.map { n in PixelGrid(size: UInt32(n), palette: [], cells: Data(count: n * n), order: []) }
        return Layer(name: name, visible: true, opacity: 1, author: "", strokes: [], pixels: g)
    }

    var canUndo: Bool { !undoStack.isEmpty && text == nil }
    var canRedo: Bool { !redoStack.isEmpty && text == nil }
    var activeLayer: Layer? { drawing.layers.indices.contains(active) ? drawing.layers[active] : nil }
    func isBase(_ i: Int) -> Bool { i < baseLayers }
    /// what gets posted: only my layers when adding onto a drawing
    var ownDrawing: Drawing {
        var d = drawing
        d.layers = Array(d.layers.dropFirst(baseLayers))
        return d
    }

    /// Start an addition: `base` (merged drawing below) at the bottom, one new layer on top.
    convenience init(addingTo parent: String, base: Drawing) {
        let pixel = base.layers.last?.pixels.map { Int($0.size) }
        var d = base
        d.layers.append(DrawDocument.newLayer(L("描き足し"), pixelGrid: pixel))
        self.init(id: UUID().uuidString, drawing: d)
        self.parent = parent
        self.baseLayers = base.layers.count
        self.active = d.layers.count - 1
        DrawDrafts.saveMeta(id, parent: parent, baseLayers: baseLayers)
    }
    var activeIsPixel: Bool { activeLayer?.pixels != nil }

    /// Nothing in it was drawn by someone else.
    func isOnly(by pubkey: String) -> Bool {
        parent.isEmpty || parent.split(separator: ":").dropFirst().first.map(String.init) == pubkey
            && drawing.layers.prefix(baseLayers).allSatisfy { !$0.author.isEmpty && pubkey.hasPrefix($0.author) }
    }

    private func snapshot() { push(current) }
    private func push(_ s: Snapshot) {
        undoStack.append(s)
        if undoStack.count > 50 { undoStack.removeFirst() }
        redoStack.removeAll()
    }

    func undo() { guard text == nil, let d = undoStack.popLast() else { return }; redoStack.append(current); restore(d); dropMissingSelection(); refresh() }
    func redo() { guard text == nil, let d = redoStack.popLast() else { return }; undoStack.append(current); restore(d); dropMissingSelection(); refresh() }
    private func dropMissingSelection() { if let id = selectedStamp, !stamps.contains(where: { $0.id == id }) { selectedStamp = nil } }

    // MARK: photo stamps and crop

    /// stamps before the current stamp gesture; pushed to undo only when something changed
    private var stampsBefore: [PhotoStamp]?

    /// Take `c` for the next stamps. A custom emoji's picture is read first;
    /// `loaded` is called when it can be placed (at once for an ordinary emoji).
    func chooseStamp(_ c: ReactionChoice, loaded: @escaping @MainActor () -> Void = {}) {
        selectedStamp = nil // so that the next tap places it
        if c == stampChoice, c.isCustom {
            if stampImage != nil { loaded(); return }
            if stampTask != nil { return }
        }
        stampTask?.cancel()
        stampTask = nil
        stampChoice = c
        stampImage = nil
        guard let url = c.url else { stampLoad = .ready; loaded(); return }
        stampLoad = .loading
        stampTask = Task { [weak self] in
            let image = await ImageLoader.shared.image(url, px: Self.stampPixels, alpha: true, patient: false)?.cgImage
            guard !Task.isCancelled, let self else { return }
            self.stampTask = nil
            self.stampImage = image
            self.stampLoad = image == nil ? .failed : .ready
            if image != nil { loaded() }
        }
    }

    func placeStamp(at p: CGPoint) {
        guard photo != nil, stampLoad == .ready else { return }
        let side = min(cropOrFull.rect.width, cropOrFull.rect.height)
        // upright on screen: the shown photo is turned counterclockwise by the crop's quarter turns
        let stamp = PhotoStamp(emoji: stampChoice.label, image: stampImage, center: p, size: max(PhotoStamp.minSize, side * 0.18), angle: CGFloat(cropOrFull.turns) * .pi / 2)
        snapshot()
        stamps.append(stamp)
        selectedStamp = stamp.id
    }

    /// topmost stamp under `p` (drawing coordinates)
    func stamp(at p: CGPoint, slop: CGFloat) -> UUID? { stamps.last { $0.contains(p, slop: slop) }?.id }

    func beginStampEdit() { stampsBefore = stamps }
    func changeStamp(_ id: UUID, _ change: (inout PhotoStamp) -> Void) {
        guard let i = stamps.firstIndex(where: { $0.id == id }) else { return }
        change(&stamps[i])
        stamps[i].size = min(max(stamps[i].size, PhotoStamp.minSize), max(photoSize.width, photoSize.height) * 2)
    }
    func endStampEdit() {
        if let before = stampsBefore, before != stamps { push((drawing, masks, before, crop)) }
        stampsBefore = nil
    }

    func duplicateStamp(_ id: UUID) {
        guard let s = stamps.first(where: { $0.id == id }) else { return }
        var copy = PhotoStamp(emoji: s.emoji, image: s.image, center: s.center, size: s.size, angle: s.angle)
        copy.center.x += s.size * 0.3
        copy.center.y += s.size * 0.3
        snapshot()
        stamps.append(copy)
        selectedStamp = copy.id
    }

    func deleteStamp(_ id: UUID) {
        guard stamps.contains(where: { $0.id == id }) else { return }
        snapshot()
        stamps.removeAll { $0.id == id }
        if selectedStamp == id { selectedStamp = nil }
    }

    /// Change the frame's shape: the largest frame of that shape around the current centre.
    func setCropAspect(_ a: CropAspect) {
        cropAspect = a
        let c = cropOrFull
        let turnedPhoto = PhotoCrop(rect: CGRect(origin: .zero, size: photoSize), turns: c.turns).outputSize
        guard let ratio = a.ratio(photo: turnedPhoto) else { return }
        let bounds = CGRect(origin: .zero, size: turnedPhoto)
        let now = c.turnedRect(photo: photoSize)
        var r = CropGeometry.fit(aspect: ratio, in: bounds)
        r.origin = CGPoint(x: now.midX - r.width / 2, y: now.midY - r.height / 2)
        setCrop(.fromTurned(CropGeometry.clamp(r, in: bounds), turns: c.turns, photo: photoSize))
    }

    /// a quarter turn counterclockwise (the frame's shape turns with it)
    func turnCrop() {
        cropAspect = cropAspect.turned
        setCrop(cropOrFull.turned())
    }

    func resetCrop() {
        cropAspect = .free
        setCrop(nil)
    }

    /// nil or a full, unturned crop means no crop
    func setCrop(_ c: PhotoCrop?) {
        let next = c.flatMap { $0 == .full(photoSize) ? nil : $0 }
        guard next != crop else { return }
        snapshot()
        crop = next
    }

    func addMask(_ points: [Point]) {
        guard photo != nil, !points.isEmpty else { return }
        snapshot()
        masks.append(MosaicMask(points: points, width: mosaicWidth, block: blockSize))
    }

    func add(strokes: [Stroke]) {
        guard let stroke = strokes.first, !activeIsPixel else { return }
        guard drawing.layers.indices.contains(active), drawing.layers[active].visible, !isBase(active) else { return }
        snapshot()
        drawing.layers[active].strokes.append(contentsOf: strokes)
        noteColors([stroke.color])
        refresh()
    }

    func noteColors(_ colors: [String]) {
        for c in colors where !recentColors.contains(c) { recentColors.insert(c, at: 0); recentColors = Array(recentColors.prefix(8)) }
    }

    /// Eraser: removes whole strokes (on the active layer) that pass within `r` of `p`.
    func erase(at p: CGPoint, radius r: CGFloat) {
        guard drawing.layers.indices.contains(active), !isBase(active) else { return }
        let strokes = drawing.layers[active].strokes
        var keep = [Stroke]()
        for gesture in DrawRender.gestures(strokes) where !gesture.contains(where: { DrawDocument.hits($0, p, r) }) {
            keep.append(contentsOf: gesture)
        }
        guard keep.count != strokes.count else { return }
        snapshot()
        drawing.layers[active].strokes = keep
        refresh()
    }

    static func hits(_ s: Stroke, _ p: CGPoint, _ r: CGFloat) -> Bool {
        let rr = r + CGFloat(s.width) / 2
        let pts = s.points
        guard !pts.isEmpty else { return false }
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

    // MARK: pixel editing

    /// cell index under a drawing-space point for a pixel grid of size n
    func cell(at p: CGPoint, n: Int) -> (x: Int, y: Int)? {
        let side = CGFloat(min(drawing.width, drawing.height))
        let ox = (CGFloat(drawing.width) - side) / 2, oy = (CGFloat(drawing.height) - side) / 2
        let x = Int(floor((p.x - ox) / side * CGFloat(n))), y = Int(floor((p.y - oy) / side * CGFloat(n)))
        guard (0..<n).contains(x), (0..<n).contains(y) else { return nil }
        return (x, y)
    }

    func beginEdit() { pending = drawing }
    func endEdit() {
        if let p = pending, p != drawing {
            push((p, masks, stamps, crop))
            refresh()
        }
        pending = nil
    }

    /// palette index (1-based) for the current colour, adding it when new; nil when the palette is full
    private func paletteIndex(_ g: inout PixelGrid) -> UInt8? {
        let i = DrawDocument.paletteIndex(&g, color, colors: DrawDocument.maxPalette)
        if i == nil { notice = L("1 枚の絵で使える色は %@ 色までです", DrawDocument.maxPalette) }
        return i
    }

    private static func paletteIndex(_ g: inout PixelGrid, _ color: String, colors: Int) -> UInt8? {
        let c = color.lowercased()
        if let i = g.palette.firstIndex(of: c) { return UInt8(i + 1) }
        // reuse a slot whose colour no longer appears on the grid
        if g.palette.count >= colors {
            let used = Set(g.cells)
            guard let free = g.palette.indices.first(where: { !used.contains(UInt8($0 + 1)) }) else { return nil }
            g.palette[free] = c
            return UInt8(free + 1)
        }
        g.palette.append(c)
        return UInt8(g.palette.count)
    }

    /// `grid` with the cells of a text painted, the border first; nil when it would need more than `colors` colours
    func painted(_ cells: LetterCells, on grid: PixelGrid, color: String, border: String, colors: Int) -> PixelGrid? {
        var g = grid
        for (list, ink) in [(cells.border, border), (cells.text, color)] where !list.isEmpty {
            guard let v = DrawDocument.paletteIndex(&g, ink, colors: colors) else { return nil }
            for i in list { DrawDocument.set(&g, Int(i), v) }
        }
        return g
    }

    func replacePixels(_ g: PixelGrid) {
        snapshot()
        drawing.layers[active].pixels = g
        refresh()
    }

    private static func set(_ g: inout PixelGrid, _ i: Int, _ v: UInt8) {
        guard g.cells.indices.contains(i), g.cells[i] != v || v != 0 else { return }
        if let k = g.order.lastIndex(of: UInt32(i)) {
            if g.cells[i] == v && k == g.order.count - 1 { return }
            g.order.remove(at: k)
        }
        g.cells[i] = v
        if v != 0 { g.order.append(UInt32(i)) }
    }

    /// paint (or erase) the brush along the cells from `from` to `to` (drawing space)
    func paint(from: CGPoint?, to: CGPoint, erase: Bool) {
        guard drawing.layers.indices.contains(active), drawing.layers[active].visible, !isBase(active),
              var g = drawing.layers[active].pixels else { return }
        let n = Int(g.size)
        guard let b = cell(at: to, n: n) else { return }
        let a = from.flatMap { cell(at: $0, n: n) } ?? b
        var v: UInt8 = 0
        if !erase {
            guard let idx = paletteIndex(&g) else { return }
            v = idx
        }
        let r0 = (brush - 1) / 2, r1 = brush / 2
        func stamp(_ cx: Int, _ cy: Int) {
            for y in (cy - r0)...(cy + r1) where (0..<n).contains(y) {
                for x in (cx - r0)...(cx + r1) where (0..<n).contains(x) {
                    DrawDocument.set(&g, y * n + x, v)
                    if mirror { DrawDocument.set(&g, y * n + (n - 1 - x), v) }
                }
            }
        }
        // Bresenham between the previous and current cell so fast drags leave no gaps
        var (x, y) = a
        let dx = abs(b.x - a.x), dy = -abs(b.y - a.y), sx = a.x < b.x ? 1 : -1, sy = a.y < b.y ? 1 : -1
        var err = dx + dy
        while true {
            stamp(x, y)
            if x == b.x && y == b.y { break }
            let e2 = 2 * err
            if e2 >= dy { err += dy; x += sx }
            if e2 <= dx { err += dx; y += sy }
        }
        if !erase && !recentColors.contains(color) { recentColors.insert(color, at: 0); recentColors = Array(recentColors.prefix(8)) }
        drawing.layers[active].pixels = g
    }

    /// flood fill (4-connected, same colour) on the active pixel layer
    func fill(at p: CGPoint) {
        guard drawing.layers.indices.contains(active), drawing.layers[active].visible, !isBase(active),
              var g = drawing.layers[active].pixels else { return }
        let n = Int(g.size)
        guard let c = cell(at: p, n: n), let v = paletteIndex(&g) else { return }
        let start = c.y * n + c.x
        let target = g.cells[start]
        guard target != v else { return }
        snapshot()
        var queue = [start], seen = Set([start]), head = 0
        while head < queue.count {
            let i = queue[head]; head += 1
            DrawDocument.set(&g, i, v)
            let (x, y) = (i % n, i / n)
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] where (0..<n).contains(nx) && (0..<n).contains(ny) {
                let j = ny * n + nx
                if g.cells[j] == target && !seen.contains(j) { seen.insert(j); queue.append(j) }
            }
        }
        drawing.layers[active].pixels = g
        refresh()
    }

    /// eyedropper: colour of the topmost visible thing under the point
    func pick(at p: CGPoint) {
        for l in drawing.layers.reversed() where l.visible {
            if let g = l.pixels {
                let n = Int(g.size)
                if let c = cell(at: p, n: n) {
                    let v = Int(g.cells[c.y * n + c.x])
                    if v > 0, v <= g.palette.count { color = g.palette[v - 1]; tool = .pen; return }
                }
            } else if let s = l.strokes.last(where: { DrawDocument.hits($0, p, 4) }) {
                color = s.color; tool = .pen; return
            }
        }
        if !drawing.background.isEmpty { color = drawing.background; tool = .pen }
    }

    // layers
    func addLayer(pixelGrid: Int? = nil) {
        guard drawing.layers.count - baseLayers < 8 else { return }
        snapshot()
        drawing.layers.append(DrawDocument.newLayer(L("レイヤー %@", drawing.layers.count + 1), pixelGrid: pixelGrid))
        active = drawing.layers.count - 1
    }
    func deleteLayer(_ i: Int) {
        guard drawing.layers.count > baseLayers + 1, drawing.layers.indices.contains(i), !isBase(i) else { return }
        snapshot()
        drawing.layers.remove(at: i)
        active = min(active, drawing.layers.count - 1)
        refresh()
    }
    func moveLayer(_ i: Int, by d: Int) {
        let j = i + d
        guard drawing.layers.indices.contains(i), drawing.layers.indices.contains(j), !isBase(i), !isBase(j) else { return }
        snapshot()
        drawing.layers.swapAt(i, j)
        if active == i { active = j } else if active == j { active = i }
    }
    func toggleVisible(_ i: Int) { guard !isBase(i) else { return }; snapshot(); drawing.layers[i].visible.toggle() }
    func setOpacity(_ i: Int, _ v: Float) { guard !isBase(i) else { return }; drawing.layers[i].opacity = v }

    func refresh() {
        guard photo == nil else { return }
        let d = ownDrawing
        Task.detached(priority: .utility) {
            let b = drawBudget(drawing: d)
            await MainActor.run { self.budget = b }
        }
        DrawDrafts.save(self)
    }
}

enum DrawTool { case pen, eraser, fill, picker, text, mosaic, stamp }

// MARK: - Drafts (device only, never sent to relays)

enum DrawDrafts {
    static var dir: URL {
        let d = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("drafts", isDirectory: true)
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }

    @MainActor static func save(_ doc: DrawDocument) {
        let svg = drawSvg(drawing: doc.drawingWithText)
        try? svg.write(to: dir.appendingPathComponent("\(doc.id).svg"), atomically: true, encoding: .utf8)
    }

    /// additions: which drawing the draft adds onto (Application Support/drafts/<id>.json)
    static func saveMeta(_ id: String, parent: String, baseLayers: Int, song: String? = nil) {
        var object: [String: Any] = ["parent": parent, "base": baseLayers]
        object["song"] = song
        let j = try? JSONSerialization.data(withJSONObject: object)
        try? j?.write(to: dir.appendingPathComponent("\(id).json"))
    }
    static func meta(_ id: String) -> (parent: String, baseLayers: Int, song: String?)? {
        guard let d = try? Data(contentsOf: dir.appendingPathComponent("\(id).json")),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              let p = o["parent"] as? String, let b = o["base"] as? Int else { return nil }
        return (p, b, o["song"] as? String)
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

    static func delete(_ id: String) {
        try? FileManager.default.removeItem(at: dir.appendingPathComponent("\(id).svg"))
        try? FileManager.default.removeItem(at: dir.appendingPathComponent("\(id).json"))
    }
}

/// Short name for a layer's author (first 8 hex of the pubkey).
enum LayerAuthor {
    @MainActor static func name(_ short: String, model: AppModel) -> String {
        guard !short.isEmpty else { return "" }
        if let me = model.engine.myPubkey(), me.hasPrefix(short) { return L("自分") }
        return model.engine.nameByPrefix(prefix: short) ?? short
    }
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
    /// `extra` paints more onto the layer `over`.
    /// `partial` (0..1): how much of the next stroke to draw after `upTo` (animation)
    /// `overlap`: how far a painted cell reaches over the next ones, against gaps between them
    static func draw(_ d: Drawing, in ctx: CGContext, upTo: Int? = nil, partial: CGFloat = 0, overlap: CGFloat = 0.5, over: Int? = nil, extra: ((CGContext) -> Void)? = nil) {
        if !d.background.isEmpty {
            ctx.setFillColor(color(d.background).cgColor)
            ctx.fill(CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)))
        }
        var left = upTo ?? Int.max
        var part = partial
        for (i, l) in d.layers.enumerated() where l.visible {
            guard left > 0 || part > 0 else { break }
            ctx.saveGState()
            ctx.setAlpha(CGFloat(l.opacity))
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            if let g = l.pixels {
                if left <= 0 { part = 0 }
                drawPixels(g, d, in: ctx, upTo: &left, overlap: overlap)
            } else {
                ctx.setLineCap(.round); ctx.setLineJoin(.round)
                if upTo == nil {
                    paint(l.strokes[...], in: ctx)
                } else {
                    for gesture in gestures(l.strokes) {
                        if left <= 0 {
                            guard part > 0 else { break }
                            paint(gesture, in: ctx, fraction: part)
                            part = 0
                            break
                        }
                        paint(gesture, in: ctx)
                        left -= 1
                    }
                }
            }
            if i == over { extra?(ctx) }
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
    }

    static func gestures(_ strokes: [Stroke]) -> [ArraySlice<Stroke>] {
        var result = [ArraySlice<Stroke>]()
        var start = 0
        for i in strokes.indices.dropFirst() where strokes[i].paint & 1 == 0 {
            result.append(strokes[start..<i])
            start = i
        }
        if start < strokes.count { result.append(strokes[start...]) }
        return result
    }

    static func paint(_ lines: ArraySlice<Stroke>, in ctx: CGContext, fraction: CGFloat = 1) {
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.setLineCap(.round); ctx.setLineJoin(.round)
        let count = Int(ceil(CGFloat(lines.count) * fraction))
        for var s in lines.prefix(count) where !s.points.isEmpty {
            let ink = color(s.color).withAlphaComponent(CGFloat(s.opacity)).cgColor
            if s.paint & 2 != 0, let a = s.points.first, let b = s.points.last {
                ctx.setShouldAntialias(false)
                ctx.setFillColor(ink)
                ctx.fill(CGRect(x: CGFloat(a.x) - 0.5, y: CGFloat(a.y) - 0.5, width: CGFloat(b.x - a.x) + 1, height: 1))
                continue
            }
            if fraction < 1, lines.count == 1 {
                s.points = Array(s.points.prefix(Int(ceil(CGFloat(s.points.count) * fraction))))
            }
            ctx.setShouldAntialias(true)
            ctx.setStrokeColor(ink)
            ctx.setLineWidth(CGFloat(s.width))
            ctx.addPath(path(s))
            ctx.strokePath()
        }
    }

    static func drawPixels(_ g: PixelGrid, _ d: Drawing, in ctx: CGContext, upTo left: inout Int, overlap: CGFloat) {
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
            ctx.fill(CGRect(x: ox + CGFloat(i % n) * cell, y: oy + CGFloat(i / n) * cell, width: cell + overlap, height: cell + overlap))
            left -= 1
        }
    }

    /// total animation steps: strokes + painted cells
    static func steps(_ d: Drawing) -> Int {
        d.layers.filter(\.visible).reduce(0) { $0 + ($1.pixels.map { $0.order.isEmpty ? $0.cells.filter { $0 > 0 }.count : $0.order.count } ?? $1.strokes.lazy.filter { $0.paint & 1 == 0 }.count) }
    }

    /// `pixelSharp`: pixel layers drawn without smoothing (cell edges on whole pixels)
    static func image(_ d: Drawing, maxSide: CGFloat, upTo: Int? = nil, pixelSharp: Bool = false) -> UIImage {
        let scale = maxSide / CGFloat(max(d.width, d.height))
        let size = CGSize(width: CGFloat(d.width) * scale, height: CGFloat(d.height) * scale)
        let fmt = UIGraphicsImageRendererFormat(); fmt.scale = 1
        fmt.preferredRange = .standard // drawings are plain sRGB; wide colour would double the size
        return UIGraphicsImageRenderer(size: size, format: fmt).image { c in
            if pixelSharp && d.layers.allSatisfy({ $0.pixels != nil }) { c.cgContext.setShouldAntialias(false) }
            c.cgContext.scaleBy(x: scale, y: scale)
            draw(d, in: c.cgContext, upTo: upTo)
        }
    }

    /// The finished drawing as the picture of an emoji (PNG); nil when nothing can be seen on the paper.
    static func emoji(_ d: Drawing, keepPaper: Bool) -> Data? {
        let side = CGFloat(min(d.width, d.height))
        // the finest cells decide
        let grid = d.layers.filter(\.visible).compactMap { $0.pixels.map { Int($0.size) } }.max().map { n in
            DrawEmojiFrame.Grid(cell: side / CGFloat(n), origin: CGPoint(x: (CGFloat(d.width) - side) / 2, y: (CGFloat(d.height) - side) / 2))
        }
        // a drawing without a paper colour is shown on white
        let paper = keepPaper ? (d.background.isEmpty ? UIColor.white : color(d.background)).cgColor : nil
        var ink = d
        ink.background = ""
        return DrawEmojiFrame.picture(size: CGSize(width: CGFloat(d.width), height: CGFloat(d.height)), grid: grid, paper: paper) { ctx in
            // lines are smooth all the same
            ctx.setShouldAntialias(false)
            draw(ink, in: ctx, overlap: 0)
        }.flatMap { UIImage(cgImage: $0).pngData() }
    }
}

// MARK: - Canvas view (UIKit: touches, pinch/pan, live stroke)

final class CanvasView: UIView {
    var doc: DrawDocument?
    /// asked first at each touch; true: the touch closed a keyboard and does nothing else
    var closesKeyboard: (() -> Bool)?
    /// drawing -> view: scale and offset (pinch / pan)
    private(set) var zoom: CGFloat = 1
    private(set) var pan: CGPoint = .zero
    private var current: [Point] = []
    private var times: [TimeInterval] = []
    /// the finished drawing as it was painted last (it is the same while a line or a text moves)
    private var cache: UIImage?
    private var cacheKey: (drawing: Drawing, zoom: CGFloat, pan: CGPoint, size: CGSize)?
    /// a finger on the canvas with the text tool, and the gestures that change the text
    var textDrag: (start: CGPoint, last: CGPoint)?
    var textMoving = false
    var textTouches = Set<ObjectIdentifier>()
    /// how far the drawing is moved up so that the text stays over the keyboard
    private var lift: CGFloat = 0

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
        let rotate = UIRotationGestureRecognizer(target: self, action: #selector(onRotate(_:)))
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(onHold(_:)))
        pinch.delegate = self
        rotate.delegate = self
        hold.delegate = self
        [pinch, pan2, undo2, redo3, rotate, hold].forEach { $0.cancelsTouchesInView = true; addGestureRecognizer($0) }
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Photo edits show the cropped, turned result: drawing → that space (identity otherwise).
    private var shown: CGAffineTransform { doc.flatMap { $0.photo == nil ? nil : $0.cropOrFull.outputTransform() } ?? .identity }
    private var shownSize: CGSize {
        guard let doc else { return .zero }
        return doc.photo == nil ? CGSize(width: CGFloat(doc.drawing.width), height: CGFloat(doc.drawing.height)) : doc.cropOrFull.outputSize
    }
    /// crop last fitted to the view (a new crop is fitted again)
    private var fittedCrop: PhotoCrop?

    func fit() {
        let size = shownSize
        guard size.width > 0, bounds.width > 0 else { return }
        let s = min(bounds.width / size.width, bounds.height / size.height)
        zoom = s
        pan = CGPoint(x: (bounds.width - size.width * s) / 2, y: (bounds.height - size.height * s) / 2)
        fittedCrop = doc?.crop
        setNeedsDisplay()
    }

    /// size a photo was last placed for
    private var placedSize: CGSize = .zero

    override func layoutSubviews() {
        super.layoutSubviews()
        liftText()
        guard let doc, doc.photo != nil else { if zoom == 1 && pan == .zero { fit() }; return }
        guard bounds.width > 0, bounds.height > 0, bounds.size != placedSize else { return }
        if placedSize == .zero {
            fit()
        } else {
            let p = PhotoPlacement(zoom: zoom, pan: pan).resized(shownSize, from: placedSize, to: bounds.size)
            (zoom, pan) = (p.zoom, p.pan)
            setNeedsDisplay()
        }
        placedSize = bounds.size
    }

    func liftText() {
        pan.y += lift
        lift = 0
        if let doc, doc.typingText, let t = doc.text, bounds.height > 0 {
            let y = t.center.y * zoom + pan.y
            lift = y - min(max(y, min(50, bounds.height / 2)), max(bounds.height - 50, bounds.height / 2))
            pan.y -= lift
        }
        setNeedsDisplay()
    }

    /// after an undo or a new crop the shown photo changes shape
    func refitIfCropChanged() { if let doc, doc.photo != nil, doc.crop != fittedCrop { fit() } }

    /// photo edits: stamps for VoiceOver and UI tests ("2" stamps)
    func updateAccessibility() {
        guard let doc, doc.photo != nil else { return }
        isAccessibilityElement = true
        accessibilityIdentifier = "photoCanvas"
        accessibilityValue = "\(doc.stamps.count)"
    }

    /// The navigation stack's swipe-back gestures (edge, and the iOS 26 full-width
    /// content swipe) would steal horizontal strokes, so they are off while the
    /// canvas is on screen and restored when it leaves.
    private weak var navForSwipe: UINavigationController?
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            var r: UIResponder? = self
            while let n = r?.next { if let nav = n as? UINavigationController { navForSwipe = nav; break }; r = n }
            if navForSwipe == nil, let root = window?.rootViewController { navForSwipe = CanvasView.findNav(root) }
            setSwipeBack(false)
        } else {
            setSwipeBack(true)
        }
    }
    private func setSwipeBack(_ on: Bool) {
        guard let nav = navForSwipe else { return }
        nav.interactivePopGestureRecognizer?.isEnabled = on
        // iOS 26 adds a full-width swipe-back; older SDKs (CI) do not know the property
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) { nav.interactiveContentPopGestureRecognizer?.isEnabled = on }
        #endif
    }
    private static func findNav(_ vc: UIViewController) -> UINavigationController? {
        if let n = vc as? UINavigationController, n.viewControllers.count > 1 { return n }
        for c in vc.children { if let n = findNav(c) { return n } }
        if let p = vc.presentedViewController { return findNav(p) }
        return nil
    }

    private func toShown(_ p: CGPoint) -> CGPoint { CGPoint(x: (p.x - pan.x) / zoom, y: (p.y - pan.y) / zoom) }
    private func toDrawing(_ p: CGPoint) -> CGPoint { toShown(p).applying(shown.inverted()) }
    /// view points per drawing unit
    private var unit: CGFloat { zoom }

    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        if let id = stampGesture(g) {
            doc?.changeStamp(id) { $0.size *= g.scale }
            g.scale = 1
            invalidate()
            return
        }
        let c = g.location(in: self)
        if textGesture(g, at: toDrawing(c), { $0.size *= g.scale }) { g.scale = 1; return }
        let before = toShown(c)
        zoom = max(0.2, min(12, zoom * g.scale)); g.scale = 1
        pan = CGPoint(x: c.x - before.x * zoom, y: c.y - before.y * zoom)
        current = []
        setNeedsDisplay()
    }

    // MARK: stamps

    /// stamp being dragged by one finger
    private var draggedStamp: UUID?
    private var dragLast: CGPoint?
    private var tapStart: CGPoint?
    /// two-finger gestures that scale or turn a stamp, and the stamp
    private var stampTouches = Set<ObjectIdentifier>()
    private var stampTouched: UUID?

    /// the stamp a pinch or rotation acts on (nil: it zooms the canvas)
    private func stampGesture(_ g: UIGestureRecognizer) -> UUID? {
        guard let doc, doc.tool == .stamp else { return nil }
        let key = ObjectIdentifier(g)
        switch g.state {
        case .began:
            current = []
            let p = toDrawing(g.location(in: self))
            // the selected stamp, or the one under the fingers
            let selected = doc.selectedStamp.flatMap { id in doc.stamps.first { $0.id == id } }
            let id = selected.flatMap { $0.contains(p, slop: 60 / unit) ? $0.id : nil } ?? doc.stamp(at: p, slop: 30 / unit)
            guard let id else { return nil }
            if stampTouches.isEmpty { doc.beginStampEdit(); stampTouched = id }
            doc.selectedStamp = stampTouched
            stampTouches.insert(key)
            return stampTouched
        case .changed:
            return stampTouches.contains(key) ? stampTouched : nil
        default:
            guard stampTouches.remove(key) != nil else { return nil }
            if stampTouches.isEmpty { doc.endStampEdit(); let id = stampTouched; stampTouched = nil; return id }
            return stampTouched
        }
    }

    @objc private func onRotate(_ g: UIRotationGestureRecognizer) {
        if textGesture(g, at: toDrawing(g.location(in: self)), { $0.angle += g.rotation }) { g.rotation = 0; return }
        guard let id = stampGesture(g) else { return }
        // the shown photo is only ever turned by quarter turns, which keep angles
        doc?.changeStamp(id) { $0.angle += g.rotation }
        g.rotation = 0
        invalidate()
    }

    @objc private func onHold(_ g: UILongPressGestureRecognizer) {
        guard g.state == .began, let doc, doc.tool == .stamp else { return }
        current = []
        if draggedStamp != nil { doc.endStampEdit(); draggedStamp = nil }
        tapStart = nil
        guard let id = doc.stamp(at: toDrawing(g.location(in: self)), slop: 30 / unit) else { return }
        doc.selectedStamp = id
        doc.stampMenu = id
        invalidate()
    }
    @objc private func onPan(_ g: UIPanGestureRecognizer) {
        let t = g.translation(in: self); g.setTranslation(.zero, in: self)
        pan.x += t.x; pan.y += t.y
        current = []
        setNeedsDisplay()
    }
    @objc private func onUndo() { current = []; Task { @MainActor in doc?.undo(); invalidate() } }
    @objc private func onRedo() { current = []; Task { @MainActor in doc?.redo(); invalidate() } }

    func invalidate() { setNeedsDisplay() }

    /// last point of a pixel drag (drawing space); nil when not dragging pixels
    private var pixelLast: CGPoint?

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard event?.allTouches?.count == 1, let t = touches.first, let doc else {
            current = []
            if draggedStamp != nil { doc?.endStampEdit(); draggedStamp = nil }
            tapStart = nil
            textTouchCancelled()
            return
        }
        if closesKeyboard?() == true { return }
        let p = toDrawing(t.location(in: self))
        switch doc.tool {
        case .text: textTouchBegan(p); return
        case .stamp:
            if let id = doc.stamp(at: p, slop: 22 / unit) {
                doc.selectedStamp = id
                doc.beginStampEdit()
                draggedStamp = id
                dragLast = p
            } else {
                tapStart = t.location(in: self)
            }
            invalidate()
            return
        case .picker: doc.pick(at: p); return
        case .fill:
            if doc.activeIsPixel { doc.fill(at: p) } else { doc.bucket(at: p) }
            invalidate()
            return
        default: break
        }
        if doc.activeIsPixel {
            doc.beginEdit()
            doc.paint(from: nil, to: p, erase: doc.tool == .eraser)
            pixelLast = p
            invalidate()
            return
        }
        if doc.tool == .eraser { doc.erase(at: p, radius: 10 / zoom); invalidate(); return }
        times = [t.timestamp]
        current = [Point(x: Float(p.x), y: Float(p.y))]
        setNeedsDisplay()
    }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard event?.allTouches?.count == 1, let t = touches.first else { current = []; pixelLast = nil; tapStart = nil; setNeedsDisplay(); return }
        if textDrag != nil { textTouchMoved(toDrawing(t.location(in: self))); return }
        if let id = draggedStamp, let last = dragLast, let doc {
            let p = toDrawing(t.location(in: self))
            doc.changeStamp(id) { $0.center.x += p.x - last.x; $0.center.y += p.y - last.y }
            dragLast = p
            invalidate()
            return
        }
        if let s = tapStart, hypot(t.location(in: self).x - s.x, t.location(in: self).y - s.y) > 10 { tapStart = nil }
        if let last = pixelLast, let doc {
            let p = toDrawing(t.location(in: self))
            doc.paint(from: last, to: p, erase: doc.tool == .eraser)
            pixelLast = p
            invalidate()
            return
        }
        if doc?.tool == .eraser {
            let p = toDrawing(t.location(in: self))
            Task { @MainActor in doc?.erase(at: p, radius: 10 / zoom); invalidate() }
            return
        }
        guard !current.isEmpty else { return }
        for ct in event?.coalescedTouches(for: t) ?? [t] {
            let p = toDrawing(ct.location(in: self))
            if let l = current.last, hypot(CGFloat(l.x) - p.x, CGFloat(l.y) - p.y) < 0.6 / zoom { continue }
            times.append(ct.timestamp)
            current.append(Point(x: Float(p.x), y: Float(p.y)))
        }
        setNeedsDisplay()
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        if textDrag != nil { textTouchEnded(); return }
        if pixelLast != nil { pixelLast = nil; doc?.endEdit(); return }
        if draggedStamp != nil { draggedStamp = nil; doc?.endStampEdit(); invalidate(); return }
        if tapStart != nil, let doc, doc.tool == .stamp, let t = touches.first {
            tapStart = nil
            if doc.selectedStamp != nil { doc.selectedStamp = nil } else { doc.placeStamp(at: toDrawing(t.location(in: self))) }
            invalidate()
            return
        }
        if let doc, doc.tool == .mosaic {
            doc.addMask(current)
            current = []
            invalidate()
            return
        }
        guard !current.isEmpty, let doc, doc.tool == .pen else { current = []; return }
        let strokes = doc.ink.strokes(current, times: times, color: doc.color, width: doc.width)
        current = []
        doc.add(strokes: strokes)
        invalidate()
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        textTouchCancelled()
        if pixelLast != nil { pixelLast = nil; doc?.endEdit() }
        if draggedStamp != nil { draggedStamp = nil; doc?.endStampEdit() }
        tapStart = nil
        current = []; setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), let doc else { return }
        let d = doc.drawing
        ctx.saveGState()
        ctx.translateBy(x: pan.x, y: pan.y)
        ctx.scaleBy(x: zoom, y: zoom)
        ctx.concatenate(shown)
        let area = doc.photo == nil ? CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)) : doc.cropOrFull.rect
        ctx.setShadow(offset: CGSize(width: 0, height: 1 / zoom), blur: 6 / zoom, color: UIColor.black.withAlphaComponent(0.25).cgColor)
        ctx.setFillColor(UIColor.white.cgColor)
        ctx.fill(area)
        ctx.setShadow(offset: .zero, blur: 0)
        ctx.clip(to: area)
        if let photo = doc.photo {
            var masks = doc.masks
            if doc.tool == .mosaic && !current.isEmpty {
                masks.append(MosaicMask(points: current, width: doc.mosaicWidth, block: doc.blockSize))
            }
            PhotoMarkup(drawing: d, masks: masks, stamps: doc.stamps).paint(photo, in: ctx)
            if doc.tool == .stamp, let id = doc.selectedStamp, let s = doc.stamps.first(where: { $0.id == id }) { drawSelection(s, ctx) }
        } else {
            paintDrawing(ctx)
        }
        if let g = doc.activeLayer?.pixels, doc.activeLayer?.visible == true { drawGrid(g, d, ctx) }
        if !current.isEmpty && doc.tool == .pen {
            let strokes = doc.ink.strokes(current, times: times, color: doc.color, width: doc.width)
            DrawRender.paint(strokes[...], in: ctx)
        }
        if doc.text != nil { ctx.resetClip(); drawTextFrame(ctx) }
        ctx.restoreGState()
    }

    /// The drawing with the text being placed. While the text moves over a drawing of lines,
    /// only its outlines are painted each time.
    private func paintDrawing(_ ctx: CGContext) {
        guard let doc else { return }
        let outlines = textMoving && !doc.activeIsPixel && doc.activeLayer?.visible == true && !doc.isBase(doc.active)
        if outlines, doc.activeLayer?.opacity != 1 || doc.drawing.layers.lastIndex(where: \.visible) != doc.active {
            DrawRender.draw(doc.drawing, in: ctx, over: doc.active) { self.paintMovingText($0) }
            return
        }
        let d = outlines ? doc.drawing : doc.drawingWithText
        if cache == nil || cacheKey?.drawing != d || cacheKey?.zoom != zoom || cacheKey?.pan != pan || cacheKey?.size != bounds.size {
            let format = UIGraphicsImageRendererFormat()
            format.scale = contentScaleFactor
            format.preferredRange = .standard
            cache = UIGraphicsImageRenderer(size: bounds.size, format: format).image { c in
                c.cgContext.translateBy(x: pan.x, y: pan.y)
                c.cgContext.scaleBy(x: zoom, y: zoom)
                c.cgContext.clip(to: CGRect(x: 0, y: 0, width: CGFloat(d.width), height: CGFloat(d.height)))
                DrawRender.draw(d, in: c.cgContext)
            }
            cacheKey = (d, zoom, pan, bounds.size)
        }
        cache?.draw(in: CGRect(x: -pan.x / zoom, y: -pan.y / zoom, width: bounds.width / zoom, height: bounds.height / zoom))
        if outlines { paintMovingText(ctx) }
    }
}

extension CanvasView: UIGestureRecognizerDelegate {
    /// a stamp can be scaled and turned at once; the long press waits for nothing
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        (g is UIPinchGestureRecognizer && other is UIRotationGestureRecognizer) || (g is UIRotationGestureRecognizer && other is UIPinchGestureRecognizer)
    }
    override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
        if g is UIRotationGestureRecognizer, doc?.tool == .text { return true }
        if g is UIRotationGestureRecognizer || g is UILongPressGestureRecognizer { return doc?.tool == .stamp }
        return true
    }

    /// dashed box around the selected stamp
    fileprivate func drawSelection(_ s: PhotoStamp, _ ctx: CGContext) {
        ctx.saveGState()
        ctx.translateBy(x: s.center.x, y: s.center.y)
        ctx.rotate(by: s.angle)
        let r = s.reach
        ctx.setLineWidth(1.5 / zoom)
        ctx.setStrokeColor(UIColor.white.cgColor)
        ctx.setShadow(offset: .zero, blur: 2 / zoom, color: UIColor.black.withAlphaComponent(0.6).cgColor)
        ctx.setLineDash(phase: 0, lengths: [6 / zoom, 4 / zoom])
        ctx.stroke(CGRect(x: -r.width, y: -r.height, width: 2 * r.width, height: 2 * r.height))
        ctx.restoreGState()
    }
}

extension CanvasView {
    /// grid lines and the mirror axis for the active pixel layer
    fileprivate func drawGrid(_ g: PixelGrid, _ d: Drawing, _ ctx: CGContext) {
        guard let doc else { return }
        let n = Int(g.size)
        let side = CGFloat(min(d.width, d.height))
        let cell = side / CGFloat(n)
        let ox = (CGFloat(d.width) - side) / 2, oy = (CGFloat(d.height) - side) / 2
        if doc.showGrid && cell * zoom >= 5 {
            ctx.setStrokeColor(UIColor.gray.withAlphaComponent(0.28).cgColor)
            ctx.setLineWidth(0.5 / zoom)
            for i in 0...n {
                let v = CGFloat(i) * cell
                ctx.move(to: CGPoint(x: ox + v, y: oy)); ctx.addLine(to: CGPoint(x: ox + v, y: oy + side))
                ctx.move(to: CGPoint(x: ox, y: oy + v)); ctx.addLine(to: CGPoint(x: ox + side, y: oy + v))
            }
            ctx.strokePath()
        }
        if doc.mirror {
            ctx.setStrokeColor(UIColor(Theme.accent).withAlphaComponent(0.7).cgColor)
            ctx.setLineWidth(1.5 / zoom)
            ctx.setLineDash(phase: 0, lengths: [6 / zoom, 4 / zoom])
            ctx.move(to: CGPoint(x: ox + side / 2, y: oy)); ctx.addLine(to: CGPoint(x: ox + side / 2, y: oy + side))
            ctx.strokePath()
            ctx.setLineDash(phase: 0, lengths: [])
        }
    }
}

struct CanvasRepresentable: UIViewRepresentable {
    @ObservedObject var doc: DrawDocument
    var closesKeyboard: (() -> Bool)?
    func makeUIView(context: Context) -> CanvasView {
        let v = CanvasView()
        v.doc = doc
        // drawn again at each size: a stretched old picture would change the photo's shape
        if doc.photo != nil { v.contentMode = .redraw }
        return v
    }
    func updateUIView(_ v: CanvasView, context: Context) { v.doc = doc; v.closesKeyboard = closesKeyboard; v.refitIfCropChanged(); v.updateAccessibility(); v.liftText() }
}

// MARK: - Editor screen

struct DrawEditor: View {
    @StateObject var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @EnvironmentObject var model: AppModel
    @State private var showLayers = true
    @State private var showColors = false
    @State private var showBrushes = false
    @State private var showPost = false
    @State private var showPlayer = false
    @State private var makingEmoji = false

    var body: some View {
        VStack(spacing: 0) {
            if let song = doc.song { MixPlayback(art: nil, song: song) }
            CanvasRepresentable(doc: doc)
            if doc.typingText { DrawTextInputBar(doc: doc) } else {
                toolbar
                if showLayers { layerList }
            }
        }
        .overlay(alignment: .top) {
            if let m = doc.notice {
                Text(m).font(.footnote).padding(.horizontal, 12).padding(.vertical, 8)
                    .background(Capsule().fill(Color(.secondarySystemBackground)))
                    .padding(.top, 8)
                    .task { try? await Task.sleep(for: .seconds(2.5)); doc.notice = nil }
            }
        }
        .navigationTitle(doc.parent.isEmpty ? (doc.pixelArt ? L("ドット絵") : L("ベクター")) : L("描き足し"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationBarBackButtonHidden(doc.text != nil)
        .toolbar {
            if doc.text != nil {
                ToolbarItem(placement: .topBarLeading) {
                    Button { if doc.finishText() { dismiss() } } label: { Image(systemName: "chevron.backward") }
                        .accessibilityLabel("戻る")
                }
            }
            if let me = model.engine.myPubkey(), model.engine.signerKind() != "readonly", doc.isOnly(by: me) {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button { if doc.finishText() { makingEmoji = true } } label: { Label(L("カスタム絵文字にする"), systemImage: "face.smiling") }
                            .disabled(DrawRender.steps(doc.drawing) == 0 && doc.text == nil)
                    } label: { Image(systemName: "ellipsis.circle") }
                        .accessibilityLabel("その他")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button("投稿") { if doc.finishText() { showPost = true } }
                    .disabled(model.engine.signerKind() == "readonly" || model.npub == nil || (DrawRender.steps(doc.ownDrawing) == 0 && doc.text == nil) || doc.budget > 1)
            }
        }
        .sheet(isPresented: $showBrushes) { BrushSheet(doc: doc) }
        .sheet(isPresented: $showColors) { ColorSheet(doc: doc, owner: model.engine.myPubkey() ?? "").presentationDetents([.medium, .large]) }
        .sheet(isPresented: $showPlayer) { StrokePlayer(drawing: doc.drawing).presentationDetents([.large]) }
        .sheet(isPresented: $makingEmoji) {
            EmojiMaker(pubkey: model.engine.myPubkey() ?? "", set: nil, drawing: doc.drawing).environmentObject(model).environmentObject(Settings.shared)
        }
        .sheet(isPresented: $showPost) { DrawPostSheet(doc: doc) { dismiss() }.environmentObject(model) }
        .onAppear { MemLog.shared.mark("draw-editor"); doc.refresh()
        }
        // the draft has the text too, should the app not come back
        .onChange(of: phase) { _, now in if now != .active, doc.text != nil { DrawDrafts.save(doc) } }
    }

    private var toolbar: some View {
        VStack(spacing: 6) {
            HStack(spacing: 1) {
                toolButton(doc.activeIsPixel ? "square.fill" : "pencil.tip", on: doc.tool == .pen) { doc.tool = .pen }
                    .accessibilityLabel("ペン")
                toolButton("eraser", on: doc.tool == .eraser) { doc.tool = .eraser }
                    .accessibilityLabel("消しゴム")
                toolButton("drop.fill", on: doc.tool == .fill) { doc.tool = .fill }
                    .accessibilityLabel("塗りつぶし")
                toolButton("eyedropper", on: doc.tool == .picker) { doc.tool = .picker }
                    .accessibilityLabel("スポイト")
                toolButton("textformat", on: doc.tool == .text) { doc.tool = .text }
                    .accessibilityLabel("文字ツール")
                Button { showColors = true } label: {
                    Circle().fill(Color(DrawRender.color(doc.color))).frame(width: 26, height: 26)
                        .overlay(Circle().stroke(Color(.separator), lineWidth: 1))
                        .frame(minWidth: 28, maxWidth: 38).frame(height: 38)
                }
                .layoutPriority(1)
                .accessibilityLabel("色")
                Spacer(minLength: 0)
                toolButton("arrow.uturn.backward", on: false) { doc.undo() }.disabled(!doc.canUndo)
                    .accessibilityLabel("取り消す")
                toolButton("arrow.uturn.forward", on: false) { doc.redo() }.disabled(!doc.canRedo)
                    .accessibilityLabel("やり直す")
                toolButton("play.fill", on: false) { if doc.finishText() { showPlayer = true } }.disabled(DrawRender.steps(doc.drawing) == 0 && doc.text == nil)
                    .accessibilityLabel("描いた順に見る")
                toolButton("square.3.layers.3d", on: showLayers) { withAnimation { showLayers.toggle() } }
                    .accessibilityLabel("レイヤー")
            }
            if doc.tool == .text { DrawTextControls(doc: doc, owner: model.engine.myPubkey() ?? "") } else { HStack(spacing: 10) {
                if doc.activeIsPixel {
                    Picker("ペンの大きさ", selection: $doc.brush) {
                        ForEach(1...4, id: \.self) { Text("\($0)").tag($0) }
                    }
                    .pickerStyle(.segmented).frame(maxWidth: 150)
                    toolButton("grid", on: doc.showGrid) { doc.showGrid.toggle() }
                        .accessibilityLabel("マスの線")
                    toolButton("arrow.left.and.right.righttriangle.left.righttriangle.right", on: doc.mirror) { doc.mirror.toggle() }
                        .accessibilityLabel("左右対称")
                    Spacer(minLength: 0)
                    if let g = doc.activeLayer?.pixels {
                        Text(L("%@/%@ 色", g.palette.count, DrawDocument.maxPalette)).font(.caption2.monospacedDigit()).foregroundStyle(.secondary)
                    }
                } else {
                    Button { showBrushes = true } label: {
                        Label(L(doc.ink.rawValue), systemImage: "paintbrush")
                            .font(.subheadline).lineLimit(1).minimumScaleFactor(0.8)
                    }
                    .buttonStyle(.bordered)
                    Slider(value: Binding(get: { Double(doc.width) }, set: { doc.width = Float($0) }), in: 1...40)
                        .frame(maxWidth: 160)
                    Text("\(Int(doc.width))").font(.caption.monospacedDigit()).frame(width: 22)
                    Spacer(minLength: 0)
                }
            } }
            // size budget (100 KB)
            HStack(spacing: 6) {
                ProgressView(value: min(1, Double(doc.budget)))
                    .tint(doc.budget > 0.85 ? .orange : Theme.accent)
                Text(doc.budget > 1 ? L("上限を超えています") : L("あと %@%%", max(0, Int((1 - doc.budget) * 100))))
                    .font(.caption2.monospacedDigit()).foregroundStyle(doc.budget > 1 ? .red : .secondary)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 8)
        .background(.bar)
    }

    private func toolButton(_ sym: String, on: Bool, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Image(systemName: sym).font(.system(size: 17, weight: .semibold))
                .frame(minWidth: 28, maxWidth: 38).frame(height: 38)
                .background(RoundedRectangle(cornerRadius: 10).fill(on ? Theme.accent : Color(.tertiarySystemFill)))
                .foregroundStyle(on ? .white : .primary)
        }
        .buttonStyle(.plain)
        .layoutPriority(1)
    }

    private var layerList: some View {
        VStack(spacing: 4) {
            ForEach(Array(doc.drawing.layers.enumerated()).reversed(), id: \.offset) { i, l in
                HStack(spacing: 8) {
                    if doc.isBase(i) {
                        Image(systemName: "lock.fill").font(.caption).foregroundStyle(.secondary)
                    } else {
                        Button { doc.toggleVisible(i) } label: { Image(systemName: l.visible ? "eye" : "eye.slash") }.buttonStyle(.plain)
                    }
                    Image(systemName: l.pixels == nil ? "scribble" : "square.grid.3x3").font(.caption).foregroundStyle(.secondary)
                    Text(doc.isBase(i) ? "\(l.name)（\(LayerAuthor.name(l.author, model: model))）" : l.name).font(.footnote).lineLimit(1)
                    Text("\(l.pixels.map { $0.cells.filter { $0 > 0 }.count } ?? l.strokes.lazy.filter { $0.paint & 1 == 0 }.count)").font(.caption2.monospacedDigit()).foregroundStyle(.secondary)
                    Spacer()
                    if !doc.isBase(i) {
                    Slider(value: Binding(get: { Double(l.opacity) }, set: { doc.setOpacity(i, Float($0)) }), in: 0...1).frame(width: 80)
                    Button { doc.moveLayer(i, by: 1) } label: { Image(systemName: "chevron.up") }.buttonStyle(.plain).disabled(i == doc.drawing.layers.count - 1)
                    Button { doc.moveLayer(i, by: -1) } label: { Image(systemName: "chevron.down") }.buttonStyle(.plain).disabled(i == 0)
                    Button(role: .destructive) { doc.deleteLayer(i) } label: { Image(systemName: "trash") }.buttonStyle(.plain).disabled(doc.drawing.layers.count <= doc.baseLayers + 1)
                    }
                }
                .padding(.horizontal, 10).padding(.vertical, 6)
                .background(RoundedRectangle(cornerRadius: 10).fill(i == doc.active ? Theme.accent.opacity(0.18) : Color(.secondarySystemBackground)))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(i == doc.active ? Theme.accent : .clear))
                .contentShape(Rectangle())
                .onTapGesture {
                    guard !doc.isBase(i) else { return }
                    doc.active = i
                }
            }
            if doc.drawing.layers.count - doc.baseLayers < 8 {
                Menu {
                    Button { doc.addLayer() } label: { Label("線のレイヤー", systemImage: "scribble") }
                    Button { doc.addLayer(pixelGrid: doc.drawing.layers.compactMap(\.pixels).first.map { Int($0.size) } ?? 32) } label: {
                        Label("ドットのレイヤー", systemImage: "square.grid.3x3")
                    }
                } label: { Label("レイヤーを足す", systemImage: "plus").font(.footnote) }
                    .padding(.top, 2)
            }
        }
        .padding(.horizontal, 10).padding(.bottom, 8)
        .background(.bar)
    }
}

struct ColorSheet: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss
    @StateObject private var book: PaletteBook

    /// which colour of the document is chosen
    private let color: ReferenceWritableKeyPath<DrawDocument, String>

    init(doc: DrawDocument, owner: String, color: ReferenceWritableKeyPath<DrawDocument, String>? = nil) {
        self.doc = doc
        self.color = color ?? \.color
        _book = StateObject(wrappedValue: PaletteBook(owner: owner))
    }

    static let palette = ["#000000", "#222222", "#666666", "#aaaaaa", "#ffffff", "#e94560", "#ff6b6b", "#ff9f43", "#ffb648", "#ffe066",
                          "#3dd6a3", "#2ecc71", "#4d96ff", "#0abde3", "#8b7cff", "#a55eea", "#f78fb3", "#c8a27c", "#8d5524", "#3c2a21"]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("最近使った色").font(.caption.bold()).foregroundStyle(.secondary)
                    swatches(doc.recentColors)
                    NavigationLink {
                        PaletteLibrary(book: book, currentColor: doc[keyPath: color])
                            .navigationTitle("パレット").navigationBarTitleDisplayMode(.inline)
                    } label: {
                        HStack {
                            Label("パレット", systemImage: "paintpalette").font(.headline)
                            Spacer()
                            Image(systemName: "chevron.right")
                        }
                    }
                    if let active = book.active, active.visible(to: model.engine) {
                        Text(active.name).font(.caption.bold())
                        swatches(active.colors)
                    }
                    Text("基本色").font(.caption.bold()).foregroundStyle(.secondary)
                    swatches(Self.palette)
                    ColorPicker(L("ほかの色"), selection: Binding(
                        get: { Color(DrawRender.color(doc[keyPath: color])) },
                        set: { doc[keyPath: color] = Self.hex(UIColor($0)) }), supportsOpacity: false)
                }
                .padding()
            }
            .navigationTitle("色").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完了") { dismiss() } } }
        }
    }

    private func swatches(_ cs: [String]) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 36), spacing: 8)], spacing: 8) {
            ForEach(Array(cs.enumerated()), id: \.offset) { _, c in
                Button { doc[keyPath: color] = c; dismiss() } label: {
                    Circle().fill(Color(DrawRender.color(c))).frame(width: 34, height: 34)
                        .overlay(Circle().stroke(c == doc[keyPath: color] ? Theme.accent : Color(.separator), lineWidth: c == doc[keyPath: color] ? 3 : 1))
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
