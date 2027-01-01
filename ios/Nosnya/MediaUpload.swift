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
    static func compress(_ data: Data, type: UTType?, level: Compression, markup: PhotoMarkup? = nil) -> (Data, String)? {
        if markup == nil && type?.conforms(to: .gif) == true { return (data, "image/gif") }
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any]
        let w = props?[kCGImagePropertyPixelWidth] as? Int ?? 4096
        let h = props?[kCGImagePropertyPixelHeight] as? Int ?? 4096
        var maxPx = min(level.maxPixel ?? max(w, h), max(w, h))
        // a crop keeps more of the chosen part (decoding at most twice the preset, 2560 px)
        if let crop = markup?.crop, let limit = level.maxPixel {
            let kept = max(crop.rect.width, crop.rect.height) / max(markup!.size.width, markup!.size.height)
            maxPx = min(max(w, h), max(maxPx, min(2 * limit, 2560, Int((CGFloat(limit) / max(kept, 0.01)).rounded()))))
        }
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
        var width = cg.width, height = cg.height
        // drawing units → decoded pixels
        let scale = markup.map { CGFloat(cg.width) / $0.size.width } ?? 1
        if let markup, markup.crop != nil { (width, height) = markup.outputPixels(scale: scale) }
        var rgba = [UInt8](repeating: 0, count: width * height * 4)
        let ok = rgba.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            if let markup, markup.crop != nil {
                ctx.translateBy(x: 0, y: CGFloat(height))
                ctx.scaleBy(x: 1, y: -1)
                return markup.export(cg, in: ctx, scale: scale)
            }
            if let markup {
                ctx.translateBy(x: 0, y: CGFloat(height))
                ctx.scaleBy(x: CGFloat(width) / CGFloat(markup.drawing.width), y: -CGFloat(height) / CGFloat(markup.drawing.height))
                return markup.paint(cg, in: ctx)
            }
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
    /// Local copies, kept on disk (not in memory) until the attachment goes away:
    /// the photo as picked, or the converted video.
    var photoFile: URL?
    var videoFile: URL?
    deinit { for f in [photoFile, videoFile] { if let f { try? FileManager.default.removeItem(at: f) } } }
    @Published var url: String?
    @Published var error: String?
    /// what it is doing now (読み込み中 / 軽くしています / アップロード中)
    @Published var status: String?
    /// where it came from, to read it again after a failure
    var item: PhotosPickerItem?
    var pasted: NSItemProvider?
    var sourceType: UTType?
    var edits: DrawDocument?
    var editable = false
    /// read and converted: can be uploaded
    var ready: Bool { photoFile != nil || videoFile != nil }
    var uploading: Bool { url == nil && error == nil && (!ready || status != nil) }

    init(preview: UIImage) { self.preview = preview }

    /// The photo as picked, for the editor (decoded when asked for, never kept here).
    func photo() async -> CGImage? {
        guard let photoFile else { return nil }
        return await Task.detached(priority: .userInitiated) { Self.decode(photoFile) }.value
    }

    /// What will be posted, for the full-screen view.
    func opened() async -> UIImage? {
        guard let photoFile else { return nil }
        let markup = edits?.markup
        return await Task.detached(priority: .userInitiated) {
            guard let photo = Self.decode(photoFile) else { return nil }
            return markup.map { $0.image(of: photo) } ?? UIImage(cgImage: photo)
        }.value
    }

    nonisolated private static func decode(_ file: URL) -> CGImage? {
        (try? Data(contentsOf: file, options: .mappedIfSafe)).flatMap { AttachmentTray.thumbnail($0, px: 1600)?.cgImage }
    }
}

/// What the user wants with a song in a post, but the song does not get.
struct MissingLinks {
    let page, cover, answered: Bool

    /// nil when nothing is missing
    init?(page: Bool, cover: Bool, answered: Bool) {
        guard page || cover else { return nil }
        (self.page, self.cover, self.answered) = (page, cover, answered)
    }

    var text: String {
        switch (page, cover) {
        case (true, true): answered ? L("再生リンクもジャケットも付けられない曲でした") : L("Apple から答えがなく、再生リンクもジャケットも付けられませんでした")
        case (true, false): answered ? L("再生リンクを付けられない曲でした") : L("Apple から答えがなく、再生リンクを付けられませんでした")
        default: answered ? L("ジャケットを付けられない曲でした") : L("Apple から答えがなく、ジャケットを付けられませんでした")
        }
    }
}

/// Attachments for one composer. Post photos stay local until submission.
@MainActor
final class AttachmentTray: ObservableObject {
    /// photos and videos in one post
    static let limit = 10
    /// uploads running at the same time
    private static let uploads = 2
    /// reading picked photos, decoding them, and converting videos: a few at a
    /// time, in the order picked, however many are attached
    private static let reading = AsyncGate(limit: 2, newestFirst: false)
    private static let decoding = AsyncGate(limit: 1, newestFirst: false)
    private static let videos = AsyncGate(limit: 1, newestFirst: false)

    @Published var items: [Attachment] = []

    @Published private(set) var sending = false
    @Published var uploadError: String?
    /// what the song put in does not get; shown for a moment
    @Published private(set) var missingLinks: MissingLinks?
    private var linkSearch: Task<Void, Never>?
    /// the submission under way
    private var job: (owner: String?, engine: Engine, settings: Settings, post: () -> Void)?
    var uploading: Bool { sending || items.contains { $0.uploading } }
    var urls: [String] { items.compactMap(\.url) }
    /// something could not be read (a failed upload is simply tried again by sending)
    var hasFailed: Bool { items.contains { $0.error != nil && !$0.ready } }

    /// Also while sending: the rest goes on. Taking out the last one stops the post.
    func remove(_ a: Attachment) {
        uploadError = nil
        items.removeAll { $0.id == a.id }
        guard sending else { return }
        if items.isEmpty { job = nil; sending = false } else { advance() }
    }
    func clear() { items = []; uploadError = nil; forgetLinks() }

    /// Puts the addresses of a song's page and cover, those wanted, at the end of the text when
    /// they are found; `piece` is the text put in for the song. Posting, clearing or closing the composer, taking the
    /// song out, another account or another song put in stops it.
    func findLinks(page: Bool, cover: Bool, of song: NowPlayingSong, from source: SongSource, put piece: String, at cursor: TextCursor, engine: Engine) {
        forgetLinks()
        let owner = engine.myPubkey()
        linkSearch = Task { [weak self, weak cursor] in
            let found = await Task.detached(priority: .userInitiated) { nowPlayingPostLinks(source: source, song: song) }.value
            // changing the text would end a kana conversion under way
            while cursor?.isConverting == true, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(100)) }
            guard let self, let cursor, !Task.isCancelled, !self.sending, engine.myPubkey() == owner else { return }
            let urls = [page ? found.page : nil, cover ? found.cover : nil].compactMap { $0 }
            cursor.append { nowPlayingLinksEnd(text: $0, piece: piece, urls: urls) }
            guard let missing = MissingLinks(page: page && found.page == nil, cover: cover && found.cover == nil, answered: found.answered),
                  cursor.holds(piece) else { return }
            self.missingLinks = missing
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { self.missingLinks = nil }
        }
    }

    func forgetLinks() {
        linkSearch?.cancel()
        linkSearch = nil
        if missingLinks != nil { missingLinks = nil }
    }

    /// Text to post: the typed text followed by the image URLs.
    func compose(_ text: String) -> String {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return ([t] + urls).filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// Add picked items in the order they were picked: each gets its place in
    /// the tray at once. Convert locally; submit in that same order.
    func add(_ picked: [PhotosPickerItem], engine: Engine, settings: Settings) {
        guard !sending else { return }
        for item in picked.prefix(max(0, Self.limit - items.count)) {
            let a = Attachment(preview: UIImage(systemName: Self.isVideo(item) ? "video" : "photo")!)
            a.isVideo = Self.isVideo(item)
            a.item = item
            items.append(a)
            read(a, item, engine: engine, settings: settings)
        }
    }

    /// The photo button and pasting images work with a key that can sign, up to the limit, and not while sending.
    func canAdd(as model: AppModel) -> Bool {
        model.npub != nil && model.engine.signerKind() != "readonly" && items.count < Self.limit && !sending
    }

    /// Add images from the clipboard, as if picked.
    func add(pasted: [NSItemProvider], engine: Engine, settings: Settings) {
        guard !sending else { return }
        for p in pasted.prefix(max(0, Self.limit - items.count)) {
            let a = Attachment(preview: UIImage(systemName: "photo")!)
            a.pasted = p
            items.append(a)
            read(a, p, engine: engine, settings: settings)
        }
    }

    private func read(_ a: Attachment, _ pasted: NSItemProvider, engine: Engine, settings: Settings) {
        Task { await fill(a, pasted, engine: engine, settings: settings) }
    }

    private func read(_ a: Attachment, _ item: PhotosPickerItem, engine: Engine, settings: Settings) {
        Task { await (a.isVideo ? fillVideo(a, item) : fill(a, item, engine: engine, settings: settings)) }
    }

    /// Try only this one again: read it again, or upload it again.
    func retry(_ a: Attachment, engine: Engine, settings: Settings) {
        guard a.error != nil else { return }
        uploadError = nil
        if a.ready {
            a.error = nil
            if sending { advance() } else { start(a, engine: engine, settings: settings) }
        } else if let item = a.item {
            a.error = nil
            read(a, item, engine: engine, settings: settings)
        } else if let pasted = a.pasted {
            a.error = nil
            read(a, pasted, engine: engine, settings: settings)
        }
        objectWillChange.send()
    }

    /// Replace the tray with one photo from `PhotoPicker` (nil data: it could not be read).
    func replace(with raw: Data?, type: UTType?, engine: Engine, settings: Settings) {
        guard !sending else { return }
        clear()
        let a = Attachment(preview: UIImage(systemName: "photo")!)
        items.append(a)
        guard let raw else { unreadable(a, L("読み込めませんでした")); return }
        Task { await prepare(a, raw: raw, type: type, engine: engine, settings: settings, forPost: false) }
    }

    nonisolated static func isVideo(_ item: PhotosPickerItem) -> Bool {
        item.supportedContentTypes.contains { $0.conforms(to: .movie) || $0.conforms(to: .video) }
    }

    private func unreadable(_ a: Attachment, _ why: String) {
        a.status = nil
        a.error = why
        if holds(a) { uploadError = why }
        objectWillChange.send()
    }

    private func holds(_ a: Attachment) -> Bool { items.contains { $0 === a } }

    private func fill(_ a: Attachment, _ item: PhotosPickerItem, engine: Engine, settings: Settings) async {
        await Self.reading.wait()
        defer { Task { await Self.reading.signal() } }
        guard holds(a) else { return }   // taken out while waiting
        guard let raw = try? await item.loadTransferable(type: Data.self) else { unreadable(a, L("読み込めませんでした")); return }
        await prepare(a, raw: raw, type: item.supportedContentTypes.first, engine: engine, settings: settings, forPost: true)
    }

    /// The bytes as copied: a GIF keeps moving, HEIC and transparent PNG stay what they are.
    private func fill(_ a: Attachment, _ pasted: NSItemProvider, engine: Engine, settings: Settings) async {
        await Self.reading.wait()
        defer { Task { await Self.reading.signal() } }
        guard holds(a) else { return }   // taken out while waiting
        guard let type = PastedImages.type(among: pasted.registeredTypeIdentifiers) else { unreadable(a, L("読み込めませんでした")); return }
        let raw = await withCheckedContinuation { done in
            _ = pasted.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in done.resume(returning: data) }
        }
        guard let raw else { unreadable(a, L("読み込めませんでした")); return }
        await prepare(a, raw: raw, type: type, engine: engine, settings: settings, forPost: true)
        if a.ready { a.pasted = nil }
    }

    func prepare(_ a: Attachment, raw: Data, type: UTType?, engine: Engine, settings: Settings, forPost: Bool) async {
        await Self.decoding.wait()
        let made = await Task.detached(priority: .userInitiated) { () -> (UIImage, URL)? in
            let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            guard let thumb = Self.thumbnail(raw, px: 240), (try? raw.write(to: file)) != nil else { return nil }
            return (thumb, file)
        }.value
        await Self.decoding.signal()
        guard let (thumb, file) = made else { unreadable(a, L("読み込めませんでした")); return }
        a.photoFile = file
        a.sourceType = type
        a.editable = forPost && type?.conforms(to: .gif) != true
        a.preview = thumb
        objectWillChange.send()
        if !forPost { start(a, engine: engine, settings: settings) }
    }

    func apply(_ doc: DrawDocument, image: UIImage, to a: Attachment) {
        guard !sending else { return }
        a.edits = doc
        a.url = nil
        a.error = nil
        a.preview = image.preparingThumbnail(of: CGSize(width: 240, height: 240)) ?? image
        uploadError = nil
        objectWillChange.send()
    }

    private func upload(_ a: Attachment, engine: Engine, settings: Settings) async throws {
        let photo = a.photoFile, video = a.videoFile
        let type = a.sourceType, markup = a.edits?.markup
        let level = Compression(rawValue: settings.imageCompression) ?? .medium
        let server = a.isVideo ? settings.animServer : settings.blossomServer
        let data: Data, mime: String
        if let video {
            (data, mime) = (try Data(contentsOf: video, options: .mappedIfSafe), "video/mp4")
        } else {
            await Self.decoding.wait()
            let made = await Task.detached(priority: .userInitiated) {
                photo.flatMap { try? Data(contentsOf: $0, options: .mappedIfSafe) }
                    .flatMap { ImageCompressor.compress($0, type: type, level: level, markup: markup) }
            }.value
            await Self.decoding.signal()
            guard let made else {
                throw NSError(domain: "nosnya", code: 1, userInfo: [NSLocalizedDescriptionKey: L("画像を変換できませんでした")])
            }
            (data, mime) = made
        }
        let url = try await Task.detached(priority: .userInitiated) { try engine.uploadMedia(data: data, mime: mime, server: server).url }.value
        a.status = L("確認中")
        _ = await ImageLoader.waitUntilServed(url)
        a.url = url
        if let video { try? FileManager.default.removeItem(at: video); a.videoFile = nil }
    }

    /// Upload one; a failure stays with it and leaves the others alone.
    private func start(_ a: Attachment, engine: Engine, settings: Settings) {
        a.status = L("アップロード中")
        objectWillChange.send()
        Task {
            do { try await upload(a, engine: engine, settings: settings) } catch {
                a.error = error.message
                if holds(a) { uploadError = error.message }
            }
            a.status = nil
            objectWillChange.send()
            advance()
        }
    }

    /// Upload everything, then post. Never publish a partial URL list: when one
    /// fails the others still finish, and nothing is posted.
    func submit(engine: Engine, settings: Settings, post: @escaping () -> Void) {
        guard !uploading, !hasFailed else { return }
        forgetLinks()
        sending = true
        uploadError = nil
        for a in items { a.error = nil }
        job = (engine.myPubkey(), engine, settings, post)
        Task { advance() }
    }

    /// The next step of the submission: start waiting uploads, or finish.
    private func advance() {
        guard let job else { return }
        guard job.owner == job.engine.myPubkey() else {
            self.job = nil; sending = false; uploadError = CancellationError().message
            return
        }
        let running = items.filter { $0.status != nil }.count
        let waiting = items.filter { $0.url == nil && $0.error == nil && $0.status == nil }
        for a in waiting.prefix(max(0, Self.uploads - running)) { start(a, engine: job.engine, settings: job.settings) }
        guard running == 0, waiting.isEmpty else { return }
        self.job = nil
        if items.allSatisfy({ $0.url?.isEmpty == false }) { job.post() }
        sending = false
    }

    /// Videos: copy out of the library, make them light (H.264 MP4, ≤ 720p),
    /// then wait for explicit submission, just like stills.
    private func fillVideo(_ a: Attachment, _ item: PhotosPickerItem) async {
        a.status = L("読み込み中")
        objectWillChange.send()
        await Self.videos.wait()
        defer { Task { await Self.videos.signal() } }
        guard holds(a) else { return }   // taken out while waiting
        do {
            guard let movie = try await item.loadTransferable(type: PickedMovie.self) else { throw NSError(domain: "nosnya", code: 5, userInfo: [NSLocalizedDescriptionKey: L("動画を読み込めませんでした")]) }
            defer { try? FileManager.default.removeItem(at: movie.url) }
            a.status = L("軽くしています")
            objectWillChange.send()
            let r = try await VideoCompressor.compress(movie.url)
            if let p = r.poster { a.preview = p }
            a.seconds = r.seconds
            a.videoFile = r.file
            a.status = nil
        } catch { unreadable(a, error.message) }
        objectWillChange.send()
    }

    /// UI test hook: add a local image as if it were picked and uploaded.
    func addTest(path: String) {
        guard let d = FileManager.default.contents(atPath: path), let t = Self.thumbnail(d, px: 240) else { return }
        let a = Attachment(preview: t)
        a.url = "https://share.yabu.me/test.jpg"
        items.append(a)
        let b = Attachment(preview: t)   // one still uploading
        items.append(b)
    }

    /// UI test hook: attach a local photo as if picked for a post (kept local until sent).
    func addTestPhoto(path: String, engine: Engine, settings: Settings) {
        guard let d = FileManager.default.contents(atPath: path) else { return }
        let a = Attachment(preview: UIImage(systemName: "photo")!)
        items.append(a)
        Task { await prepare(a, raw: d, type: UTType(filenameExtension: (path as NSString).pathExtension), engine: engine, settings: settings, forPost: true) }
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
        PhotosPicker(selection: $picked, maxSelectionCount: max(1, AttachmentTray.limit - tray.items.count), selectionBehavior: .ordered,
                     matching: .any(of: [.images, .videos]), photoLibrary: .shared()) {
            Image(systemName: "photo").font(.system(size: 18))
                .frame(width: 38, height: 38)
                .background(Circle().fill(Color(.tertiarySystemFill)))
        }
        .disabled(!tray.canAdd(as: model))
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
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var viewing: Attachment?
    @State private var editing: Editing?

    /// a photo in the editor, decoded for as long as the editor is open
    private struct Editing: Identifiable {
        let a: Attachment
        let photo: CGImage
        var id: UUID { a.id }
    }

    private func edit(_ a: Attachment) {
        Task { if let photo = await a.photo(), !tray.sending { editing = Editing(a: a, photo: photo) } }
    }

    var body: some View {
        if !tray.items.isEmpty {
            ScrollViewReader { scroll in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 10) {
                        ForEach(tray.items) { a in
                            AttachmentThumb(a: a, sending: tray.sending, onEdit: { edit(a) },
                                            onTap: { if a.error != nil { tray.retry(a, engine: model.engine, settings: settings) } else { viewing = a } },
                                            onRemove: { withAnimation { tray.remove(a) } })
                        }
                    }
                    .padding(.horizontal, 14).padding(.top, 8)
                }
                // the composer is disabled while sending, but a photo can still be taken out
                .environment(\.isEnabled, true)
                // while sending, follow the one being uploaded
                .onChange(of: tray.sending ? tray.items.first { $0.status != nil }?.id : nil) { _, id in
                    if let id { withAnimation { scroll.scrollTo(id) } }
                }
                // after sending, show the one that failed
                .onChange(of: tray.sending) { _, sending in
                    if !sending, let a = tray.items.first(where: { $0.error != nil }) { withAnimation { scroll.scrollTo(a.id) } }
                }
            }
            // the edits stay, the decoded photo goes
            .fullScreenCover(item: $editing, onDismiss: { for a in tray.items { a.edits?.photo = nil } }) { e in
                PhotoEditor(photo: e.photo, previous: e.a.edits) { tray.apply($0, image: $1, to: e.a) }
            }
            .fullScreenCover(item: $viewing) { a in AttachmentViewer(a: a) }
            .onAppear {
                // UI test hook
                if UserDefaults.standard.bool(forKey: "testAttachOpen"), viewing == nil { viewing = tray.items.first }
            }
            if let error = tray.uploadError { Text(error).font(.caption).foregroundStyle(.red).lineLimit(2) }
        }
        if let missing = tray.missingLinks {
            Text(missing.text)
                .font(.caption).foregroundStyle(.secondary).padding(.horizontal, 14)
        }
    }
}

private struct AttachmentThumb: View {
    @ObservedObject var a: Attachment
    let sending: Bool
    let onEdit: () -> Void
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
                            .overlay(Image(systemName: "arrow.clockwise").font(.system(size: 22, weight: .bold)).foregroundStyle(.yellow))
                            .accessibilityElement().accessibilityLabel("やり直す").accessibilityAddTraits(.isButton)
                    } else if sending, a.url == nil {
                        // waiting for its turn
                        RoundedRectangle(cornerRadius: 10).fill(.black.opacity(0.45))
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
                .overlay(alignment: .bottomTrailing) {
                    if a.url != nil {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 18))
                            .symbolRenderingMode(.palette).foregroundStyle(.white, Theme.ok).padding(4)
                    }
                }
                .onTapGesture(perform: onTap)
                .overlay(alignment: .bottomLeading) {
                    if a.editable, !sending, a.error == nil, a.status == nil {
                        Button(action: onEdit) {
                            Image(systemName: "pencil").foregroundStyle(.white).frame(width: 34, height: 34)
                                .background(.black.opacity(0.65), in: Circle()).padding(4)
                        }.accessibilityLabel("編集")
                    }
                }
            Button(action: onRemove) {
                Image(systemName: "xmark.circle.fill").font(.system(size: 20))
                    .symbolRenderingMode(.palette).foregroundStyle(.white, .black.opacity(0.7))
            }
            .offset(x: 6, y: -6)
            .accessibilityLabel("外す")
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
            if a.isVideo, let url = a.videoFile ?? a.url.flatMap({ URL(string: $0) }) {
                // Play the local conversion before submission.
                VideoPlayer(player: AVPlayer(url: url)).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Image(uiImage: full ?? a.preview).resizable().scaledToFit()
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
            guard !a.isVideo else { return }
            full = await a.opened()
            if full == nil, let u = a.url {
                full = await ImageLoader.shared.image(u, px: 2048, opened: true)
                if let sharp = await ImageLoader.shared.openedSVG(u, px: 2048), !Task.isCancelled { full = sharp }
            }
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
