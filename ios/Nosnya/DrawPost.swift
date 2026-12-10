import SwiftUI
import UIKit

// MARK: - Posting

/// Post sheet: title, words, tags, who may add to it, and whether it also
/// goes to the timeline (as an image with a link).
struct DrawPostSheet: View {
    @ObservedObject var doc: DrawDocument
    var onPosted: () -> Void = {}
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var summary = ""
    @State private var tags = ""
    @AppStorage("drawCollab") private var collab = "follows"
    @AppStorage("drawTimeline") private var timeline = true
    /// timeline image: the drawing being drawn (animated WebP) or the finished picture
    @AppStorage("drawAnimated") private var animated = true
    @State private var progress: String?
    @State private var busy = false
    @State private var error: String?
    @State private var preview: UIImage?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Spacer()
                        Group {
                            if let preview { Image(uiImage: preview).resizable().interpolation(doc.pixelArt ? .none : .high).scaledToFit() }
                            else { ProgressView() }
                        }
                        .frame(height: 180)
                        Spacer()
                    }
                }
                Section("題名とひとこと") {
                    TextField("題名（なくても可）", text: $title)
                    TextField("ひとこと", text: $summary, axis: .vertical).lineLimit(1...4)
                    TextField("タグ（空白で区切る）", text: $tags).textInputAutocapitalization(.never)
                }
                Section {
                    Picker("描き足し", selection: $collab) {
                        Text("フォローしている人だけ").tag("follows")
                        Text("誰でも").tag("anyone")
                        Text("許可しない").tag("none")
                    }
                } footer: { Text("描き足しは、元の絵を消さずに上にレイヤーを重ねます。") }
                Section {
                    Toggle("タイムラインに出す", isOn: $timeline)
                    if timeline {
                        Picker("出す画像", selection: $animated) {
                            Text("描いていく様子").tag(true)
                            Text("完成品").tag(false)
                        }
                        .pickerStyle(.segmented)
                    }
                } footer: {
                    Text(timeline
                         ? (animated ? "描いた順に線が引かれていく動く画像（WebP）と、お絵描きへのリンクを投稿します。" : "完成した絵の画像と、お絵描きへのリンクを投稿します。")
                         : "お絵描きのギャラリーにだけ出します。")
                }
                if let progress { Section { HStack { ProgressView(); Text(progress).font(.footnote).foregroundStyle(.secondary) } } }
                if let error { Section { Text(error).foregroundStyle(.red).font(.footnote) } }
            }
            .navigationTitle("絵を投稿").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() }.disabled(busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button("投稿") { Task { await post() } }.bold() }
                }
            }
            .interactiveDismissDisabled(busy)
            .task {
                let d = doc.drawing
                preview = await Task.detached { DrawRender.image(d, maxSide: 540) }.value
            }
        }
    }

    private func post() async {
        busy = true; error = nil
        defer { busy = false }
        let d = doc.drawing
        let pixel = doc.pixelArt
        let server = settings.blossomServer
        let engine = model.engine
        let id = doc.id
        do {
            let enc = try drawEncode(drawing: d)
            // the image for the timeline and the gallery thumbnail
            let anim = timeline && animated && DrawRender.steps(d) > 1
            progress = anim ? "動く画像を作っています" : "画像を用意しています"
            let imageURL: String = try await Task.detached(priority: .userInitiated) { () throws -> String in
                let data: Data
                let mime: String
                if anim {
                    data = try DrawAnimation.webp(d, pixel: pixel)
                    mime = "image/webp"
                } else {
                    let png = DrawRender.image(d, maxSide: 720, pixelSharp: pixel).pngData() ?? Data()
                    guard let (c, m) = ImageCompressor.compress(png, type: .png, level: .high) else { return "" }
                    data = c; mime = m
                }
                return try engine.uploadMedia(data: data, mime: mime, server: server).url
            }.value
            progress = "投稿しています"
            let hashtags = tags.split(whereSeparator: { $0 == " " || $0 == "　" }).map(String.init)
            let post = DrawPost(identifier: id, title: title, summary: summary, hashtags: hashtags, collab: collab,
                                content: enc.content, width: d.width, height: d.height,
                                layers: UInt32(d.layers.filter(\.visible).count), pixel: pixel,
                                imageUrl: imageURL, timeline: timeline)
            _ = try await Task.detached { try engine.postDrawing(p: post) }.value
            DrawPosted.mark(id)
            dismiss()
            onPosted()
        } catch {
            self.error = error.localizedDescription
        }
        progress = nil
    }
}

/// The stroke-order animation as an animated WebP for the timeline
/// (spec 9: ≤ 6 s, 15 fps, ≤ 720 px, holds the finished picture 2 s, ~2 MB).
enum DrawAnimation {
    static func webp(_ d: Drawing, pixel: Bool) throws -> Data {
        let total = DrawRender.steps(d)
        var side: CGFloat = 720
        var quality: Float = 75
        // shrink when the result is too large
        for _ in 0..<3 {
            let out = try encode(d, total: total, side: side, quality: quality, pixel: pixel)
            if out.count <= 2_000_000 { return out }
            side *= 0.75; quality -= 10
        }
        return try encode(d, total: total, side: side, quality: quality, pixel: pixel)
    }

    private static func encode(_ d: Drawing, total: Int, side: CGFloat, quality: Float, pixel: Bool) throws -> Data {
        let scale = side / CGFloat(max(d.width, d.height))
        let w = max(1, Int(CGFloat(d.width) * scale)), h = max(1, Int(CGFloat(d.height) * scale))
        let fps = 15
        // drawing time: up to 4 s (a few strokes take less), then the picture stays 2 s
        let drawMs = min(4000, max(1000, total * 250))
        let frames = max(2, drawMs * fps / 1000)
        let enc = try AnimWebp(width: UInt32(w), height: UInt32(h), quality: quality)
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        for f in 0...frames {
            let pos = Double(total) * Double(f) / Double(frames)
            let ok = rgba.withUnsafeMutableBytes { buf -> Bool in
                guard let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
                ctx.setFillColor(UIColor.white.cgColor)
                ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
                ctx.translateBy(x: 0, y: CGFloat(h)); ctx.scaleBy(x: 1, y: -1)   // UIKit orientation
                ctx.scaleBy(x: scale, y: scale)
                if pixel { ctx.setShouldAntialias(false) }
                DrawRender.draw(d, in: ctx, upTo: Int(pos), partial: CGFloat(pos - floor(pos)))
                return true
            }
            guard ok else { throw NSError(domain: "nosnya", code: 2, userInfo: [NSLocalizedDescriptionKey: "画像を作れませんでした"]) }
            try enc.addFrame(rgba: Data(rgba), timestampMs: Int32(f * 1000 / fps))
        }
        return try enc.finish(endMs: Int32(frames * 1000 / fps + 2000))
    }
}

/// Drafts that have been posted (so the gallery can mark them).
enum DrawPosted {
    static func mark(_ id: String) {
        var s = Set(UserDefaults.standard.stringArray(forKey: "drawPosted") ?? [])
        s.insert(id)
        UserDefaults.standard.set(Array(s), forKey: "drawPosted")
    }
    static func contains(_ id: String) -> Bool { (UserDefaults.standard.stringArray(forKey: "drawPosted") ?? []).contains(id) }
}

// MARK: - Gallery card and viewer

/// Renders a posted drawing (decoded once, off the main thread).
struct DrawingThumb: View {
    let content: String
    var side: CGFloat = 360
    @State private var img: UIImage?
    var body: some View {
        RoundedRectangle(cornerRadius: 12).fill(Color.white)
            .aspectRatio(1, contentMode: .fit)
            .overlay { if let img { Image(uiImage: img).resizable().interpolation(.none).scaledToFit() } }
            .clipShape(RoundedRectangle(cornerRadius: 12))
            .task(id: content) {
                let c = content, s = side
                img = await Task.detached(priority: .utility) { drawDecode(content: c).map { DrawRender.image($0, maxSide: s, pixelSharp: true) } }.value
            }
    }
}

struct DrawingCell: View {
    let row: DrawingRow
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            DrawingThumb(content: row.content)
            HStack(spacing: 4) {
                RemoteImage(url: row.picture, size: 16) { Theme.color(for: row.pubkey) }.clipShape(Circle())
                Text(row.title.isEmpty ? row.author : row.title).font(.caption).lineLimit(1)
                Spacer(minLength: 0)
                if row.collab != "none" { Image(systemName: "person.2.fill").font(.caption2).foregroundStyle(Theme.accent) }
            }
        }
    }
}

struct DrawingRoute: Hashable {
    let pubkey: String
    let identifier: String
    /// id understood by openNote: "draw:<pubkey>:<d>"
    var noteId: String { "draw:\(pubkey):\(identifier)" }
}

extension NavigationPath {
    /// push a note, or a drawing when the id is "draw:<pubkey>:<d>"
    mutating func appendNote(_ id: String) {
        if id.hasPrefix("draw:") {
            let parts = id.split(separator: ":", maxSplits: 2).map(String.init)
            if parts.count == 3 { append(DrawingRoute(pubkey: parts[1], identifier: parts[2])); return }
        }
        append(NoteRoute(id: id))
    }
}

/// One drawing: plays the strokes in the order they were drawn, then stays.
struct DrawingView: View {
    let pubkey: String
    let identifier: String
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.dismiss) private var dismiss
    @State private var row: DrawingRow?
    @State private var drawing: Drawing?
    @State private var pos = 0.0
    private var step: Int { Int(pos) }
    @State private var total = 0
    @State private var playing = false
    @State private var confirmDelete = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 14).fill(Color.white)
                    if let drawing {
                        DrawingFrame(drawing: drawing, upTo: Int(pos), partial: CGFloat(pos - floor(pos)))
                    } else {
                        ProgressView()
                    }
                }
                .aspectRatio(CGFloat(drawing?.width ?? 1) / CGFloat(max(1, drawing?.height ?? 1)), contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: 14))
                .onTapGesture { replay() }
                if total > 0 {
                    HStack {
                        Button { replay() } label: { Label(playing ? "再生中" : "描いた順に見る", systemImage: playing ? "pause.fill" : "play.fill") }
                            .font(.footnote).disabled(playing)
                        Spacer()
                        Text("\(min(step, total)) / \(total)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                if let r = row {
                    if !r.title.isEmpty { Text(r.title).font(.title3.bold()) }
                    if !r.summary.isEmpty { Text(r.summary).font(.system(size: settings.bodySize)) }
                    HStack(spacing: 8) {
                        RemoteImage(url: r.picture, size: 28) { Theme.color(for: r.pubkey) }.clipShape(Circle())
                        VStack(alignment: .leading, spacing: 1) {
                            Text(r.author).font(.subheadline.bold())
                            Text(TimeFormat.absolute(r.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        }
                    }
                    .onTapGesture { openProfile(r.pubkey) }
                    Label(collabText(r.collab), systemImage: r.collab == "none" ? "lock" : "person.2")
                        .font(.footnote).foregroundStyle(.secondary)
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                }
            }
            .padding(14)
        }
        .navigationTitle("お絵描き").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if let r = row {
                        Button { UIPasteboard.general.string = "nostr:" + r.naddr } label: { Label("リンクをコピー", systemImage: "link") }
                        if let d = drawing {
                            ShareLink(item: Image(uiImage: DrawRender.image(d, maxSide: 1080, pixelSharp: true)), preview: SharePreview(r.title.isEmpty ? "お絵描き" : r.title)) {
                                Label("画像を共有", systemImage: "square.and.arrow.up")
                            }
                        }
                        if r.pubkey == model.engine.myPubkey() {
                            Button(role: .destructive) { confirmDelete = true } label: { Label("この絵を消す", systemImage: "trash") }
                        }
                    }
                } label: { Image(systemName: "ellipsis.circle") }
            }
        }
        .confirmationDialog("この絵を消しますか？", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("消す", role: .destructive) {
                guard let r = row else { return }
                do { try model.engine.deleteDrawing(id: r.id, identifier: r.identifier); dismiss() }
                catch { self.error = error.localizedDescription }
            }
        } message: { Text("リレーに削除をお願いします（NIP-09）。すでに見た人の端末には残ることがあります。") }
        .onAppear(perform: load)
        .onChange(of: model.tick) { _, _ in if row == nil { load() } }
    }

    private func collabText(_ c: String) -> String {
        switch c {
        case "anyone": return "誰でも描き足せます"
        case "follows": return "作者がフォローしている人が描き足せます"
        default: return "描き足しは許可されていません"
        }
    }

    private func load() {
        guard row == nil, let r = model.engine.drawing(pubkey: pubkey, identifier: identifier) else { return }
        row = r
        Task {
            let c = r.content
            let d = await Task.detached { drawDecode(content: c) }.value
            drawing = d
            if let d { total = DrawRender.steps(d); pos = 0; replay() }
        }
    }

    /// stroke-order animation: about 4 s whatever the number of strokes
    private func replay() {
        guard !playing, total > 0 else { return }
        playing = true
        pos = 0
        let frames = 120
        Task {
            for f in 1...frames {
                try? await Task.sleep(for: .milliseconds(33))
                pos = Double(total) * Double(f) / Double(frames)
            }
            playing = false
        }
    }
}

/// Stroke-order playback of a drawing (editor preview): play / pause, scrub, speed.
struct StrokePlayer: View {
    let drawing: Drawing
    @Environment(\.dismiss) private var dismiss
    /// position in steps; the fraction is how much of the next stroke is drawn
    @State private var pos = 0.0
    private var step: Int { Int(pos) }
    @State private var playing = false
    @State private var seconds = 4.0
    @State private var run = 0
    private var total: Int { DrawRender.steps(drawing) }

    var body: some View {
        NavigationStack {
            VStack(spacing: 14) {
                ZStack {
                    Color.white
                    DrawingFrame(drawing: drawing, upTo: step, partial: CGFloat(pos - floor(pos)))
                }
                .aspectRatio(CGFloat(drawing.width) / CGFloat(max(1, drawing.height)), contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: 14))
                .onTapGesture { toggle() }
                HStack(spacing: 12) {
                    Button { toggle() } label: { Image(systemName: playing ? "pause.fill" : "play.fill").font(.title2).frame(width: 44, height: 44) }
                        .accessibilityLabel(playing ? "止める" : "再生")
                    Slider(value: Binding(get: { pos }, set: { playing = false; run += 1; pos = $0 }), in: 0...Double(max(1, total)))
                    Text("\(step)/\(total)").font(.caption.monospacedDigit()).foregroundStyle(.secondary).frame(minWidth: 64, alignment: .trailing)
                }
                Picker("速さ", selection: $seconds) {
                    Text("2 秒").tag(2.0)
                    Text("4 秒").tag(4.0)
                    Text("8 秒").tag(8.0)
                    Text("1 本ずつ").tag(0.0)
                }
                .pickerStyle(.segmented)
                Text("タイムラインに出すアニメーションも、この順番になります。").font(.caption).foregroundStyle(.secondary)
                Spacer()
            }
            .padding(16)
            .navigationTitle("描いた順に見る").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("閉じる") { dismiss() } } }
            .onAppear { pos = 0; toggle() }
            .onChange(of: seconds) { _, _ in if playing { playing = false; run += 1; toggle() } }
        }
    }

    private func toggle() {
        if playing { playing = false; run += 1; return }
        guard total > 0 else { return }
        if pos >= Double(total) { pos = 0 }
        playing = true
        run += 1
        let my = run
        let start = pos
        Task {
            // 30 frames a second; "1 本ずつ" takes 0.6 s per stroke, else the whole drawing in `seconds`
            let n = Double(total) - start
            let duration = seconds == 0 ? n * 0.6 : seconds * n / Double(total)
            let frames = max(1, Int(duration * 30))
            for f in 1...frames {
                try? await Task.sleep(for: .milliseconds(33))
                guard run == my else { return }
                pos = start + n * Double(f) / Double(frames)
            }
            if run == my { playing = false }
        }
    }
}

/// Drawing scaled to fit, drawn up to `upTo` steps (strokes / painted cells).
struct DrawingFrame: UIViewRepresentable {
    let drawing: Drawing
    let upTo: Int
    var partial: CGFloat = 0
    func makeUIView(context: Context) -> FrameView { let v = FrameView(); v.backgroundColor = .white; return v }
    func updateUIView(_ v: FrameView, context: Context) { v.drawing = drawing; v.upTo = upTo; v.partial = partial; v.setNeedsDisplay() }

    final class FrameView: UIView {
        var drawing: Drawing?
        var upTo = Int.max
        var partial: CGFloat = 0
        override func draw(_ rect: CGRect) {
            guard let d = drawing, let ctx = UIGraphicsGetCurrentContext() else { return }
            let s = min(bounds.width / CGFloat(d.width), bounds.height / CGFloat(d.height))
            ctx.translateBy(x: (bounds.width - CGFloat(d.width) * s) / 2, y: (bounds.height - CGFloat(d.height) * s) / 2)
            ctx.scaleBy(x: s, y: s)
            ctx.interpolationQuality = .none
            DrawRender.draw(d, in: ctx, upTo: upTo, partial: partial)
        }
    }
}

/// Timeline card for a note that links a drawing (nostr:naddr of kind 31892).
struct DrawingCard: View {
    let pubkey: String
    let identifier: String
    @EnvironmentObject var model: AppModel
    @Environment(\.openNote) private var openNote
    @State private var row: DrawingRow?
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "paintbrush.pointed.fill").foregroundStyle(Theme.accent)
                Text("お絵描き").font(.caption.bold()).foregroundStyle(.secondary)
                if let r = row, !r.title.isEmpty { Text(r.title).font(.caption).lineLimit(1) }
                Spacer()
                Image(systemName: "play.circle").foregroundStyle(.secondary)
            }
            if let r = row {
                DrawingThumb(content: r.content, side: 480).frame(maxWidth: 260)
            } else {
                HStack(spacing: 6) { ProgressView().controlSize(.small); Text("読み込み中").font(.footnote).foregroundStyle(.secondary) }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground).opacity(0.6)))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color(.separator), lineWidth: 0.5))
        .contentShape(RoundedRectangle(cornerRadius: 12))
        .onTapGesture { openNote(DrawingRoute(pubkey: pubkey, identifier: identifier).noteId) }
        .onAppear(perform: load)
        .onChange(of: model.tick) { _, _ in if row == nil { load() } }
    }
    private func load() { if row == nil, let r = model.engine.drawing(pubkey: pubkey, identifier: identifier) { row = r } }
}
