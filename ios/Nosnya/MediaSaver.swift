import ImageIO
import Photos
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Saves pictures and videos opened full screen to the Photos app, as the very
/// file the server sent. Only what Photos cannot hold is changed: pictures to
/// PNG / JPEG; videos go to the share sheet instead (Save to Files).
/// A save belongs to its URL, not to a screen: it goes on when the viewer closes.
@MainActor
final class MediaSaver: ObservableObject {
    static let shared = MediaSaver()

    enum State: Equatable {
        /// 0...1, nil when the size is not known or the download is over
        case saving(Double?)
        case saved
        case failed
        /// adding to Photos is not allowed
        case denied
    }
    @Published private(set) var states: [String: State] = [:]

    private init() {
        // left over when the app ended during a save
        try? FileManager.default.removeItem(at: Self.folder)
    }

    func save(_ url: String) {
        if case .saving = states[url] { return }
        states[url] = .saving(nil)
        Task {
            let end = await run(url)
            states[url] = end
            guard let end else { return }
            let (text, seconds) = switch end {
            case .denied: (L("写真への追加が許可されていません"), 8.0)
            case .failed: (L("保存できませんでした"), 4.0)
            default: (L("保存しました"), 1.5)
            }
            UIAccessibility.post(notification: .announcement, argument: text)
            try? await Task.sleep(for: .seconds(seconds))
            if states[url] == end { states[url] = nil }
        }
    }

    /// nil: the share sheet was closed without saving
    private func run(_ url: String) async -> State? {
        guard await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized else { return .denied }
        let folder = Self.folder.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        do {
            let media = try await Self.fetch(url, into: folder) { part in
                Task { @MainActor in
                    if case .saving = self.states[url] { self.states[url] = .saving(part) }
                }
            }
            states[url] = .saving(nil)
            if try await Self.addToPhotos(media) { return .saved }
            return try await share(media.file) ? .saved : nil
        } catch {
            return .failed
        }
    }

    // MARK: Getting the file

    private struct Media {
        let file: URL
        let kind: MediaKind
    }
    private struct Failure: Error {}

    nonisolated private static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("saving")
    nonisolated private static let session = URLSession(configuration: ImageLoader.network)

    nonisolated private static func fetch(_ url: String, into folder: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> Media {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let raw = folder.appendingPathComponent("download")
        let type: String?
        if url.hasPrefix("data:") {
            guard let data = ImageLoader.dataURL(url) else { throw Failure() }
            try data.write(to: raw)
            type = String(url.dropFirst(5).prefix { $0 != ";" && $0 != "," })
        } else {
            type = try await download(url, to: raw, progress: progress).mimeType
        }
        let reader = try FileHandle(forReadingFrom: raw)
        let head = try reader.read(upToCount: 1024) ?? Data()
        try reader.close()
        guard let kind = MediaKind(head: head, contentType: type) else { throw Failure() }
        let ext = kind.fileExtension ?? type.flatMap { UTType(mimeType: $0)?.preferredFilenameExtension } ?? (kind.isVideo ? "video" : "image")
        let file = folder.appendingPathComponent(MediaFileName.base(url: url) + "." + ext)
        try FileManager.default.moveItem(at: raw, to: file)
        return Media(file: file, kind: kind)
    }

    /// Asks again for a file that is not there yet, as `ImageLoader` does.
    nonisolated private static func download(_ url: String, to file: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> HTTPURLResponse {
        guard let u = URL(string: url), u.scheme == "https" || u.scheme == "http" else { throw Failure() }
        for wait in [0, 1, 2, 4, 8] {
            if wait > 0 { try await Task.sleep(for: .seconds(wait)) }
            let response = try await FileDownload(to: file, progress: progress).run(u, session)
            if ImageLoader.isMissing(response) { continue }
            guard (200..<300).contains(response.statusCode) else { throw Failure() }
            return response
        }
        throw Failure()
    }

    // MARK: Photos

    /// false: a video that Photos cannot hold
    nonisolated private static func addToPhotos(_ media: Media) async throws -> Bool {
        if media.kind == .svg {
            try await add(drawnSVG(media.file), video: false)
            return true
        }
        do {
            try await add(media.file, video: media.kind.isVideo)
        } catch let e as PHPhotosError where e.code == .notEnoughSpace || e.code == .accessUserDenied || e.code == .accessRestricted {
            throw e
        } catch {
            if media.kind.isVideo { return false }
            try await add(converted(media.file), video: false)
        }
        return true
    }

    nonisolated private static func add(_ file: URL, video: Bool) async throws {
        try await PHPhotoLibrary.shared().performChanges {
            let options = PHAssetResourceCreationOptions()
            options.originalFilename = file.lastPathComponent
            // no second copy of a large video
            options.shouldMoveFile = true
            PHAssetCreationRequest.forAsset().addResource(with: video ? .video : .photo, fileURL: file, options: options)
        }
    }

    nonisolated private static func drawnSVG(_ file: URL) throws -> URL {
        let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        // the core draws no larger file
        guard size <= 2 * 1024 * 1024,
              let png = OpenedSvg().render(svg: try Data(contentsOf: file), maxPx: 2048).flatMap(ImageLoader.picture)?.pngData() else { throw Failure() }
        let out = file.deletingPathExtension().appendingPathExtension("png")
        try png.write(to: out)
        return out
    }

    /// In full size, with its orientation and colours: PNG when it has transparent parts, else JPEG.
    nonisolated private static func converted(_ file: URL) throws -> URL {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary),
              let p = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = p[kCGImagePropertyPixelWidth] as? Int, let h = p[kCGImagePropertyPixelHeight] as? Int,
              // the whole picture is in memory at once
              w > 0, h > 0, w <= 100_000_000 / h else { throw Failure() }
        let type: UTType = p[kCGImagePropertyHasAlpha] as? Bool == true ? .png : .jpeg
        let out = file.deletingPathExtension().appendingPathExtension(type == .png ? "png" : "jpg")
        guard let to = CGImageDestinationCreateWithURL(out as CFURL, type.identifier as CFString, 1, nil) else { throw Failure() }
        CGImageDestinationAddImageFromSource(to, source, 0, [kCGImageDestinationLossyCompressionQuality: 0.95] as CFDictionary)
        guard CGImageDestinationFinalize(to) else { throw Failure() }
        return out
    }

    /// Whether the user saved or sent the file; it is needed until the sheet is gone.
    private func share(_ file: URL) async throws -> Bool {
        guard let top = PhotoPicker.topViewController() else { throw Failure() }
        return await withCheckedContinuation { c in
            let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
            sheet.completionWithItemsHandler = { _, completed, _, _ in c.resume(returning: completed) }
            top.present(sheet, animated: true)
        }
    }
}

/// One download, written to a file as it arrives. Fails when it is cut off,
/// too large or there is no room for it.
private final class FileDownload: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private static let maxBytes: Int64 = 1 << 30

    // after `run`, used on the session's (serial) queue only
    private let file: URL
    private let progress: @Sendable (Double) -> Void
    private var out: FileHandle?
    private var received: Int64 = 0
    private var shown = 0.0
    private var failure: Error?
    private var done: CheckedContinuation<HTTPURLResponse, Error>?

    init(to file: URL, progress: @escaping @Sendable (Double) -> Void) {
        self.file = file
        self.progress = progress
    }

    /// The body is in the file only when the status is 2xx.
    func run(_ url: URL, _ session: URLSession) async throws -> HTTPURLResponse {
        try Data().write(to: file)
        out = try FileHandle(forWritingTo: file)
        return try await withCheckedThrowingContinuation { c in
            done = c
            let task = session.dataTask(with: url)
            task.delegate = self
            task.resume()
        }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse) async -> URLSession.ResponseDisposition {
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode), !ImageLoader.isMissing(http) else { return .cancel }
        if http.expectedContentLength > Self.maxBytes { failure = URLError(.dataLengthExceedsMaximum); return .cancel }
        return .allow
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard failure == nil else { return }
        received += Int64(data.count)
        do {
            guard received <= Self.maxBytes else { throw URLError(.dataLengthExceedsMaximum) }
            try out?.write(contentsOf: data)
        } catch {
            failure = error
            dataTask.cancel()
            return
        }
        let whole = dataTask.countOfBytesExpectedToReceive
        guard whole > 0 else { return }
        let part = min(1, Double(dataTask.countOfBytesReceived) / Double(whole))
        if part - shown >= 0.01 { shown = part; progress(part) }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        try? out?.close()
        let http = task.response as? HTTPURLResponse
        if let failure {
            done?.resume(throwing: failure)
        } else if let http, !(200..<300).contains(http.statusCode) || ImageLoader.isMissing(http) {
            done?.resume(returning: http)
        } else if let error {
            done?.resume(throwing: error)
        } else if let http, http.value(forHTTPHeaderField: "Content-Encoding") != nil || http.expectedContentLength < 0 || received == http.expectedContentLength {
            done?.resume(returning: http)
        } else {
            done?.resume(throwing: URLError(.networkConnectionLost))
        }
        done = nil
    }
}

/// The round buttons at the top of the full-screen viewer.
struct GalleryButtonFace<Icon: View>: View {
    @ViewBuilder let icon: Icon
    var body: some View {
        icon.font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
            .frame(width: 40, height: 40)
            // the dark layer shows on bright pictures only
            .background(Circle().fill(.white.opacity(0.18))).background(Circle().fill(.black.opacity(0.55)))
    }
}

/// Saves `url`; shows how its save is going in the same place.
struct SaveMediaButton: View {
    let url: String
    @ObservedObject private var saver = MediaSaver.shared

    var body: some View {
        Button { saver.save(url) } label: {
            GalleryButtonFace {
                switch saver.states[url] {
                case .saving(let part?):
                    Circle().stroke(.white.opacity(0.3), lineWidth: 3)
                        .overlay { Circle().trim(from: 0, to: part).stroke(.white, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-90)) }
                        .frame(width: 20, height: 20)
                case .saving(nil): ProgressView().tint(.white)
                case .saved: Image(systemName: "checkmark")
                default: Image(systemName: "square.and.arrow.down")
                }
            }
        }
        .accessibilityLabel("保存")
        .accessibilityValue(value)
    }

    private var value: String {
        switch saver.states[url] {
        case .saving: return L("保存中")
        case .saved: return L("保存しました")
        default: return ""
        }
    }
}

/// Why `url` could not be saved, for a few seconds.
struct SaveMediaMessage: View {
    let url: String
    @ObservedObject private var saver = MediaSaver.shared
    @Environment(\.openURL) private var openURL

    var body: some View {
        let state = saver.states[url]
        if state == .failed || state == .denied {
            HStack(spacing: 12) {
                Text(state == .denied ? L("写真への追加が許可されていません") : L("保存できませんでした"))
                if state == .denied {
                    Button("設定を開く") { if let u = URL(string: UIApplication.openSettingsURLString) { openURL(u) } }.bold()
                }
            }
            .font(.footnote).foregroundStyle(.white)
            .padding(.horizontal, 14).padding(.vertical, 10)
            .background(RoundedRectangle(cornerRadius: 12).fill(.black.opacity(0.75)))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(.white.opacity(0.35), lineWidth: 0.5))
        }
    }
}
