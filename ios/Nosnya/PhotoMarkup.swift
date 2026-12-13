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
        return true
    }
}

struct PhotoEditor: View {
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var model: AppModel
    @StateObject private var doc: DrawDocument
    @State private var colors = false
    @State private var brushes = false
    @State private var failed = false
    let save: (DrawDocument, UIImage) -> Void

    init(photo: CGImage, previous: DrawDocument?, save: @escaping (DrawDocument, UIImage) -> Void) {
        _doc = StateObject(wrappedValue: DrawDocument(photo: photo, previous: previous))
        self.save = save
    }

    var body: some View {
        NavigationStack {
            VStack {
                CanvasRepresentable(doc: doc)
                if let notice = doc.notice { Text(notice).font(.caption) }
                HStack {
                    tool(.pen, "pencil.tip", "ペン")
                    tool(.eraser, "eraser", "消しゴム")
                    tool(.fill, "drop.fill", "塗りつぶし")
                    tool(.mosaic, "square.grid.3x3.fill", "モザイク")
                    Button { colors = true } label: {
                        Circle().fill(Color(DrawRender.color(doc.color))).frame(width: 26, height: 26).overlay(Circle().stroke(.secondary))
                    }.accessibilityLabel("色").frame(maxWidth: .infinity)
                    Button { doc.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                        .accessibilityLabel("取り消す").disabled(!doc.canUndo).frame(maxWidth: .infinity)
                    Button { doc.redo() } label: { Image(systemName: "arrow.uturn.forward") }
                        .accessibilityLabel("やり直す").disabled(!doc.canRedo).frame(maxWidth: .infinity)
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
            .padding(.horizontal, 8)
            .navigationTitle("描き足す").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("キャンセル") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("完了") { finish() } }
            }
            .sheet(isPresented: $colors) { ColorSheet(doc: doc, owner: model.engine.myPubkey() ?? "") }
            .sheet(isPresented: $brushes) { BrushSheet(doc: doc) }
            .alert("画像を変換できませんでした", isPresented: $failed) { Button("OK") {} }
        }
    }

    private func tool(_ tool: DrawTool, _ symbol: String, _ label: LocalizedStringKey) -> some View {
        Button { doc.tool = tool } label: {
            Image(systemName: symbol).frame(maxWidth: .infinity, minHeight: 40)
                .background(RoundedRectangle(cornerRadius: 8).fill(doc.tool == tool ? Color.accentColor.opacity(0.22) : Color.clear))
        }.accessibilityLabel(Text(label))
    }

    private func finish() {
        guard let photo = doc.photo else { return }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        var ok = false
        let image = UIGraphicsImageRenderer(size: CGSize(width: photo.width, height: photo.height), format: format).image {
            ok = doc.markup.paint(photo, in: $0.cgContext)
        }
        guard ok else { failed = true; return }
        save(doc, image)
        dismiss()
    }
}
