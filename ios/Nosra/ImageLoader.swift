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
        c.totalCostLimit = 30 * 1024 * 1024
        return c
    }()
    private var inflight: [String: Task<UIImage?, Never>] = [:]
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
        let file = dir.appendingPathComponent(String(key.hashValue, radix: 36, uppercase: false).replacingOccurrences(of: "-", with: "m"))
        let session = self.session
        let t = Task<UIImage?, Never>.detached(priority: .utility) {
            if let d = try? Data(contentsOf: file), let img = UIImage(data: d) { return img }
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
