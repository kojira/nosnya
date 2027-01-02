import CoreText
import SwiftUI
import UIKit

// MARK: - Text that is not in the drawing yet

/// A text being placed on a drawing. Confirming turns it into ordinary strokes, or cells
/// of a pixel layer, in the core (core/src/draw/text.rs); it cannot be typed again then.
struct DrawTextItem: Equatable {
    var text = ""
    /// the middle of the text (drawing units), its font size and its turn
    var center: CGPoint
    var size: CGFloat
    var angle: CGFloat = 0
    var bold = true
    var serif = false
    /// 0 none, 1 thin, 2 medium, 3 thick
    var border: UInt8 = 0
    /// nil: white or black, whichever shows against the letters
    var borderColor: String?

    var isBlank: Bool { text.allSatisfy(\.isWhitespace) }
}

/// The outlines of a text, in units of the font size around its middle.
struct LetterOutlines {
    static let lineHeight = 1.25
    var letters: [LetterShape] = []
    /// for showing it while it is moved
    let path = CGMutablePath()
    var size = CGSize(width: 1, height: lineHeight)

    init(_ item: DrawTextItem) {
        let em: CGFloat = 1000
        let name = (item.serif ? "HiraMinProN-" : "HiraginoSans-") + (item.bold ? "W6" : "W3")
        let font = CTFontCreateWithName(name as CFString, em, nil)
        let middle = (CTFontGetCapHeight(font)) / 2
        let rows = item.text.components(separatedBy: "\n")
        size.height = CGFloat(rows.count) * Self.lineHeight
        for (i, row) in rows.enumerated() {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: row, attributes: [.init(kCTFontAttributeName as String): font]))
            let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
            size.width = max(size.width, width / em)
            let down = (CGFloat(i) - CGFloat(rows.count - 1) / 2) * Self.lineHeight
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                // the font that really has these letters
                guard let used = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName as String] else { continue }
                let runFont = used as! CTFont
                let count = CTRunGetGlyphCount(run)
                var glyphs = [CGGlyph](repeating: 0, count: count), places = [CGPoint](repeating: .zero, count: count)
                CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &glyphs)
                CTRunGetPositions(run, CFRange(location: 0, length: 0), &places)
                for (glyph, place) in zip(glyphs, places) {
                    var t = CGAffineTransform(a: 1 / em, b: 0, c: 0, d: -1 / em, tx: (place.x - width / 2) / em, ty: down + (middle - place.y) / em)
                    guard let outline = CTFontCreatePathForGlyph(runFont, glyph, nil) else { continue }
                    let flat = outline.flattened(threshold: 0.25)
                    guard let placed = flat.copy(using: &t) else { continue }
                    path.addPath(placed)
                    var contours: [[Point]] = []
                    placed.applyWithBlock { e in
                        let type = e.pointee.type
                        guard type == .moveToPoint || type == .addLineToPoint else { return }
                        if type == .moveToPoint || contours.isEmpty { contours.append([]) }
                        let p = e.pointee.points[0]
                        contours[contours.count - 1].append(Point(x: Float(p.x), y: Float(p.y)))
                    }
                    if !contours.isEmpty { letters.append(LetterShape(contours: contours)) }
                }
            }
        }
    }
}

/// What was worked out last for the text on the canvas.
struct DrawTextCache {
    fileprivate var outlined: DrawTextItem?
    fileprivate var outlines: LetterOutlines?
    fileprivate var key: Key?
    fileprivate var drawing: Drawing?
    fileprivate struct Key: Equatable { let item: DrawTextItem, color: String, active: Int, drawing: Drawing }
}

extension DrawDocument {
    /// most lines one gesture may have (as for the bucket)
    private static let maxTextLines = 32768

    var textOutlines: LetterOutlines? {
        guard let text else { return nil }
        if let o = textCache.outlined, o.text == text.text, o.bold == text.bold, o.serif == text.serif { return textCache.outlines }
        textCache.outlined = text
        textCache.outlines = LetterOutlines(text)
        return textCache.outlines
    }

    /// the colour of the border: the chosen one, or what shows against the letters
    var textBorderColor: String {
        get { text?.borderColor ?? drawTextBorderColor(text: color) }
        set { text?.borderColor = newValue }
    }

    private func letterStyle(_ t: DrawTextItem) -> LetterStyle {
        LetterStyle(x: Float(t.center.x), y: Float(t.center.y), size: Float(t.size), angle: Float(t.angle), color: color.lowercased(),
                    border: t.border == 0 ? nil : LetterBorder(color: textBorderColor.lowercased(), level: t.border))
    }

    private func textStrokes() -> [Stroke] {
        guard let text, let letters = textOutlines?.letters else { return [] }
        return drawTextStrokes(letters: letters, style: letterStyle(text), width: drawing.width, height: drawing.height)
    }

    private func textCells(_ grid: UInt32) -> LetterCells {
        guard let text, let letters = textOutlines?.letters else { return LetterCells(border: [], text: []) }
        return drawTextCells(letters: letters, style: letterStyle(text), width: drawing.width, height: drawing.height, grid: grid)
    }

    /// The drawing as it will be once the text is confirmed.
    var drawingWithText: Drawing {
        guard let text, !text.isBlank, let layer = activeLayer, layer.visible, !isBase(active) else { return drawing }
        let key = DrawTextCache.Key(item: text, color: color, active: active, drawing: drawing)
        if let d = textCache.drawing, textCache.key == key { return d }
        var d = drawing
        if let g = layer.pixels {
            d.layers[active].pixels = painted(textCells(g.size), on: g, color: color, border: textBorderColor, colors: 250)
        } else {
            d.layers[active].strokes += textStrokes()
        }
        textCache.key = key
        textCache.drawing = d
        return d
    }

    private var textSizes: ClosedRange<CGFloat> {
        let side = CGFloat(min(drawing.width, drawing.height))
        var least: CGFloat = 16
        if let g = activeLayer?.pixels, let text {
            least = CGFloat(drawTextMinCells(text: text.text, bold: text.bold)) * side / CGFloat(g.size)
        }
        return min(least, side)...side
    }

    /// 0...1 over the sizes a text can have; small sizes take more of the way
    var textSizeShare: Double {
        get {
            guard let text else { return 0 }
            return Double(log(text.size / textSizes.lowerBound) / max(0.001, log(textSizes.upperBound / textSizes.lowerBound)))
        }
        set { changeText { $0.size = textSizes.lowerBound * pow(textSizes.upperBound / textSizes.lowerBound, CGFloat(newValue)) } }
    }

    /// Put a new text at `p` and ask for its letters.
    func startText(at p: CGPoint) {
        guard let layer = activeLayer, !isBase(active) else { return }
        guard layer.visible else { notice = L("表示していないレイヤーには入れられません"); return }
        let side = CGFloat(min(drawing.width, drawing.height))
        var item = lastText ?? DrawTextItem(center: p, size: layer.pixels == nil ? side * 0.08 : 0)
        item.text = ""
        item.angle = 0
        item.center = p
        text = item
        typingText = true
        changeText { _ in }
    }

    func changeText(_ change: (inout DrawTextItem) -> Void) {
        guard var t = text else { return }
        change(&t)
        text = t
        // what can be read depends on the letters too
        t.size = min(max(t.size, textSizes.lowerBound), textSizes.upperBound)
        t.center.x = min(max(t.center.x, 0), CGFloat(drawing.width))
        t.center.y = min(max(t.center.y, 0), CGFloat(drawing.height))
        if t != text { text = t }
    }

    func typeText(_ s: String) {
        let input = drawTextInput(text: s)
        if input.emoji { notice = L("絵文字は入れられません") } else if input.cut { notice = L("文字は %@ 文字までです", 100) }
        changeText { $0.text = input.text }
    }

    func endTyping() {
        typingText = false
        if text?.isBlank == true { text = nil }
    }

    func cancelText() {
        text = nil
        typingText = false
        refresh()
    }

    /// Put the text into the drawing. false: it cannot go in; it stays as it is and a notice says why.
    @discardableResult
    func finishText() -> Bool {
        endTyping()
        guard let item = text else { return true }
        guard let layer = activeLayer, layer.visible, !isBase(active) else { notice = L("表示していないレイヤーには入れられません"); return false }
        let inks = item.border == 0 ? [color] : [textBorderColor, color]
        if let g = layer.pixels {
            let cells = textCells(g.size)
            guard !cells.text.isEmpty else { notice = L("文字が絵の外にあります"); return false }
            guard let painted = painted(cells, on: g, color: color, border: textBorderColor, colors: Self.maxPalette) else {
                notice = L("1 枚の絵で使える色は %@ 色までです", Self.maxPalette)
                return false
            }
            text = nil // before the draft is saved: it would be in it twice
            replacePixels(painted)
        } else {
            let strokes = textStrokes()
            guard !strokes.isEmpty else { notice = L("文字が絵の外にあります"); return false }
            guard strokes.count <= Self.maxTextLines, fits(strokes) else {
                notice = L("文字を入れると上限を超えます。文字を減らすか、絵を減らしてください")
                return false
            }
            text = nil
            add(strokes: strokes)
        }
        noteColors(inks)
        lastText = item
        return true
    }

    private func fits(_ strokes: [Stroke]) -> Bool {
        var d = ownDrawing
        let i = active - baseLayers
        d.layers[i].strokes = strokes
        for k in d.layers.indices where k != i { d.layers[k].strokes = []; d.layers[k].pixels = nil }
        // the whole drawing is only measured when it could matter
        if budget + drawBudget(drawing: d) < 0.9 { return true }
        d = ownDrawing
        d.layers[i].strokes += strokes
        return drawBudget(drawing: d) <= 1
    }
}

// MARK: - On the canvas

extension CanvasView {
    /// Is `p` (drawing units) on the text, or within `slop` of it?
    private func onText(_ p: CGPoint, slop: CGFloat) -> Bool {
        guard let doc, let t = doc.text, let o = doc.textOutlines else { return false }
        let d = CGPoint(x: p.x - t.center.x, y: p.y - t.center.y).applying(CGAffineTransform(rotationAngle: -t.angle))
        return abs(d.x) <= o.size.width * t.size / 2 + slop && abs(d.y) <= o.size.height * t.size / 2 + slop
    }

    func textTouchBegan(_ p: CGPoint) {
        guard let doc else { return }
        if doc.typingText { doc.endTyping(); return }
        textDrag = (p, p)
    }

    func textTouchMoved(_ p: CGPoint) {
        guard let doc, let drag = textDrag else { return }
        if !textMoving, hypot(p.x - drag.start.x, p.y - drag.start.y) < 8 / zoom { return }
        guard doc.text != nil else { return }
        textMoving = true
        doc.changeText { $0.center.x += p.x - drag.last.x; $0.center.y += p.y - drag.last.y }
        textDrag?.last = p
    }

    func textTouchEnded() {
        guard let doc, let drag = textDrag else { return }
        if !textMoving {
            if doc.text == nil { doc.startText(at: drag.start) } else if onText(drag.start, slop: 16 / zoom) { doc.typingText = true }
        }
        textTouchCancelled()
    }

    func textTouchCancelled() {
        textDrag = nil
        textMoving = false
        setNeedsDisplay()
    }

    /// Two fingers on the text change its size and turn it; elsewhere they move the canvas.
    func textGesture(_ g: UIGestureRecognizer, at p: CGPoint, _ change: (inout DrawTextItem) -> Void) -> Bool {
        guard let doc, doc.tool == .text else { return false }
        let key = ObjectIdentifier(g)
        if g.state == .began, doc.text != nil, !doc.typingText, onText(p, slop: 60 / zoom) { textTouches.insert(key) }
        guard textTouches.contains(key) else { return false }
        textMoving = true
        doc.changeText(change)
        if g.state != .began && g.state != .changed {
            textTouches.remove(key)
            if textTouches.isEmpty {
                textMoving = false
                // straight again when it is nearly so
                doc.changeText { let q = ($0.angle / (.pi / 2)).rounded() * .pi / 2; if abs($0.angle - q) < 0.06 { $0.angle = q } }
            }
        }
        setNeedsDisplay()
        return true
    }

    /// The text while fingers move it: its outlines, painted as they are (the strokes look the same).
    func paintMovingText(_ ctx: CGContext) {
        guard let doc, let t = doc.text, let o = doc.textOutlines else { return }
        ctx.saveGState()
        ctx.translateBy(x: t.center.x, y: t.center.y)
        ctx.rotate(by: t.angle)
        ctx.scaleBy(x: t.size, y: t.size)
        if t.border > 0 {
            ctx.setLineJoin(.round)
            ctx.setLineWidth(CGFloat(drawTextBorderShare(level: t.border)) * 2)
            ctx.setStrokeColor(DrawRender.color(doc.textBorderColor).cgColor)
            ctx.addPath(o.path)
            ctx.strokePath()
        }
        ctx.setFillColor(DrawRender.color(doc.color).cgColor)
        ctx.addPath(o.path)
        ctx.fillPath()
        ctx.restoreGState()
    }

    func drawTextFrame(_ ctx: CGContext) {
        guard let doc, let t = doc.text, let o = doc.textOutlines else { return }
        ctx.saveGState()
        ctx.translateBy(x: t.center.x, y: t.center.y)
        ctx.rotate(by: t.angle)
        let w = o.size.width * t.size + 12 / zoom, h = o.size.height * t.size + 4 / zoom
        ctx.setLineWidth(1.5 / zoom)
        ctx.setStrokeColor(UIColor.white.cgColor)
        ctx.setShadow(offset: .zero, blur: 2 / zoom, color: UIColor.black.withAlphaComponent(0.6).cgColor)
        ctx.setLineDash(phase: 0, lengths: [6 / zoom, 4 / zoom])
        ctx.stroke(CGRect(x: -w / 2, y: -h / 2, width: w, height: h))
        ctx.restoreGState()
    }
}

// MARK: - Controls

/// The field for the letters, over the keyboard.
struct DrawTextInputBar: View {
    @ObservedObject var doc: DrawDocument
    @FocusState private var focused: Bool

    var body: some View {
        HStack(alignment: .bottom, spacing: 10) {
            TextField("文字を入力", text: Binding(get: { doc.text?.text ?? "" }, set: { doc.typeText($0) }), axis: .vertical)
                .lineLimit(1...4)
                .focused($focused)
                .padding(.horizontal, 12).padding(.vertical, 9)
                .background(RoundedRectangle(cornerRadius: 12).fill(Color(.tertiarySystemFill)))
                .accessibilityIdentifier("drawTextField")
            Button("完了") { doc.endTyping() }.bold().frame(minHeight: 40)
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.bar)
        .onAppear { focused = true }
        .onChange(of: focused) { old, now in if old && !now { doc.endTyping() } }
    }
}

/// How the text looks, and ✓ / ×.
struct DrawTextControls: View {
    @ObservedObject var doc: DrawDocument
    @State private var borderColors = false
    let owner: String

    var body: some View {
        if let text = doc.text {
            VStack(spacing: 6) {
                HStack(spacing: 12) {
                    round("xmark", "文字をやめる", filled: false) { doc.cancelText() }
                    Image(systemName: "textformat.size").foregroundStyle(.secondary).accessibilityHidden(true)
                    Slider(value: $doc.textSizeShare, in: 0...1).accessibilityLabel("文字の大きさ")
                    round("checkmark", "文字を入れる", filled: true) { doc.finishText() }
                }
                HStack(spacing: 10) {
                    Toggle(isOn: binding(\.bold, text)) { Image(systemName: "bold") }
                        .toggleStyle(.button).accessibilityLabel("太字")
                    Picker("書体", selection: binding(\.serif, text)) {
                        Text("ゴシック").tag(false)
                        Text("明朝").tag(true)
                    }
                    .pickerStyle(.segmented).frame(maxWidth: 150)
                    Spacer(minLength: 0)
                    Menu {
                        Picker("縁どり", selection: binding(\.border, text)) {
                            Text("縁なし").tag(UInt8(0))
                            Text("細い縁").tag(UInt8(1))
                            Text("中くらいの縁").tag(UInt8(2))
                            Text("太い縁").tag(UInt8(3))
                        }
                    } label: {
                        Text([L("縁なし"), L("細い縁"), L("中くらいの縁"), L("太い縁")][Int(text.border)])
                            .font(.subheadline).lineLimit(1).minimumScaleFactor(0.7)
                    }
                    .buttonStyle(.bordered).accessibilityLabel("縁どり")
                    .accessibilityValue([L("縁なし"), L("細い縁"), L("中くらいの縁"), L("太い縁")][Int(text.border)])
                    if text.border > 0 {
                        Button { borderColors = true } label: {
                            Circle().fill(Color(DrawRender.color(doc.textBorderColor))).frame(width: 26, height: 26)
                                .overlay(Circle().stroke(Color(.separator), lineWidth: 1))
                                .frame(width: 34, height: 38)
                        }
                        .accessibilityLabel("縁の色")
                    }
                }
            }
            .sheet(isPresented: $borderColors) { ColorSheet(doc: doc, owner: owner, color: \.textBorderColor).presentationDetents([.medium, .large]) }
        } else {
            HStack {
                Text("絵を押すと、その場所に文字を入れます").font(.footnote).foregroundStyle(.secondary)
                Spacer(minLength: 0)
                // also for VoiceOver, which cannot point at a place
                Button("真ん中に入れる") { doc.startText(at: CGPoint(x: CGFloat(doc.drawing.width) / 2, y: CGFloat(doc.drawing.height) / 2)) }
                    .buttonStyle(.bordered).font(.footnote)
            }
            .frame(minHeight: 38)
        }
    }

    private func binding<T>(_ path: WritableKeyPath<DrawTextItem, T>, _ text: DrawTextItem) -> Binding<T> {
        Binding(get: { (doc.text ?? text)[keyPath: path] }, set: { v in doc.changeText { $0[keyPath: path] = v } })
    }

    private func round(_ symbol: String, _ label: LocalizedStringKey, filled: Bool, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Image(systemName: symbol).font(.system(size: 17, weight: .bold)).frame(width: 44, height: 38)
                .background(Capsule().fill(filled ? Theme.accent : Color(.tertiarySystemFill)))
                .foregroundStyle(filled ? .white : .primary)
        }
        .buttonStyle(.plain).accessibilityLabel(label)
    }
}
