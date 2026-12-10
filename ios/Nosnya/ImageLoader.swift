import CryptoKit
import ImageIO
import SwiftUI
import UIKit

/// Small image pipeline (design: no external libraries).
/// - decodes with ImageIO straight to the display size (no full-size bitmaps)
/// - memory cache capped at ~30 MB, disk cache in Caches/img
/// - one in-flight request per URL
actor ImageLoader {
    static let shared = ImageLoader()

    private let memory: NSCache<NSString, UIImage> = {
        let c = NSCache<NSString, UIImage>()
        c.totalCostLimit = 16 * 1024 * 1024
        c.countLimit = 400
        return c
    }()

    private init() {
        // drop decoded bitmaps when iOS is short on memory or we go to the background
        let purge: @Sendable (Notification) -> Void = { _ in Task { await ImageLoader.shared.purge() } }
        NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: nil, using: purge)
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil, using: purge)
    }

    func purge() { memory.removeAllObjects() }
    private var inflight: [String: Task<UIImage?, Never>] = [:]
    /// at most 6 downloads at a time (opening the emoji picker starts hundreds)
    private let gate = AsyncGate(limit: 6)
    private let dir: URL = {
        let d = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("img")
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }()
    private let session: URLSession = {
        let c = URLSessionConfiguration.default
        c.urlCache = nil            // we keep our own, smaller, downsampled cache
        c.timeoutIntervalForRequest = 15
        c.httpMaximumConnectionsPerHost = 4
        return URLSession(configuration: c)
    }()

    nonisolated func cached(_ url: String, px: Int) -> UIImage? {
        memory.object(forKey: "\(px)|\(url)" as NSString)
    }

    func image(_ url: String, px: Int) async -> UIImage? {
        let key = "\(px)|\(url)"
        if let m = memory.object(forKey: key as NSString) { return m }
        if let t = inflight[key] { return await t.value }
        // stable across launches (String.hashValue is randomized per process)
        let name = SHA256.hash(data: Data(key.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
        let file = dir.appendingPathComponent(name)
        let session = self.session
        let gate = self.gate
        let t = Task<UIImage?, Never>.detached(priority: .utility) {
            // decode straight to bitmap at the target size (UIImage(data:) decodes lazily,
            // keeping the file data and a full-size bitmap around)
            if let d = try? Data(contentsOf: file), let img = Self.downsample(d, maxPixel: px) { return img }
            await gate.wait()
            defer { Task { await gate.signal() } }
            guard let u = URL(string: url), u.scheme == "https" || u.scheme == "http",
                  let (data, resp) = try? await session.data(from: u),
                  (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false,
                  let img = Self.downsample(data, maxPixel: px) else { return nil }
            if let jpg = img.jpegData(compressionQuality: 0.85) { try? jpg.write(to: file, options: .atomic) }
            return img
        }
        inflight[key] = t
        let img = await t.value
        inflight[key] = nil
        if let img {
            let cost = Int(img.size.width * img.size.height * img.scale * img.scale * 4)
            memory.setObject(img, forKey: key as NSString, cost: cost)
        }
        return img
    }

    private static func downsample(_ data: Data, maxPixel: Int) -> UIImage? {
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixel,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        return UIImage(cgImage: cg)
    }
}

/// Remote image with a placeholder. `size` in points; decoded at screen scale.
struct RemoteImage<Placeholder: View>: View {
    let url: String?
    let size: CGFloat
    @ViewBuilder var placeholder: () -> Placeholder
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale

    var body: some View {
        let px = Int(size * scale)
        // fixed square; the image is an overlay so odd aspect ratios cannot grow the layout
        Color.clear
            .frame(width: size, height: size)
            .overlay {
                if let img = image ?? url.flatMap({ ImageLoader.shared.cached($0, px: px) }) {
                    Image(uiImage: img).resizable().scaledToFill().frame(width: size, height: size)
                } else {
                    placeholder()
                }
            }
            .clipped()
        .task(id: url) {
            guard let url, !url.isEmpty else { image = nil; return }
            image = await ImageLoader.shared.image(url, px: px)
        }
    }
}

/// Minimal async semaphore.
actor AsyncGate {
    private let limit: Int
    private var running = 0
    private var waiters: [CheckedContinuation<Void, Never>] = []

    init(limit: Int) { self.limit = limit }

    func wait() async {
        if running < limit { running += 1; return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func signal() {
        if waiters.isEmpty { running -= 1 } else { waiters.removeFirst().resume() }
    }
}
