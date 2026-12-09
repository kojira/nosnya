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
        case .low: return "低画質（長辺 1024px・軽い）"
        case .medium: return "標準（長辺 1600px）"
        case .high: return "高画質（長辺 2560px）"
        case .original: return "元の大きさ（JPEG 再圧縮のみ）"
        }
    }
    var maxPixel: Int? { [1024, 1600, 2560, nil][rawValue] }
    var quality: CGFloat { [0.6, 0.75, 0.85, 0.9][rawValue] }
}

enum ImageCompressor {
    /// Returns JPEG data (GIFs are passed through to keep animation).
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
        let out = NSMutableData()
        guard let dst = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        // no metadata is copied: GPS and other EXIF are dropped
        CGImageDestinationAddImage(dst, cg, [kCGImageDestinationLossyCompressionQuality: level.quality] as CFDictionary)
        guard CGImageDestinationFinalize(dst) else { return nil }
        return (out as Data, "image/jpeg")
    }
}

/// 📎 button for composers: pick a photo, compress, upload to Blossom, and
/// hand back the URL to put in the text.
struct AttachButton: View {
    let onUploaded: (String) -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var item: PhotosPickerItem?
    @State private var uploading = false
    @State private var error: String?

    var body: some View {
        VStack(spacing: 2) {
            PhotosPicker(selection: $item, matching: .images, photoLibrary: .shared()) {
                ZStack {
                    if uploading { ProgressView() } else { Image(systemName: "photo").font(.system(size: 18)) }
                }
                .frame(width: 38, height: 38)
                .background(Circle().fill(Color(.tertiarySystemFill)))
            }
            .disabled(uploading || model.npub == nil || model.engine.signerKind() == "readonly")
        }
        .onChange(of: item) { _, it in
            guard let it else { return }
            item = nil
            Task { await upload(it) }
        }
        .alert("画像を送れませんでした", isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })) {
            Button("OK") { error = nil }
        } message: { Text(error ?? "") }
    }

    private func upload(_ it: PhotosPickerItem) async {
        uploading = true
        defer { uploading = false }
        guard let raw = try? await it.loadTransferable(type: Data.self) else { error = "写真を読み込めませんでした"; return }
        let level = Compression(rawValue: settings.imageCompression) ?? .medium
        let type = it.supportedContentTypes.first
        let server = settings.blossomServer
        let engine = model.engine
        do {
            let url = try await Task.detached(priority: .userInitiated) { () throws -> String in
                guard let (data, mime) = ImageCompressor.compress(raw, type: type, level: level) else {
                    throw NSError(domain: "nosra", code: 1, userInfo: [NSLocalizedDescriptionKey: "画像を変換できませんでした"])
                }
                return try engine.uploadMedia(data: data, mime: mime, server: server).url
            }.value
            onUploaded(url)
        } catch {
            self.error = "\(error.localizedDescription)"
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
                Picker("", selection: $settings.imageCompression) {
                    ForEach(Compression.allCases) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.inline).labelsHidden()
            } header: {
                Text("画像の圧縮")
            } footer: {
                Text("送る前にこの端末で縮小して JPEG に変換します。位置情報などのメタデータは消します。GIF はそのまま送ります。")
            }
        }
        .navigationTitle("画像の投稿")
        .navigationBarTitleDisplayMode(.inline)
    }
}
