import AVKit
import ImageIO
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// Image compression presets (setting). Decoding goes straight to the target
/// size with ImageIO, so a 48 MP photo never becomes a full bitmap in memory.
enum Compression: Int, CaseIterable, Identifiable {
    case low = 0, medium, high, original
    var id: Int { rawValue }

    var label: String {
        switch self {
        case .low: return L("低画質（長辺 1024px・軽い）")
        case .medium: return L("標準（長辺 1600px）")
        case .high: return L("高画質（長辺 2560px）")
        case .original: return L("元の大きさ（WebP 再圧縮のみ）")
        }
    }
    var maxPixel: Int? { [1024, 1600, 2560, nil][rawValue] }
    /// WebP quality (0-100)
    var quality: Float { [70, 80, 88, 92][rawValue] }
}

enum ImageCompressor {
    /// Resize with ImageIO and encode WebP in Rust (libwebp), embedding the
    /// photo's ICC profile so wide-gamut (Display P3) colours survive.
    /// GIFs are passed through to keep animation. EXIF / GPS are not copied.
    static func compress(_ data: Data, type: UTType?, level: Compression) -> (Data, String)? {
        if type?.conforms(to: .gif) == true { return (data, "image/gif") }
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any]
        let w = props?[kCGImagePropertyPixelWidth] as? Int ?? 4096
        let h = props?[kCGImagePropertyPixelHeight] as? Int ?? 4096
        let maxPx = min(level.maxPixel ?? max(w, h), max(w, h))
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,   // apply EXIF orientation
            kCGImageSourceThumbnailMaxPixelSize: maxPx,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        // keep the source colour space (P3 stays P3); fall back to sRGB
        let space = cg.colorSpace.flatMap { $0.model == .rgb ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)!
        let icc = (space.copyICCData() as Data?) ?? Data()
        let width = cg.width, height = cg.height
        var rgba = [UInt8](repeating: 0, count: width * height * 4)
        let ok = rgba.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard ok else { return nil }
        unpremultiply(&rgba)
        guard let webp = try? encodeWebp(rgba: Data(rgba), width: UInt32(width), height: UInt32(height), quality: level.quality, icc: icc) else { return nil }
        return (webp, "image/webp")
    }

    /// CGContext gives premultiplied alpha; WebP wants straight alpha.
    private static func unpremultiply(_ px: inout [UInt8]) {
        var i = 0
        while i < px.count {
            let a = Int(px[i + 3])
            if a != 0 && a != 255 {
                px[i] = UInt8(min(255, Int(px[i]) * 255 / a))
                px[i + 1] = UInt8(min(255, Int(px[i + 1]) * 255 / a))
                px[i + 2] = UInt8(min(255, Int(px[i + 2]) * 255 / a))
            }
            i += 4
        }
    }
}

/// One image or video waiting to be posted (Discord-style tray above the text field).
@MainActor
final class Attachment: ObservableObject, Identifiable {
    let id = UUID()
    @Published var preview: UIImage
    /// a video (shown with ▶ and its length)
    var isVideo = false
    var seconds: Double = 0
    /// local file of a converted video (deleted after upload)
    var videoFile: URL?
    /// larger local image for the full-screen view (released when posted)
    var large: UIImage?
    @Published var url: String?
    @Published var error: String?
    /// what a video is doing now (読み込み中 / 軽くしています / アップロード中)
    @Published var status: String?
    var uploading: Bool { url == nil && error == nil }

    init(preview: UIImage) { self.preview = preview }
}

/// Attachments for one composer. Uploads start as soon as a photo is picked.
@MainActor
final class AttachmentTray: ObservableObject {
    @Published var items: [Attachment] = []

    var uploading: Bool { items.contains { $0.uploading } }
    var urls: [String] { items.compactMap(\.url) }
    var hasFailed: Bool { items.contains { $0.error != nil } }

    func remove(_ a: Attachment) { items.removeAll { $0.id == a.id } }
    func clear() { items = [] }

    /// Text to post: the typed text followed by the image URLs.
    func compose(_ text: String) -> String {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return ([t] + urls).filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// Add picked items in the order they were picked: each gets its place in
    /// the tray at once, then loads / converts / uploads in the background.
    func add(_ picked: [PhotosPickerItem], engine: Engine, settings: Settings) {
        let slots = picked.map { item -> (PhotosPickerItem, Attachment) in
            let a = Attachment(preview: UIImage(systemName: Self.isVideo(item) ? "video" : "photo")!)
            a.isVideo = Self.isVideo(item)
            items.append(a)
            return (item, a)
        }
        for (item, a) in slots {
            Task { await (a.isVideo ? fillVideo(a, item, engine: engine, settings: settings) : fill(a, item, engine: engine, settings: settings)) }
        }
    }

    nonisolated static func isVideo(_ item: PhotosPickerItem) -> Bool {
        item.supportedContentTypes.contains { $0.conforms(to: .movie) || $0.conforms(to: .video) }
    }

    private func fill(_ a: Attachment, _ item: PhotosPickerItem, engine: Engine, settings: Settings) async {
        guard let raw = try? await item.loadTransferable(type: Data.self) else { a.error = L("読み込めませんでした"); objectWillChange.send(); return }
        let type = item.supportedContentTypes.first
        // small preview decoded straight from the file
        if let thumb = Self.thumbnail(raw, px: 240) { a.preview = thumb }
        a.large = Self.thumbnail(raw, px: 1600)
        objectWillChange.send()
        let level = Compression(rawValue: settings.imageCompression) ?? .medium
        let server = settings.blossomServer
        do {
            let url = try await Task.detached(priority: .userInitiated) { () throws -> String in
                guard let (data, mime) = ImageCompressor.compress(raw, type: type, level: level) else {
                    throw NSError(domain: "nosnya", code: 1, userInfo: [NSLocalizedDescriptionKey: L("画像を変換できませんでした")])
                }
                return try engine.uploadMedia(data: data, mime: mime, server: server).url
            }.value
            // post only once the server really serves it (some answer "not found" for a moment)
            a.status = L("確認中")
            objectWillChange.send()
            _ = await ImageLoader.waitUntilServed(url)
            a.status = nil
            a.url = url
        } catch {
            a.error = error.message
        }
        objectWillChange.send()
    }

    /// Videos: copy out of the library, make them light (H.264 MP4, ≤ 720p),
    /// upload to the server for moving pictures (share.yabu.me re-encodes videos).
    private func fillVideo(_ a: Attachment, _ item: PhotosPickerItem, engine: Engine, settings: Settings) async {
        a.status = L("読み込み中")
        objectWillChange.send()
        do {
            guard let movie = try await item.loadTransferable(type: PickedMovie.self) else { throw NSError(domain: "nosnya", code: 5, userInfo: [NSLocalizedDescriptionKey: L("動画を読み込めませんでした")]) }
            defer { try? FileManager.default.removeItem(at: movie.url) }
            a.status = L("軽くしています")
            objectWillChange.send()
            let r = try await VideoCompressor.compress(movie.url)
            if let p = r.poster { a.preview = p; a.large = p }
            a.seconds = r.seconds
            a.videoFile = r.file
            a.status = L("アップロード中")
            objectWillChange.send()
            let server = settings.animServer
            let url = try await Task.detached(priority: .userInitiated) { () throws -> String in
                defer { try? FileManager.default.removeItem(at: r.file) }
                let data = try Data(contentsOf: r.file, options: .mappedIfSafe)
                return try engine.uploadMedia(data: data, mime: "video/mp4", server: server).url
            }.value
            a.status = L("確認中")
            objectWillChange.send()
            _ = await ImageLoader.waitUntilServed(url)
            a.url = url
            a.status = nil
        } catch {
            a.error = error.message
            a.status = nil
        }
        objectWillChange.send()
    }

    /// UI test hook: add a local image as if it were picked and uploaded.
    func addTest(path: String) {
        guard let d = FileManager.default.contents(atPath: path), let t = Self.thumbnail(d, px: 240) else { return }
        let a = Attachment(preview: t)
        a.large = Self.thumbnail(d, px: 1600)
        a.url = "https://share.yabu.me/test.jpg"
        items.append(a)
        let b = Attachment(preview: t)   // one still uploading
        items.append(b)
    }

    nonisolated static func thumbnail(_ data: Data, px: Int) -> UIImage? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let o: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: px]
        return CGImageSourceCreateThumbnailAtIndex(src, 0, o as CFDictionary).map(UIImage.init(cgImage:))
    }
}

/// Photo button for composers.
struct AttachButton: View {
    @ObservedObject var tray: AttachmentTray
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var picked: [PhotosPickerItem] = []

    var body: some View {
        // selectionBehavior .ordered: the picker numbers the picks and keeps that order
        PhotosPicker(selection: $picked, maxSelectionCount: max(1, 4 - tray.items.count), selectionBehavior: .ordered,
                     matching: .any(of: [.images, .videos]), photoLibrary: .shared()) {
            Image(systemName: "photo").font(.system(size: 18))
                .frame(width: 38, height: 38)
                .background(Circle().fill(Color(.tertiarySystemFill)))
        }
        .disabled(model.npub == nil || model.engine.signerKind() == "readonly" || tray.items.count >= 4)
        .onChange(of: picked) { _, items in
            guard !items.isEmpty else { return }
            picked = []
            tray.add(items, engine: model.engine, settings: settings)
        }
    }
}

/// Thumbnails above the text field; tap to view large, × to remove.
struct AttachmentStrip: View {
    @ObservedObject var tray: AttachmentTray
    @State private var viewing: Attachment?

    var body: some View {
        if !tray.items.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    ForEach(tray.items) { a in AttachmentThumb(a: a, onTap: { viewing = a }, onRemove: { tray.remove(a) }) }
                }
                .padding(.horizontal, 14).padding(.top, 8)
            }
            .fullScreenCover(item: $viewing) { a in AttachmentViewer(a: a) }
            .onAppear {
                // UI test hook
                if UserDefaults.standard.bool(forKey: "testAttachOpen"), viewing == nil { viewing = tray.items.first }
            }
        }
    }
}

private struct AttachmentThumb: View {
    @ObservedObject var a: Attachment
    let onTap: () -> Void
    let onRemove: () -> Void

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.clear.frame(width: 84, height: 84)
                .overlay { Image(uiImage: a.preview).resizable().scaledToFill().frame(width: 84, height: 84) }
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay {
                    if a.uploading {
                        RoundedRectangle(cornerRadius: 10).fill(.black.opacity(0.45)).overlay {
                            VStack(spacing: 4) {
                                ProgressView().tint(.white)
                                if let s = a.status { Text(s).font(.system(size: 9, weight: .bold)).foregroundStyle(.white) }
                            }
                        }
                    } else if a.error != nil {
                        RoundedRectangle(cornerRadius: 10).fill(.black.opacity(0.55))
                            .overlay(Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.yellow))
                    }
                }
                .overlay(alignment: .bottomLeading) {
                    if a.isVideo, !a.uploading {
                        Label(a.seconds > 0 ? Self.time(a.seconds) : "", systemImage: "play.fill")
                            .font(.system(size: 10, weight: .bold)).foregroundStyle(.white)
                            .padding(.horizontal, 5).padding(.vertical, 2)
                            .background(Capsule().fill(.black.opacity(0.6))).padding(4)
                    }
                }
                .onTapGesture(perform: onTap)
            Button(action: onRemove) {
                Image(systemName: "xmark.circle.fill").font(.system(size: 20))
                    .symbolRenderingMode(.palette).foregroundStyle(.white, .black.opacity(0.7))
            }
            .offset(x: 6, y: -6)
        }
    }

    static func time(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}

/// Full screen view of an attachment before posting (pinch / double-tap to zoom).
private struct AttachmentViewer: View {
    @ObservedObject var a: Attachment
    @Environment(\.dismiss) private var dismiss
    @State private var full: UIImage?
    @State private var scale: CGFloat = 1
    @State private var base: CGFloat = 1

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.black.ignoresSafeArea()
            if a.isVideo, let u = a.url, let url = URL(string: u) {
                // uploaded: play it from the server (what others will see)
                VideoPlayer(player: AVPlayer(url: url)).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Image(uiImage: a.large ?? full ?? a.preview).resizable().scaledToFit()
                    .scaleEffect(scale)
                    .gesture(MagnificationGesture().onChanged { scale = max(1, base * $0) }.onEnded { _ in base = scale })
                    .onTapGesture(count: 2) { withAnimation { scale = scale > 1 ? 1 : 2.5; base = scale } }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
                    .frame(width: 40, height: 40).background(Circle().fill(.white.opacity(0.2)))
            }
            .padding()
            if let e = a.error {
                Text(e).font(.footnote).foregroundStyle(.white).padding(10)
                    .background(RoundedRectangle(cornerRadius: 8).fill(.red.opacity(0.8)))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom).padding(.bottom, 40)
            }
        }
        .task {
            if !a.isVideo, a.large == nil, let u = a.url { full = await ImageLoader.shared.image(u, px: 2048) }
        }
    }
}

/// Settings screen for media.
struct MediaSettingsView: View {
    @EnvironmentObject var settings: Settings
    @State private var server = ""

    static let presets = ["https://share.yabu.me", "https://nostr.build", "https://blossom.primal.net", "https://cdn.satellite.earth"]

    var body: some View {
        List {
            Section {
                ForEach(Self.presets, id: \.self) { s in
                    Button {
                        settings.blossomServer = s
                    } label: {
                        HStack {
                            Text(URL(string: s)?.host ?? s).foregroundStyle(.primary)
                            Spacer()
                            if settings.blossomServer == s { Image(systemName: "checkmark").foregroundStyle(Theme.accent) }
                        }
                    }
                }
                HStack {
                    TextField("https://…", text: $server)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    Button("使う") {
                        let s = server.trimmingCharacters(in: .whitespaces)
                        settings.blossomServer = s.contains("://") ? s : "https://\(s)"
                        server = ""
                    }
                    .disabled(server.isEmpty)
                }
                if !Self.presets.contains(settings.blossomServer) {
                    HStack { Text(settings.blossomServer).font(.footnote); Spacer(); Image(systemName: "checkmark").foregroundStyle(Theme.accent) }
                }
            } header: {
                Text("アップロード先（Blossom）")
            } footer: {
                Text("画像は選んだサーバーにアップロードし、その URL を投稿に入れます。サーバーによっては事前の登録や支払いが必要です。")
            }
            Section {
                Picker("", selection: $settings.animServer) {
                    ForEach(Self.presets, id: \.self) { s in Text(URL(string: s)?.host ?? s).tag(s) }
                    if !Self.presets.contains(settings.animServer) { Text(settings.animServer).tag(settings.animServer) }
                }
                .pickerStyle(.inline).labelsHidden()
            } header: {
                Text("お絵描きの動く画像のアップロード先")
            } footer: {
                Text("動く GIF・PNG をそのまま保存するサーバーにしています（share.yabu.me は動く PNG を受け付けず、GIF は WebP に変えます）。")
            }
            Section {
                Picker("", selection: $settings.imageCompression) {
                    ForEach(Compression.allCases) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.inline).labelsHidden()
            } header: {
                Text("画像の圧縮")
            } footer: {
                Text("送る前にこの端末で縮小して WebP に変換します。写真の色の範囲（Display P3 など）はカラープロファイルごと残します。位置情報などのメタデータは消します。GIF はそのまま送ります。")
            }
        }
        .navigationTitle("画像の投稿")
        .navigationBarTitleDisplayMode(.inline)
    }
}
