import CryptoKit
import ImageIO
import SwiftUI
import UIKit

/// Small image pipeline (design: no external libraries).
/// - decodes with ImageIO straight to the display size (no full-size bitmaps)
/// - memory cache capped at ~30 MB, disk cache in Caches/img (at most 300 MB)
/// - one in-flight request per URL
actor ImageLoader {
    static let shared = ImageLoader()

    /// NSCache is thread-safe, so views can read it synchronously (first frame)
    nonisolated private let memory = ImageMemory()

    private init() {
        // keep the disk cache under its limit (core: over 300 MB, oldest files go down to 250 MB)
        trimDisk()
        // drop decoded bitmaps when iOS is short on memory or we go to the background
        let purge: @Sendable (Notification) -> Void = { _ in Task { await ImageLoader.shared.purge() } }
        NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: nil, using: purge)
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil, using: purge)
    }

    func purge() { memory.removeAllObjects() }

    /// Files written since the last size check.
    private var writes = 0
    private func wrote() {
        writes += 1
        if writes >= 200 { writes = 0; trimDisk() }
    }
    nonisolated private func trimDisk() {
        let path = diskDir.path
        Task.detached(priority: .background) { _ = trimImageCache(path: path) }
    }
    /// Disk cache folder, for the cache settings screen.
    nonisolated var diskPath: String { diskDir.path }
    /// Delete every picture on disk and in memory.
    func clearAll() -> UInt64 {
        memory.removeAllObjects()
        return clearCacheDir(path: diskDir.path)
    }
    private var inflight: [String: Task<UIImage?, Never>] = [:]
    /// callers still waiting per key (0 = everyone went away, e.g. scrolled past)
    private var waiting: [String: Int] = [:]
    func unwanted(_ key: String) -> Bool { (waiting[key] ?? 0) <= 0 }
    private func left(_ key: String) { waiting[key, default: 1] -= 1 }

    /// Wait for a load; a caller that goes away (row scrolled off) stops waiting
    /// at once and no longer counts, so a download nobody needs is skipped.
    private func wait(_ t: Task<UIImage?, Never>, _ key: String) async -> UIImage? {
        waiting[key, default: 0] += 1
        let box = WaitBox()
        let r: UIImage? = await withTaskCancellationHandler {
            await withCheckedContinuation { (c: CheckedContinuation<UIImage?, Never>) in
                box.set(c)
                Task { box.resume(await t.value) }
            }
        } onCancel: { box.resume(nil) }
        left(key)
        return r
    }
    /// at most 6 downloads at a time (opening the emoji picker starts hundreds)
    private let gate = AsyncGate(limit: 8)
    private static let fewAtATime = AsyncGate(limit: 2)
    private var dir: URL { diskDir }
    nonisolated private let diskDir: URL = {
        let d = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("img")
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }()
    private let session = URLSession(configuration: network)
    /// how pictures are fetched, to show them and to save them (`MediaSaver`)
    static var network: URLSessionConfiguration {
        let c = URLSessionConfiguration.default
        c.urlCache = nil            // we keep our own, smaller, downsampled cache
        c.timeoutIntervalForRequest = 15
        c.httpMaximumConnectionsPerHost = 4
        return c
    }

    /// `animated`: the key `image(_:px:animated:)` was called with
    nonisolated func cached(_ url: String, px: Int, animated: Bool = false, alpha: Bool = false, square: Bool = false) -> UIImage? {
        memory.object(forKey: "\(square ? "s" : "")\(alpha ? "t" : "")\(animated ? "a" : "")\(px)|\(Self.cacheID(url))" as NSString)
    }

    /// Memory, else the small already-resized file on disk (decoded now, on the
    /// caller's thread): for views that want a cached picture in their first frame.
    nonisolated func cachedOrDisk(_ url: String, px: Int) -> UIImage? {
        let key = "\(px)|\(Self.cacheID(url))"
        if let m = memory.object(forKey: key as NSString) { return m }
        let name = SHA256.hash(data: Data(key.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
        guard let d = try? Data(contentsOf: diskDir.appendingPathComponent(name)), d.count < 400_000,
              let img = Self.downsample(d, maxPixel: px) else { return nil }
        memory.setObject(img, forKey: key as NSString, cost: Int(img.size.width * img.size.height * img.scale * img.scale * 4))
        return img
    }

    /// A file made here (first frames of videos), on disk with the pictures.
    nonisolated func kept(_ key: String) -> Data? { try? Data(contentsOf: file(key)) }
    func keep(_ data: Data, _ key: String) {
        try? data.write(to: file(key), options: .atomic)
        wrote()
    }
    nonisolated private func file(_ key: String) -> URL {
        diskDir.appendingPathComponent(SHA256.hash(data: Data(key.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined())
    }

    /// data: URLs can be very long: they are keyed by a hash
    nonisolated static func cacheID(_ url: String) -> String {
        url.hasPrefix("data:") ? "data:" + SHA256.hash(data: Data(url.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined() : url
    }

    /// `animated`: keep every frame of a GIF / APNG / animated WebP (as an
    /// animated UIImage, shown with `AnimatedImage`). Frames are decoded small
    /// enough to stay within a memory budget per image.
    /// `opened`: the user opened it full screen. An SVG comes smaller at first;
    /// ask `openedSVG` for the sharp one afterwards.
    /// `few`: one of many pictures shown together, decoded two at a time.
    /// `alpha`: transparent parts stay transparent in the disk cache too.
    /// `square`: the middle of the picture as a square, `px` on each side.
    /// `patient`: false gives up at once on a file the server says is not there.
    func image(_ url: String, px: Int, animated: Bool = false, opened: Bool = false, few: Bool = false, alpha: Bool = false, square: Bool = false, patient: Bool = true) async -> UIImage? {
        // data: URLs can be very long: key them by a hash
        let id = Self.cacheID(url)
        let key = opened ? Self.openedKey(url, animated) : "\(square ? "s" : "")\(alpha ? "t" : "")\(animated ? "a" : "")\(px)|\(id)"
        if let m = memory.object(forKey: key as NSString) { return m }
        if let t = inflight[key] { return await wait(t, key) }
        // stable across launches (String.hashValue is randomized per process)
        let name = SHA256.hash(data: Data(key.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
        let file = dir.appendingPathComponent(name)
        let session = self.session
        let gate = self.gate
        let t = Task<UIImage?, Never>.detached(priority: .utility) {
            // decode straight to bitmap at the target size (UIImage(data:) decodes lazily,
            // keeping the file data and a full-size bitmap around)
            let decode = { (d: Data) in Self.downsample(d, maxPixel: opened && Self.isSVG(d) ? min(px, 1024) : px, animated: animated, square: square) }
            if let d = try? Data(contentsOf: file), let img = decode(d) { return img }
            // data: URLs (e.g. a base64 picture written into a profile): no download
            if url.hasPrefix("data:") {
                guard let data = Self.dataURL(url) else { return nil }
                return decode(data)
            }
            await gate.wait()
            defer { Task { await gate.signal() } }
            // the row went off screen while waiting: do not download for nobody
            if await ImageLoader.shared.unwanted(key) { return nil }
            guard let u = URL(string: url), u.scheme == "https" || u.scheme == "http" else { return nil }
            // a just-uploaded file may not be served yet (some servers answer 200 with a
            // "File not found" picture and an X-Reason header): wait and try again a few times,
            // and never keep such a picture
            var got: Data?
            for wait in [0, 1, 2, 4, 8] {
                if wait > 0 {
                    try? await Task.sleep(for: .seconds(wait))
                    if await ImageLoader.shared.unwanted(key) { return nil }
                }
                guard let (data, resp) = try? await session.data(from: u), let http = resp as? HTTPURLResponse else { continue }
                if Self.isMissing(http) {
                    if patient { continue }
                    return nil
                }
                guard (200..<300).contains(http.statusCode) else { return nil }
                got = data
                break
            }
            guard let data = got else { return nil }
            let svg = opened && Self.isSVG(data)
            // even when it cannot be drawn quickly: `openedSVG` has more time
            if svg { try? data.write(to: file, options: .atomic) }
            if few { await Self.fewAtATime.wait() }
            let made = decode(data)
            if few { await Self.fewAtATime.signal() }
            guard let img = made else { return nil }
            if svg {
                // the file itself is kept, to be drawn sharp
            } else if img.images != nil {
                // keep the original so the animation can be decoded again
                try? data.write(to: file, options: .atomic)
            } else if let jpg = alpha ? img.pngData() : img.jpegData(compressionQuality: 0.85) {
                try? jpg.write(to: file, options: .atomic)
            }
            await ImageLoader.shared.wrote()
            return img
        }
        inflight[key] = t
        // one place finishes every load: clears it and caches the image, whether
        // or not anyone is still waiting (a skipped load can be asked again later)
        Task { let img = await t.value; self.finish(key, t, img) }
        return await wait(t, key)
    }

    private static func openedKey(_ url: String, _ animated: Bool) -> String { "opened\(animated ? "a" : "")|\(cacheID(url))" }
    /// one opened picture is drawn at a time, away from the threads lists load on
    private static let openedQueue = DispatchQueue(label: "opened-svg", qos: .userInitiated)

    /// The sharp picture of an SVG the user opened full screen, after
    /// `image(_:px:animated:opened:)` got the file. May take seconds; stops when
    /// the task is cancelled. nil when it is not an SVG.
    nonisolated func openedSVG(_ url: String, px: Int, animated: Bool = false) async -> UIImage? {
        let name = SHA256.hash(data: Data(Self.openedKey(url, animated).utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
        let file = diskDir.appendingPathComponent(name)
        let drawing = OpenedSvg()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { c in
                Self.openedQueue.async {
                    guard let data = url.hasPrefix("data:") ? Self.dataURL(url) : try? Data(contentsOf: file), Self.isSVG(data) else {
                        return c.resume(returning: nil)
                    }
                    // ready for the screen, so that showing it does not hold up a gesture
                    c.resume(returning: drawing.render(svg: data, maxPx: UInt32(px)).flatMap(Self.picture)?.preparingForDisplay())
                }
            }
        } onCancel: { drawing.cancel() }
    }

    private func finish(_ key: String, _ t: Task<UIImage?, Never>, _ img: UIImage?) {
        if inflight[key] == t { inflight[key] = nil }
        guard let img else { return }
        let frames = max(1, img.images?.count ?? 1)
        memory.setObject(img, forKey: key as NSString, cost: Int(img.size.width * img.size.height * img.scale * img.scale * 4) * frames)
    }

    /// The server says the file is not there (yet): 404, or a placeholder picture
    /// sent with status 200 and an `X-Reason` such as "File not found" (nostrcheck).
    nonisolated static func isMissing(_ r: HTTPURLResponse) -> Bool {
        if r.statusCode == 404 || r.statusCode == 410 { return true }
        let reason = (r.value(forHTTPHeaderField: "X-Reason") ?? "").lowercased()
        return reason.contains("not found") || reason.contains("not exist") || reason.contains("missing")
    }

    /// Wait until a just-uploaded file is really served (not a "not found" placeholder).
    /// Gives up after about `seconds`; returns whether it is there.
    nonisolated static func waitUntilServed(_ url: String, seconds: Double = 20) async -> Bool {
        guard let u = URL(string: url) else { return false }
        var req = URLRequest(url: u)
        req.httpMethod = "HEAD"
        req.cachePolicy = .reloadIgnoringLocalCacheData
        let start = Date()
        var delay = 0.5
        while Date().timeIntervalSince(start) < seconds {
            if let (_, resp) = try? await URLSession.shared.data(for: req), let http = resp as? HTTPURLResponse,
               (200..<300).contains(http.statusCode), !isMissing(http) {
                return true
            }
            try? await Task.sleep(for: .seconds(delay))
            delay = min(delay * 2, 4)
        }
        return false
    }

    /// bytes of a `data:[<mime>][;base64],<data>` URL (at most 8 MB)
    static func dataURL(_ s: String) -> Data? {
        guard s.count < 12_000_000, let comma = s.firstIndex(of: ",") else { return nil }
        let head = s[s.index(s.startIndex, offsetBy: 5)..<comma]
        let body = String(s[s.index(after: comma)...])
        if head.hasSuffix(";base64") {
            // some writers wrap or space the base64
            let clean = body.filter { !$0.isWhitespace }
            return Data(base64Encoded: clean, options: .ignoreUnknownCharacters)
        }
        return body.removingPercentEncoding?.data(using: .utf8)
    }

    /// SVG (ImageIO cannot read it): rendered in Rust (resvg), nothing external loaded
    private static func svg(_ data: Data, maxPixel: Int) -> UIImage? {
        guard isSVG(data) else { return nil }
        return renderSvg(svg: data, maxPx: UInt32(maxPixel)).flatMap(picture)
    }

    private static func isSVG(_ data: Data) -> Bool {
        let head = String(decoding: data.prefix(1024), as: UTF8.self).lowercased()
        // a photo may have XML in its metadata
        guard head.first(where: { !$0.isWhitespace && $0 != "\u{FEFF}" }) == "<" else { return false }
        return head.contains("<svg") || head.contains("<?xml")
    }

    static func picture(_ r: Rgba) -> UIImage? {
        let w = Int(r.width), h = Int(r.height)
        guard let provider = CGDataProvider(data: r.pixels as CFData),
              let cg = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
                               space: CGColorSpace(name: CGColorSpace.sRGB)!,
                               bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                               provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent) else { return nil }
        return UIImage(cgImage: cg)
    }

    /// A file at hand, moving if it moves.
    nonisolated static func picture(_ data: Data, maxPixel: Int) -> UIImage? { downsample(data, maxPixel: maxPixel, animated: true) }

    private static func downsample(_ data: Data, maxPixel: Int, animated: Bool = false, square: Bool = false) -> UIImage? {
        if square { return autoreleasepool { middle(data, px: maxPixel) } }
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              CGImageSourceGetCount(src) > 0 else { return svg(data, maxPixel: maxPixel) }
        let count = CGImageSourceGetCount(src)
        if animated && count > 1 && data.count < 30 * 1024 * 1024, let a = animation(src, count: count, maxPixel: maxPixel) { return a }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixel,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return svg(data, maxPixel: maxPixel) }
        return UIImage(cgImage: cg)
    }

    /// The middle square of a picture. Its short side is decoded to `px`, so that a
    /// long picture is sharp too; what is cut off does not stay in memory.
    static func middle(_ data: Data, px: Int) -> UIImage? {
        var longSide = px
        if let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
           let p = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
           let w = p[kCGImagePropertyPixelWidth] as? Double, let h = p[kCGImagePropertyPixelHeight] as? Double, min(w, h) > 0 {
            // an extremely long one is not worth the memory
            longSide = Int((Double(px) * min(4, max(w, h) / min(w, h))).rounded(.up))
        }
        guard let whole = downsample(data, maxPixel: longSide), let cg = whole.cgImage else { return nil }
        if cg.width == cg.height { return whole }
        let side = min(px, cg.width, cg.height)
        let scale = CGFloat(side) / CGFloat(min(cg.width, cg.height))
        let size = CGSize(width: CGFloat(cg.width) * scale, height: CGFloat(cg.height) * scale)
        guard let context = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return whole }
        context.interpolationQuality = .high
        context.draw(cg, in: CGRect(x: (CGFloat(side) - size.width) / 2, y: (CGFloat(side) - size.height) / 2, width: size.width, height: size.height))
        return context.makeImage().map { UIImage(cgImage: $0) }
    }

    /// Frames of an animated image, at most 90 (skipping evenly) and about
    /// 12 MB of bitmaps in total (smaller frames for long animations).
    private static func animation(_ src: CGImageSource, count: Int, maxPixel: Int) -> UIImage? {
        let budget = maxPixel >= 1024 ? 24_000_000 : 12_000_000
        let maxFrames = 90
        let stride = max(1, Int((Double(count) / Double(maxFrames)).rounded(.up)))
        let used = (count + stride - 1) / stride
        let side = min(maxPixel, Int((Double(budget) / 4 / Double(used)).squareRoot()))
        guard side >= 48 else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        var frames: [UIImage] = []
        var total = 0.0
        for i in Swift.stride(from: 0, to: count, by: stride) {
            guard let cg = CGImageSourceCreateThumbnailAtIndex(src, i, opts as CFDictionary) else { continue }
            frames.append(UIImage(cgImage: cg))
            for j in i..<min(count, i + stride) { total += delay(src, j) }
        }
        guard frames.count > 1 else { return frames.first }
        return UIImage.animatedImage(with: frames, duration: total)
    }

    /// frame delay in seconds; very short delays play at 0.1 s like browsers do
    private static func delay(_ src: CGImageSource, _ i: Int) -> Double {
        let p = CGImageSourceCopyPropertiesAtIndex(src, i, nil) as? [CFString: Any] ?? [:]
        let dicts = [kCGImagePropertyGIFDictionary, kCGImagePropertyPNGDictionary, kCGImagePropertyWebPDictionary, kCGImagePropertyHEICSDictionary]
        for k in dicts {
            guard let d = p[k] as? [CFString: Any] else { continue }
            let v = (d[kCGImagePropertyGIFUnclampedDelayTime] ?? d[kCGImagePropertyAPNGUnclampedDelayTime] ?? d[kCGImagePropertyWebPUnclampedDelayTime]
                     ?? d[kCGImagePropertyHEICSUnclampedDelayTime] ?? d[kCGImagePropertyGIFDelayTime] ?? d[kCGImagePropertyAPNGDelayTime]
                     ?? d[kCGImagePropertyWebPDelayTime] ?? d[kCGImagePropertyHEICSDelayTime]) as? Double
            if let v { return v < 0.011 ? 0.1 : v }
        }
        return 0.1
    }
}

/// Shows a still or animated UIImage (SwiftUI's Image only shows one frame).
/// Plays while on screen; UIImageView stops by itself when off screen.
struct AnimatedImage: UIViewRepresentable {
    let image: UIImage
    var contentMode: UIView.ContentMode = .scaleAspectFit
    func makeUIView(context: Context) -> UIImageView {
        let v = UIImageView()
        v.contentMode = contentMode
        v.clipsToBounds = true
        v.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        v.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        v.setContentHuggingPriority(.defaultLow, for: .horizontal)
        v.setContentHuggingPriority(.defaultLow, for: .vertical)
        return v
    }
    func updateUIView(_ v: UIImageView, context: Context) {
        if v.image !== image { v.image = image }
        if image.images != nil && UIAccessibility.isReduceMotionEnabled { v.stopAnimating() } else if image.images != nil { v.startAnimating() }
    }
}

/// Remote image with a placeholder. `size` in points; decoded at screen scale.
struct RemoteImage<Placeholder: View>: View {
    let url: String?
    let size: CGFloat
    /// show all of the picture instead of filling the square
    var whole = false
    /// keep transparent parts (see `ImageLoader.image`)
    var alpha = false
    @ViewBuilder var placeholder: () -> Placeholder
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale

    var body: some View {
        let px = Int(size * scale)
        // fixed square; the image is an overlay so odd aspect ratios cannot grow the layout
        Color.clear
            .frame(width: size, height: size)
            .overlay {
                if let img = image ?? url.flatMap({ ImageLoader.shared.cached($0, px: px, alpha: alpha) }) {
                    Image(uiImage: img).resizable().aspectRatio(contentMode: whole ? .fit : .fill).frame(width: size, height: size)
                } else {
                    placeholder()
                }
            }
            .clipped()
            .contentShape(Rectangle()) // no taps on the clipped parts
        .task(id: url) {
            guard let url, !url.isEmpty else { image = nil; return }
            image = await ImageLoader.shared.image(url, px: px, alpha: alpha)
        }
    }
}

/// Minimal async semaphore.
/// The decoded-image memory cache. NSCache does its own locking (Apple
/// documents it as thread-safe), so this wrapper can be shared across threads.
final class ImageMemory: @unchecked Sendable {
    private let cache: NSCache<NSString, UIImage> = {
        let c = NSCache<NSString, UIImage>()
        c.totalCostLimit = 16 * 1024 * 1024
        c.countLimit = 400
        return c
    }()
    func object(forKey k: NSString) -> UIImage? { cache.object(forKey: k) }
    func setObject(_ v: UIImage, forKey k: NSString, cost: Int) { cache.setObject(v, forKey: k, cost: cost) }
    func removeAllObjects() { cache.removeAllObjects() }
}

/// Resumes a continuation once (from the result or from cancellation).
final class WaitBox: @unchecked Sendable {
    private let lock = NSLock()
    private var c: CheckedContinuation<UIImage?, Never>?
    private var done = false
    private var early: UIImage??
    func set(_ c: CheckedContinuation<UIImage?, Never>) {
        lock.lock()
        if let e = early { lock.unlock(); c.resume(returning: e); return }
        self.c = c
        lock.unlock()
    }
    func resume(_ v: UIImage?) {
        lock.lock()
        guard !done else { lock.unlock(); return }
        done = true
        if let c { self.c = nil; lock.unlock(); c.resume(returning: v) } else { early = .some(v); lock.unlock() }
    }
}

/// Newest waiter goes first: while scrolling, the rows on screen now are
/// loaded before rows already scrolled past.
actor AsyncGate {
    private let limit: Int
    private let newestFirst: Bool
    private var running = 0
    private var waiters: [CheckedContinuation<Void, Never>] = []

    init(limit: Int, newestFirst: Bool = true) { self.limit = limit; self.newestFirst = newestFirst }

    func wait() async {
        if running < limit { running += 1; return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func signal() {
        if waiters.isEmpty { running -= 1 } else { (newestFirst ? waiters.removeLast() : waiters.removeFirst()).resume() }
    }
}
