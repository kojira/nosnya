import SwiftUI

struct MosaicMask {
    let points: [Point]
    let width: Float
    let block: Float
}

/// Local only. Both the editor and the encoder render in upright drawing coordinates.
struct PhotoMarkup {
    let drawing: Drawing
    let masks: [MosaicMask]
    var stamps: [PhotoStamp] = []
    /// nil: the whole photo, unturned
    var crop: PhotoCrop?

    var size: CGSize { CGSize(width: CGFloat(drawing.width), height: CGFloat(drawing.height)) }

    /// exported pixel size when the photo is drawn at `scale` pixels per drawing unit
    func outputPixels(scale: CGFloat) -> (width: Int, height: Int) {
        (crop ?? .full(size)).pixelSize(scale: scale)
    }

    /// Paint the cropped, turned result into a y-down context of `outputPixels(scale:)`.
    @discardableResult
    func export(_ photo: CGImage, in ctx: CGContext, scale: CGFloat) -> Bool {
        ctx.saveGState()
        defer { ctx.restoreGState() }
        (crop ?? .full(size)).apply(to: ctx, scale: scale)
        return paint(photo, in: ctx)
    }

    @discardableResult
    func paint(_ photo: CGImage, in ctx: CGContext) -> Bool {
        let rect = CGRect(x: 0, y: 0, width: CGFloat(drawing.width), height: CGFloat(drawing.height))
        func draw(_ image: CGImage) {
            ctx.saveGState()
            ctx.translateBy(x: 0, y: rect.height)
            ctx.scaleBy(x: 1, y: -1)
            ctx.draw(image, in: rect)
            ctx.restoreGState()
        }
        draw(photo)
        var tiles = [Float: CGImage]()
        for mask in masks {
            if tiles[mask.block] == nil {
                let w = max(1, Int(rect.width / CGFloat(mask.block)))
                let h = max(1, Int(rect.height / CGFloat(mask.block)))
                guard let small = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
                small.interpolationQuality = .high
                small.draw(photo, in: CGRect(x: 0, y: 0, width: w, height: h))
                tiles[mask.block] = small.makeImage()
            }
            guard let tile = tiles[mask.block] else { return false }
            let stroke = Stroke(paint: 0, color: "", width: mask.width, opacity: 1, points: mask.points)
            ctx.saveGState()
            ctx.addPath(DrawRender.path(stroke).copy(strokingWithWidth: CGFloat(mask.width), lineCap: .round, lineJoin: .round, miterLimit: 1))
            ctx.clip()
            ctx.setBlendMode(.copy)
            ctx.interpolationQuality = .none
            draw(tile)
            ctx.restoreGState()
        }
        DrawRender.draw(drawing, in: ctx)
        for stamp in stamps { stamp.draw(in: ctx) }
        return true
    }
}

extension PhotoMarkup {
    /// the finished picture at the size of `photo`'s drawing units
    func image(of photo: CGImage) -> UIImage? {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let px = outputPixels(scale: 1)
        var ok = false
        let image = UIGraphicsImageRenderer(size: CGSize(width: px.width, height: px.height), format: format).image {
            ok = export(photo, in: $0.cgContext, scale: 1)
        }
        return ok ? image : nil
    }
}

/// The photo editor's three modes.
enum PhotoEditMode: String, CaseIterable, Identifiable {
    case draw, crop, stamp
    var id: String { rawValue }
    var label: String { [L("描く"), L("切り抜き"), L("スタンプ")][Self.allCases.firstIndex(of: self)!] }
    var symbol: String { ["pencil.tip", "crop", "face.smiling"][Self.allCases.firstIndex(of: self)!] }
}

struct PhotoEditor: View {
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var settings: Settings
    @StateObject private var doc: DrawDocument
    @State private var mode: PhotoEditMode = .draw
    /// the drawing tool to go back to after stamping
    @State private var drawTool: DrawTool = .pen
    @State private var colors = false
    @State private var brushes = false
    @State private var emoji = false
    /// the emoji keyboard is open
    @State private var typing = false
    @State private var stampBarHeight: CGFloat = 86
    @State private var failed = false
    /// 完了 was accepted: another tap while the screen closes does nothing
    @State private var finished = false
    /// photo with markup (no crop) under the crop frame
    @State private var cropImage: UIImage?
    let save: (DrawDocument, UIImage) -> Void

    init(photo: CGImage, previous: DrawDocument?, save: @escaping (DrawDocument, UIImage) -> Void) {
        _doc = StateObject(wrappedValue: DrawDocument(photo: photo, previous: previous))
        self.save = save
    }

    var body: some View {
        NavigationStack {
            // the photo stays where it is; the stamp bar alone moves up with the keyboard
            ZStack(alignment: .bottom) {
                VStack(spacing: 8) {
                    Picker("モード", selection: $mode) {
                        ForEach(PhotoEditMode.allCases) { m in Label(m.label, systemImage: m.symbol).tag(m) }
                    }
                    .pickerStyle(.segmented)
                    switch mode {
                    case .crop:
                        if let cropImage { PhotoCropRepresentable(doc: doc, image: cropImage) } else { Color.black }
                        cropBar
                    case .draw, .stamp:
                        CanvasRepresentable(doc: doc, closesKeyboard: closeKeyboard)
                        if let notice = doc.notice { Text(notice).font(.caption) }
                        if mode == .draw { drawBar } else { Color.clear.frame(height: stampBarHeight) }
                    }
                }
                .ignoresSafeArea(.keyboard)
                if mode == .stamp {
                    stampBar
                        .background(Color(.systemBackground))
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { stampBarHeight = $0 }
                }
            }
            .padding(.horizontal, 8)
            .navigationTitle("編集").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("キャンセル") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("完了") { finish() } }
            }
            .sheet(isPresented: $colors) { ColorSheet(doc: doc, owner: model.engine.myPubkey() ?? "") }
            .sheet(isPresented: $brushes) { BrushSheet(doc: doc) }
            .sheet(isPresented: $emoji) {
                NavigationStack {
                    EmojiPicker(onPick: pickEmoji, title: L("スタンプ"))
                }
                .environmentObject(model)
                .environmentObject(settings)
                .presentationDetents([.medium, .large])
            }
            .confirmationDialog("スタンプ", isPresented: Binding(get: { doc.stampMenu != nil }, set: { if !$0 { doc.stampMenu = nil } }), titleVisibility: .hidden) {
                if let id = doc.stampMenu {
                    Button("複製") { doc.duplicateStamp(id) }
                    Button("削除", role: .destructive) { doc.deleteStamp(id) }
                }
            }
            .alert("画像を変換できませんでした", isPresented: $failed) { Button("OK") {} }
            .onChange(of: mode) { old, new in
                closeKeyboard()
                if old == .stamp { doc.selectedStamp = nil }
                if old == .draw { drawTool = doc.tool }
                switch new {
                case .draw: doc.tool = drawTool
                case .stamp: doc.tool = .stamp
                case .crop: cropImage = uncroppedImage()
                }
            }
            .onAppear(perform: applyTestEdit)
        }
    }

    /// UI test hooks for a first edit: -testPhotoCrop "x,y,w,h,turns",
    /// -testPhotoStamp "emoji,x,y,size,degrees", -testPhotoEditMode draw|crop|stamp
    private func applyTestEdit() {
        let d = UserDefaults.standard
        if doc.crop == nil, doc.stamps.isEmpty {
            if let v = d.string(forKey: "testPhotoCrop")?.split(separator: ",").compactMap({ Double($0) }), v.count == 5 {
                doc.setCrop(PhotoCrop(rect: CGRect(x: v[0], y: v[1], width: v[2], height: v[3]), turns: Int(v[4])))
            }
            if let p = d.string(forKey: "testPhotoStamp")?.split(separator: ","), p.count == 5, let v = Optional(p.dropFirst().compactMap { Double($0) }), v.count == 4 {
                doc.chooseStamp(ReactionChoice(content: String(p[0])))
                doc.placeStamp(at: CGPoint(x: v[0], y: v[1]))
                if let id = doc.selectedStamp { doc.changeStamp(id) { $0.size = v[2]; $0.angle = v[3] * .pi / 180 } }
                doc.selectedStamp = nil
            }
        }
        if let m = d.string(forKey: "testPhotoEditMode").flatMap(PhotoEditMode.init(rawValue:)) { mode = m }
    }

    private var drawBar: some View {
        VStack(spacing: 8) {
            HStack {
                tool(.pen, "pencil.tip", "ペン")
                tool(.eraser, "eraser", "消しゴム")
                tool(.fill, "drop.fill", "塗りつぶし")
                tool(.mosaic, "square.grid.3x3.fill", "モザイク")
                Button { colors = true } label: {
                    Circle().fill(Color(DrawRender.color(doc.color))).frame(width: 26, height: 26).overlay(Circle().stroke(.secondary))
                }.accessibilityLabel("色").frame(maxWidth: .infinity)
                undoButtons
            }
            if doc.tool == .mosaic {
                HStack { Text("太さ"); Slider(value: $doc.mosaicWidth, in: 8...300) }
                HStack { Text("粗さ"); Slider(value: $doc.blockSize, in: 6...90, step: 3) }
            } else {
                HStack {
                    Button(L(doc.ink.rawValue)) { brushes = true }.buttonStyle(.bordered)
                    Slider(value: $doc.width, in: 1...100).accessibilityLabel("太さ")
                }
            }
        }
    }

    /// recent emoji first, then everyday ones; the chosen one is always there
    private var stampChoices: [ReactionChoice] {
        let recent = settings.recentReactions.map { $0.isCustom ? $0 : ReactionChoice(content: $0.label) }
        var seen = Set<ReactionChoice>()
        let all = (recent + EmojiPicker.frequent.map { ReactionChoice(content: $0) }).filter { seen.insert($0).inserted }.prefix(24)
        return all.contains(doc.stampChoice) ? Array(all) : [doc.stampChoice] + all
    }

    private func stampButton(_ c: ReactionChoice) -> some View {
        let chosen = doc.stampChoice == c
        let load = chosen ? doc.stampLoad : .ready
        return Button { doc.chooseStamp(c) } label: {
            ReactionGlyph(choice: c, size: 29, whole: true).lineLimit(1)
                .opacity(load == .ready ? 1 : 0.35)
                .frame(width: 40, height: 40)
                .overlay {
                    if load == .loading { ProgressView().controlSize(.small) }
                    if load == .failed { Image(systemName: "arrow.clockwise").font(.system(size: 17, weight: .bold)).foregroundStyle(.red) }
                }
                .background(RoundedRectangle(cornerRadius: 8).fill(chosen ? Color.accentColor.opacity(0.22) : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(c.isCustom ? c.content.trimmingCharacters(in: CharacterSet(charactersIn: ":")) : c.label)
        .accessibilityValue(load == .loading ? L("読み込み中") : load == .failed ? L("読み込めませんでした") : "")
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    private var stampHint: LocalizedStringKey {
        switch doc.stampLoad {
        case .loading: return "読み込み中"
        case .failed: return "読み込めませんでした"
        case .ready: return doc.selectedStamp == nil ? "タップで置く・長押しで複製と削除" : "ドラッグで移動・2 本指で大きさと向き"
        }
    }

    private var stampBar: some View {
        VStack(spacing: 6) {
            HStack(spacing: 4) {
                ScrollViewReader { strip in
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 2) { ForEach(stampChoices, id: \.self) { stampButton($0).id($0) } }
                    }
                    .onChange(of: doc.stampChoice) { _, c in withAnimation { strip.scrollTo(c) } }
                }
                Button { if !closeKeyboard() { typing = true } } label: {
                    Image(systemName: typing ? "keyboard.chevron.compact.down" : "keyboard").font(.system(size: 20)).frame(width: 40, height: 40)
                }
                .accessibilityLabel(typing ? "キーボードを閉じる" : "絵文字キーボード")
                .background(EmojiKeyField(typing: $typing) { pickEmoji(ReactionChoice(content: $0)) }.accessibilityHidden(true))
                Button { closeKeyboard(); emoji = true } label: { Image(systemName: "plus.circle").font(.system(size: 22)).frame(width: 40, height: 40) }
                    .accessibilityLabel("ほかの絵文字")
            }
            HStack {
                Text(stampHint)
                    .font(.caption).foregroundStyle(.secondary).lineLimit(2, reservesSpace: true).minimumScaleFactor(0.7).frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(1)
                if let id = doc.selectedStamp {
                    Button(role: .destructive) { doc.deleteStamp(id) } label: { Image(systemName: "trash").frame(width: 44, height: 40) }
                        .accessibilityLabel("削除")
                }
                HStack { undoButtons }.frame(width: 104)
            }
        }
    }

    private var cropBar: some View {
        VStack(spacing: 8) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(CropAspect.allCases) { a in
                        Button { doc.setCropAspect(a) } label: {
                            Text(a.label).font(.footnote.weight(.semibold)).padding(.horizontal, 10).padding(.vertical, 6)
                                .background(Capsule().fill(doc.cropAspect == a ? Color.accentColor.opacity(0.25) : Color(.tertiarySystemFill)))
                        }.buttonStyle(.plain)
                    }
                }
            }
            HStack {
                Button { doc.turnCrop() } label: { Image(systemName: "rotate.left").frame(maxWidth: .infinity, minHeight: 40) }
                    .accessibilityLabel("回転")
                Button("リセット") { doc.resetCrop() }.frame(maxWidth: .infinity).disabled(doc.crop == nil && doc.cropAspect == .free)
                undoButtons
            }
        }
    }

    @ViewBuilder private var undoButtons: some View {
        Button { doc.undo(); afterUndo() } label: { Image(systemName: "arrow.uturn.backward") }
            .accessibilityLabel("取り消す").disabled(!doc.canUndo).frame(maxWidth: .infinity, minHeight: 40)
        Button { doc.redo(); afterUndo() } label: { Image(systemName: "arrow.uturn.forward") }
            .accessibilityLabel("やり直す").disabled(!doc.canRedo).frame(maxWidth: .infinity, minHeight: 40)
    }

    /// an undo in the crop screen may bring back strokes or stamps under the frame
    private func afterUndo() { if mode == .crop { cropImage = uncroppedImage() } }

    private func tool(_ tool: DrawTool, _ symbol: String, _ label: LocalizedStringKey) -> some View {
        Button { doc.tool = tool } label: {
            Image(systemName: symbol).frame(maxWidth: .infinity, minHeight: 40)
                .background(RoundedRectangle(cornerRadius: 8).fill(doc.tool == tool ? Color.accentColor.opacity(0.22) : Color.clear))
        }.accessibilityLabel(Text(label))
    }

    /// Close the emoji keyboard at once (a sheet opened over it would bring it back). false: it was not open.
    @discardableResult private func closeKeyboard() -> Bool {
        guard typing else { return false }
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        typing = false
        return true
    }

    private func pickEmoji(_ c: ReactionChoice) {
        let c = c.isCustom ? c : ReactionChoice(content: c.label)
        doc.chooseStamp(c) { settings.noteUsed(c) }
    }

    /// the photo with mosaics, drawing and stamps, uncropped (at most 1600 px)
    private func uncroppedImage() -> UIImage? {
        guard let photo = doc.photo else { return nil }
        let scale = min(1, 1600 / CGFloat(max(photo.width, photo.height)))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let size = CGSize(width: doc.photoSize.width * scale, height: doc.photoSize.height * scale)
        var markup = doc.markup
        markup.crop = nil
        return UIGraphicsImageRenderer(size: size, format: format).image {
            $0.cgContext.scaleBy(x: scale, y: scale)
            markup.paint(photo, in: $0.cgContext)
        }
    }

    private func finish() {
        guard !finished, let photo = doc.photo else { return }
        guard let image = doc.markup.image(of: photo) else { failed = true; return }
        finished = true
        doc.selectedStamp = nil
        save(doc, image)
        dismiss()
    }
}

extension CropAspect {
    var label: String {
        switch self {
        case .free: return L("自由")
        case .original: return L("元の比率")
        case .square: return L("正方形")
        case .r4x3: return "4:3"
        case .r3x4: return "3:4"
        case .r16x9: return "16:9"
        case .r9x16: return "9:16"
        }
    }
}

/// Invisible field behind the stamp bar's keyboard button: while `typing` it shows
/// the system emoji keyboard, and it reports the emoji typed (the field stays empty).
struct EmojiKeyField: UIViewRepresentable {
    @Binding var typing: Bool
    let onEmoji: (String) -> Void

    final class Field: UITextField, UITextFieldDelegate {
        var onEmoji: ((String) -> Void)?
        var onClose: (() -> Void)?
        var typing = false
        override var textInputMode: UITextInputMode? {
            UITextInputMode.activeInputModes.first { $0.primaryLanguage == "emoji" } ?? super.textInputMode
        }
        func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
            if let e = string.last.map(String.init), e.unicodeScalars.contains(where: { $0.properties.isEmojiPresentation || $0.properties.isEmoji && $0.value > 0xFF }) {
                onEmoji?(e)
                resignFirstResponder()
            }
            return false
        }
        func textFieldShouldReturn(_ textField: UITextField) -> Bool { resignFirstResponder(); return false }
        func textFieldDidEndEditing(_ textField: UITextField) { onClose?() }
    }

    func makeUIView(context: Context) -> Field {
        let f = Field()
        f.delegate = f
        f.tintColor = .clear
        return f
    }

    func updateUIView(_ f: Field, context: Context) {
        f.onEmoji = onEmoji
        f.onClose = { typing = false }
        guard f.typing != typing else { return }
        f.typing = typing
        // not during a view update: the field reports back into `typing`
        DispatchQueue.main.async {
            if !f.typing { f.resignFirstResponder() } else if !f.becomeFirstResponder() { typing = false }
        }
    }
}
