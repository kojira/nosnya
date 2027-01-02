import AVFoundation
import AVKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Playing videos in the timeline

/// A video link in a post. Shows a still frame with ▶; tap plays it inline
/// (muted at first, like most apps), and the corner button goes full screen.
/// MP4 / MOV play with AVPlayer. WebM (which AVFoundation cannot read) plays
/// in a small web view, the same engine Safari uses.
struct InlineVideo: View {
    let url: String
    /// all images and videos of the post (full screen swipes through them)
    var all: [MediaItem] = []
    var index: Int = 0
    @State private var playing = false
    @State private var poster: UIImage?
    @State private var full = false
    @Environment(\.blurImages) private var blurImages
    @State private var revealed = false
    /// starts muted (like most apps); the button turns sound on
    @State private var muted = true
    /// the inline player's clock: full screen continues from where it was
    @State private var clock = PlayClock()

    private var isWebM: Bool { URL(string: url)?.pathExtension.lowercased() == "webm" }

    var body: some View {
        ZStack {
            Color.black
            if playing {
                if isWebM {
                    // full screen plays its own copy: this one pauses meanwhile
                    WebMPlayer(url: url, muted: muted, paused: full)
                } else {
                    InlinePlayer(url: url, muted: muted, paused: full, clock: clock)
                }
            } else {
                if let poster { Image(uiImage: poster).resizable().scaledToFit() }
                Image(systemName: "play.circle.fill")
                    .font(.system(size: 46)).foregroundStyle(.white.opacity(0.9))
                    .shadow(radius: 6)
                    .accessibilityLabel("動画を再生")
            }
        }
        .frame(maxWidth: 300)
        .aspectRatio(16 / 9, contentMode: .fit)
        .clipped()
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .blur(radius: blurImages && !revealed ? 24 : 0)
        .overlay(alignment: .topTrailing) {
            if playing {
                Button {
                    playing = false
                    muted = true
                    full = true
                } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right").font(.caption.bold())
                        .padding(7).background(Circle().fill(.black.opacity(0.55))).foregroundStyle(.white)
                }
                .padding(6)
                .accessibilityLabel("全画面で見る")
            }
        }
        .overlay(alignment: .bottomLeading) {
            if playing {
                Button {
                    muted.toggle()
                    // sound even with the silent switch on, like video apps
                    if !muted { try? AVAudioSession.sharedInstance().setCategory(.playback) }
                } label: {
                    Label(muted ? L("音を出す") : L("音あり"), systemImage: muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                        .font(.caption.bold())
                        .padding(.horizontal, 10).padding(.vertical, 6)
                        .background(Capsule().fill(Color.black.opacity(0.75)))
                        .overlay(Capsule().stroke(.white.opacity(0.35), lineWidth: 0.5))
                        .foregroundStyle(.white)
                        .compositingGroup()
                }
                .padding(8)
                .accessibilityLabel(muted ? L("音を出す") : L("音を消す"))
            }
        }
        .contentShape(Rectangle())
        // only the still frame starts playback; while playing, taps go to the player (pause / resume)
        .onTapGesture {
            if blurImages && !revealed { withAnimation { revealed = true }; return }
            if !playing { playing = true }
        }
        .task(id: url) {
            if !isWebM, poster == nil { poster = await VideoPoster.shared.poster(url) }
        }
        .onDisappear { playing = false; muted = true }
        .fullScreenCover(isPresented: $full) {
            ImageGallery(media: all.isEmpty ? [MediaItem(url: url, video: true)] : all, start: index, startSeconds: clock.seconds)
        }
    }
}

/// Current time of an inline player, shared with its full-screen view.
final class PlayClock {
    var seconds: Double = 0
}

/// First frame of a video (from the start of the file only: AVFoundation reads
/// a few ranges, not the whole video). Kept with the pictures on disk.
actor VideoPoster {
    static let shared = VideoPoster()
    private let cache = {
        let c = NSCache<NSString, UIImage>()
        c.totalCostLimit = 8 * 1024 * 1024
        return c
    }()
    /// several videos at a time in the media list
    private let gate = AsyncGate(limit: 3)

    func poster(_ url: String) async -> UIImage? {
        if let c = cache.object(forKey: url as NSString) { return c }
        guard let data = await frame(url), let img = UIImage(data: data)?.preparingForDisplay() else { return nil }
        cache.setObject(img, forKey: url as NSString, cost: Int(img.size.width * img.size.height * img.scale * img.scale * 4))
        return img
    }

    /// The middle of it as a square, `px` on each side.
    func square(_ url: String, px: Int) async -> UIImage? {
        guard URL(string: url)?.pathExtension.lowercased() != "webm", let data = await frame(url) else { return nil }
        return await Task.detached(priority: .utility) { ImageLoader.middle(data, px: px) }.value
    }

    private func frame(_ url: String) async -> Data? {
        let key = "poster|\(url)"
        if let kept = ImageLoader.shared.kept(key) { return kept }
        await gate.wait()
        defer { Task { await gate.signal() } }
        // scrolled past while waiting
        guard !Task.isCancelled, let u = URL(string: url) else { return nil }
        if let kept = ImageLoader.shared.kept(key) { return kept }
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: u))
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: 600, height: 600)
        let cg = await withTaskCancellationHandler { try? await gen.image(at: .zero).image } onCancel: { gen.cancelAllCGImageGeneration() }
        guard let cg, let data = UIImage(cgImage: cg).jpegData(compressionQuality: 0.85) else { return nil }
        await ImageLoader.shared.keep(data, key)
        return data
    }
}

/// AVPlayer in the row: a plain view on AVPlayerLayer. (A view controller such
/// as AVPlayerViewController cannot live inside a list cell's hosting
/// configuration: it shows the yellow "not allowed" sign instead of playing.)
/// Tap pauses / resumes; loops. Sound is switched by the button on top (InlineVideo).
struct InlinePlayer: UIViewRepresentable {
    let url: String
    var muted = true
    /// full screen is showing the video: stop here
    var paused = false
    let clock: PlayClock
    func makeUIView(context: Context) -> PlayerView {
        let v = PlayerView()
        v.clock = clock
        if let u = URL(string: url) { v.start(u, muted: muted) }
        return v
    }
    func updateUIView(_ v: PlayerView, context: Context) {
        v.setMuted(muted)
        if paused { v.pauseForFullScreen() } else { v.resumeAfterFullScreen() }
    }
    static func dismantleUIView(_ v: PlayerView, coordinator: ()) { v.stop() }
}

final class PlayerView: UIView {
    // off screen (another tab, the row scrolled away, the app in the background): stop
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { player?.pause() }
    }
    override static var layerClass: AnyClass { AVPlayerLayer.self }
    private var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    private var player: AVPlayer?
    private var loop: NSObjectProtocol?
    private let spinner = UIActivityIndicatorView(style: .medium)
    private var statusWatch: NSKeyValueObservation?

    func start(_ url: URL, muted: Bool) {
        backgroundColor = .black
        clipsToBounds = true
        let p = AVPlayer(url: url)
        p.isMuted = muted
        p.actionAtItemEnd = .none
        playerLayer.player = p
        playerLayer.videoGravity = .resizeAspect
        player = p
        loop = NotificationCenter.default.addObserver(forName: AVPlayerItem.didPlayToEndTimeNotification, object: p.currentItem, queue: .main) { [weak p] _ in
            p?.seek(to: .zero)
            // actionAtItemEnd is .none: seeking continues only if still playing.
        }
        spinner.color = .white
        spinner.translatesAutoresizingMaskIntoConstraints = false
        addSubview(spinner)
        spinner.startAnimating()
        statusWatch = p.observe(\.timeControlStatus, options: [.initial, .new]) { [weak self] p, _ in
            DispatchQueue.main.async {
                if p.timeControlStatus == .waitingToPlayAtSpecifiedRate { self?.spinner.startAnimating() } else { self?.spinner.stopAnimating() }
            }
        }
        NSLayoutConstraint.activate([
            spinner.centerXAnchor.constraint(equalTo: centerXAnchor), spinner.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(togglePlay)))
        // keep the shared clock current (read when full screen opens)
        tick = p.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 4), queue: .main) { [weak self] t in
            if t.seconds.isFinite { self?.clock?.seconds = t.seconds }
        }
        p.play()
    }

    @objc private func togglePlay() {
        guard let p = player else { return }
        if p.timeControlStatus == .paused { p.play() } else { p.pause() }
    }

    func setMuted(_ m: Bool) { player?.isMuted = m }

    private var heldForFullScreen = false
    var clock: PlayClock?
    private var tick: Any?
    func pauseForFullScreen() {
        guard let p = player else { return }
        if !heldForFullScreen { heldForFullScreen = true; p.pause() }
    }
    func resumeAfterFullScreen() {
        guard heldForFullScreen, let p = player else { return }
        heldForFullScreen = false
        p.play()
    }

    func stop() {
        // stop downloading / playing when the row goes away
        player?.pause()
        player?.replaceCurrentItem(with: nil)
        if let loop { NotificationCenter.default.removeObserver(loop) }
        if let tick { player?.removeTimeObserver(tick) }
        tick = nil
        statusWatch = nil
        player = nil
    }
}

/// WebM through WebKit (a bare <video> page, nothing else loaded).
struct WebMPlayer: UIViewRepresentable {
    let url: String
    var muted = true
    var paused = false
    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.allowsInlineMediaPlayback = true
        cfg.mediaTypesRequiringUserActionForPlayback = []
        cfg.websiteDataStore = .nonPersistent()
        let v = WKWebView(frame: .zero, configuration: cfg)
        v.isOpaque = false
        v.backgroundColor = .black
        v.scrollView.isScrollEnabled = false
        let src = url.replacingOccurrences(of: "\"", with: "%22").replacingOccurrences(of: "<", with: "%3C")
        let mutedAttr = muted ? "muted" : ""
        let html = """
        <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
        <style>html,body{margin:0;background:#000;height:100%}video{width:100%;height:100%;object-fit:contain}</style>
        <video id="v" src="\(src)" controls playsinline autoplay loop \(mutedAttr)></video>
        """
        v.loadHTMLString(html, baseURL: nil)
        return v
    }
    func updateUIView(_ v: WKWebView, context: Context) {
        let js = paused
            ? "var e=document.getElementById('v'); if(e){e.pause()}"
            : "var e=document.getElementById('v'); if(e){e.muted=\(muted ? "true" : "false"); e.play()}"
        v.evaluateJavaScript(js)
    }
    static func dismantleUIView(_ v: WKWebView, coordinator: ()) {
        v.pauseAllMediaPlayback(completionHandler: nil)
        v.loadHTMLString("", baseURL: nil)
    }
}

/// A video page of the full-screen viewer: plays with sound while it is the
/// page on screen, stops when you swipe to another one. Swipe up / down closes,
/// like pictures. MP4 / MOV with AVPlayerViewController's controls, WebM in WebKit.
final class VideoPage: GalleryPage {
    let url: String
    private var startSeconds: Double
    private let holder = UIView()
    private var player: AVPlayer?
    private var controls: AVPlayerViewController?
    private var web: WKWebView?
    private var active = false
    override var movingView: UIView { holder }

    init(url: String, startSeconds: Double) {
        self.url = url
        self.startSeconds = startSeconds
        super.init(frame: .zero)
        backgroundColor = .clear
        holder.backgroundColor = .black
        addSubview(holder)
        installDismissPan()
    }
    required init?(coder: NSCoder) { fatalError() }

    private var isWebM: Bool { URL(string: url)?.pathExtension.lowercased() == "webm" }

    override func layoutSubviews() {
        super.layoutSubviews()
        relayout()
    }

    override func relayout() {
        // leave room at the top for the counter and the × button
        holder.frame = bounds.inset(by: UIEdgeInsets(top: safeAreaInsets.top + 52, left: 0, bottom: safeAreaInsets.bottom, right: 0))
        controls?.view.frame = holder.bounds
        web?.frame = holder.bounds
    }

    override func enter() {
        guard !active else { return }
        active = true
        try? AVAudioSession.sharedInstance().setCategory(.playback)
        if isWebM {
            let cfg = WKWebViewConfiguration()
            cfg.allowsInlineMediaPlayback = true
            cfg.mediaTypesRequiringUserActionForPlayback = []
            cfg.websiteDataStore = .nonPersistent()
            let w = WKWebView(frame: holder.bounds, configuration: cfg)
            w.isOpaque = false
            w.backgroundColor = .black
            w.scrollView.isScrollEnabled = false
            let src = url.replacingOccurrences(of: "\"", with: "%22").replacingOccurrences(of: "<", with: "%3C")
            let t = startSeconds > 0.2 ? "#t=\(startSeconds)" : ""
            w.loadHTMLString("""
            <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
            <style>html,body{margin:0;background:#000;height:100%}video{width:100%;height:100%;object-fit:contain}</style>
            <video src="\(src)\(t)" controls playsinline autoplay loop></video>
            """, baseURL: nil)
            holder.addSubview(w)
            web = w
        } else if let u = URL(string: url) {
            let p = AVPlayer(url: u)
            if startSeconds > 0.2 { p.seek(to: CMTime(seconds: startSeconds, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) }
            let vc = AVPlayerViewController()
            vc.player = p
            vc.view.backgroundColor = .black
            vc.view.frame = holder.bounds
            holder.addSubview(vc.view)
            controls = vc
            player = p
            p.play()
        }
        // later visits start from the beginning
        startSeconds = 0
    }

    override func leave() {
        guard active else { return }
        active = false
        player?.pause()
        player?.replaceCurrentItem(with: nil)
        player = nil
        controls?.view.removeFromSuperview()
        controls = nil
        web?.pauseAllMediaPlayback(completionHandler: nil)
        web?.loadHTMLString("", baseURL: nil)
        web?.removeFromSuperview()
        web = nil
    }

    // the player has its own controls: let them have taps; only vertical drags close
    override func canStartDismiss(velocity v: CGPoint) -> Bool { true }
}

// MARK: - Making videos light before upload

/// Re-encodes a picked video to H.264 MP4 at most 720p (hardware encoder),
/// with the moov atom at the front so players can start before the end.
enum VideoCompressor {
    /// keeps the size under this when possible (servers and relays dislike big files)
    static let maxBytes = 50 * 1024 * 1024
    static let maxSeconds: Double = 10 * 60

    struct Result {
        let file: URL
        let poster: UIImage?
        let seconds: Double
        let width: Int
        let height: Int
    }

    static func compress(_ source: URL) async throws -> Result {
        let asset = AVURLAsset(url: source)
        let seconds = try await asset.load(.duration).seconds
        guard seconds.isFinite, seconds > 0 else { throw err(L("動画を読めませんでした")) }
        guard seconds <= maxSeconds else { throw err(L("動画は 10 分までです")) }
        guard let vTrack = try await asset.loadTracks(withMediaType: .video).first else { throw err(L("動画が入っていません")) }
        let aTrack = try await asset.loadTracks(withMediaType: .audio).first
        let (natural, transform, fps) = try await vTrack.load(.naturalSize, .preferredTransform, .nominalFrameRate)
        // long side 720 (540 for long videos), even numbers for the encoder
        let longSide: CGFloat = seconds > 180 ? 540 : 720
        let k = min(1, longSide / max(natural.width, natural.height))
        let w = Int((natural.width * k / 2).rounded()) * 2, h = Int((natural.height * k / 2).rounded()) * 2
        // bitrate: ~2.5 Mbps at 720p (1.5 at 540p), lowered so long videos stay under the size limit
        let fitBits = Double(maxBytes) * 8 * 0.9 / seconds - 128_000
        let videoBits = Int(min(seconds > 180 ? 1_500_000 : 2_500_000, max(400_000, fitBits)))
        let out = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mp4")

        let reader = try AVAssetReader(asset: asset)
        let vOut = AVAssetReaderTrackOutput(track: vTrack, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange])
        vOut.alwaysCopiesSampleData = false
        reader.add(vOut)
        var aOut: AVAssetReaderTrackOutput?
        if let aTrack {
            let o = AVAssetReaderTrackOutput(track: aTrack, outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM])
            o.alwaysCopiesSampleData = false
            reader.add(o)
            aOut = o
        }
        let writer = try AVAssetWriter(outputURL: out, fileType: .mp4)
        writer.shouldOptimizeForNetworkUse = true   // moov first: plays while downloading
        let vIn = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: w, AVVideoHeightKey: h,
            AVVideoScalingModeKey: AVVideoScalingModeResizeAspect,
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: videoBits,
                AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
                AVVideoExpectedSourceFrameRateKey: fps > 0 ? Int(fps.rounded()) : 30,
                AVVideoMaxKeyFrameIntervalDurationKey: 2,
            ],
        ])
        vIn.transform = transform            // keep portrait videos upright
        vIn.expectsMediaDataInRealTime = false
        writer.add(vIn)
        var aIn: AVAssetWriterInput?
        if aOut != nil {
            let i = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVNumberOfChannelsKey: 2, AVSampleRateKey: 44_100, AVEncoderBitRateKey: 128_000,
            ])
            i.expectsMediaDataInRealTime = false
            writer.add(i)
            aIn = i
        }
        guard reader.startReading() else { throw err(L("動画を読めませんでした")) }
        guard writer.startWriting() else { throw err(L("動画を書き出せませんでした")) }
        writer.startSession(atSourceTime: .zero)
        // feed both tracks; each input pulls when it is ready
        await withTaskGroup(of: Void.self) { g in
            g.addTask { await pump(vOut, into: vIn) }
            if let aOut, let aIn { g.addTask { await pump(aOut, into: aIn) } }
        }
        if reader.status == .failed {
            writer.cancelWriting()
            throw err(L("変換に失敗しました：%@", reader.error?.localizedDescription ?? ""))
        }
        await writer.finishWriting()
        guard writer.status == .completed else {
            try? FileManager.default.removeItem(at: out)
            throw err(L("変換に失敗しました：%@", writer.error?.localizedDescription ?? ""))
        }
        let size = (try? FileManager.default.attributesOfItem(atPath: out.path)[.size] as? Int) ?? 0
        if size > maxBytes {
            try? FileManager.default.removeItem(at: out)
            throw err(L("変換しても %@ MB あり、大きすぎます（50 MB まで）。短く切ってから選んでください", size / 1024 / 1024))
        }
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: out))
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: 480, height: 480)
        let poster = (try? await gen.image(at: .zero).image).map(UIImage.init(cgImage:))
        let shown = CGRect(x: 0, y: 0, width: w, height: h).applying(transform)
        return Result(file: out, poster: poster, seconds: seconds, width: Int(abs(shown.width)), height: Int(abs(shown.height)))
    }

    /// Copy samples from a reader output to a writer input until the end.
    private static func pump(_ from: AVAssetReaderTrackOutput, into to: AVAssetWriterInput) async {
        let q = DispatchQueue(label: "nosnya.video.pump")
        let box = SendableBox(from: from, to: to)
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            box.to.requestMediaDataWhenReady(on: q) {
                while box.to.isReadyForMoreMediaData {
                    guard let s = box.from.copyNextSampleBuffer() else {
                        box.to.markAsFinished()
                        if box.finish() { c.resume() }
                        return
                    }
                    if !box.to.append(s) {
                        box.to.markAsFinished()
                        if box.finish() { c.resume() }
                        return
                    }
                }
            }
        }
    }

    private static func err(_ m: String) -> NSError { NSError(domain: "nosnya", code: 4, userInfo: [NSLocalizedDescriptionKey: m]) }
}

/// Reader output and writer input used together on one serial queue.
private final class SendableBox: @unchecked Sendable {
    let from: AVAssetReaderTrackOutput
    let to: AVAssetWriterInput
    private var done = false
    private let lock = NSLock()
    init(from: AVAssetReaderTrackOutput, to: AVAssetWriterInput) { self.from = from; self.to = to }
    /// true the first time only
    func finish() -> Bool { lock.lock(); defer { lock.unlock() }; if done { return false }; done = true; return true }
}

/// A picked video file, copied out of the photo library (Transferable).
struct PickedMovie: Transferable {
    let url: URL
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(contentType: .movie) { m in SentTransferredFile(m.url) } importing: { received in
            let dst = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + "." + (received.file.pathExtension.isEmpty ? "mov" : received.file.pathExtension))
            try FileManager.default.copyItem(at: received.file, to: dst)
            return PickedMovie(url: dst)
        }
    }
}
