import SwiftUI
import UIKit

/// Renders Rust-parsed segments: inline text/links/mentions/hashtags/custom
/// emoji in one Text, and images below it as thumbnails.
struct RichContent: View {
    let segments: [Segment]
    let fontSize: CGFloat
    let foreground: Color
    let linkColor: Color

    @ObservedObject private var settings = Settings.shared
    /// nesting level of quote cards (quotes inside quotes are shown as links)
    var depth = 0
    /// the post's id where long text is folded to a few lines (timelines and chat)
    var foldID: String?

    private var addrs: [(UInt32, String, String, [String])] {
        depth > 0 ? [] : segments.compactMap { if case let .addr(k, p, d, r) = $0 { return (k, p, d, r) } else { return nil } }
    }

    private var quotes: [(String, [String])] {
        depth > 0 ? [] : segments.compactMap { if case let .quote(id, relays) = $0 { return (id, relays) } else { return nil } }
    }

    var body: some View {
        let images = segments.compactMap { if case let .image(url) = $0 { return url } else { return nil } }
        let videos = segments.compactMap { if case let .video(url) = $0 { return url } else { return nil } }
        // images and videos in the order the post has them: the full-screen viewer swipes through all
        let media: [MediaItem] = segments.compactMap {
            switch $0 {
            case let .image(url): return MediaItem(url: url, video: false)
            case let .video(url): return MediaItem(url: url, video: true)
            default: return nil
            }
        }
        let links = segments.compactMap { if case let .link(url) = $0 { return url } else { return nil } }
        let text = media.count > MediaGrid.stacked ? Self.withoutTrailingMedia(trimmedForQuotes) : trimmedForQuotes
        VStack(alignment: .leading, spacing: 6) {
            if case let .song(id)? = segments.first { SongCard(fixedID: id).id(id) }
            if hasText {
                if let foldID {
                    // the id gives a reused row the state of the post it now shows
                    FoldedText(id: foldID, segments: text, showQuoteInline: depth > 0, fontSize: fontSize, foreground: foreground, linkColor: linkColor).id(foldID)
                } else {
                    // cards show a few lines only: don't build the rest of a huge post
                    InlineText(segments: depth > 0 ? TextFold.cut(text).segments : text, showQuoteInline: depth > 0, fontSize: fontSize, foreground: foreground, linkColor: linkColor)
                }
            }
            if media.count > MediaGrid.stacked {
                MediaGrid(media: media)
            } else {
                ForEach(Array(media.enumerated()), id: \.offset) { i, m in
                    if m.video {
                        InlineVideo(url: m.url, all: media, index: i)
                    } else {
                        InlineImage(url: m.url, media: media, index: i)
                    }
                }
            }
            // one card for the first link, like most clients
            if settings.linkPreviews, images.isEmpty, videos.isEmpty, let first = links.first {
                // the id resets the card's state when a reused row shows another post
                LinkCard(url: first).id(first)
            }
            if quotes.count == 1, let q = quotes.first {
                QuoteCard(id: q.0, relays: q.1, depth: depth)
            } else if quotes.count > 1 {
                QuoteStrip(quotes: quotes, depth: depth)
            }
            ForEach(Array(addrs.prefix(2).enumerated()), id: \.offset) { _, a in
                if a.0 == 30078 && a.2.hasPrefix("sfx-song/") {
                    SongCard(pubkey: a.1, identifier: a.2, relays: a.3).id(a.1 + ":" + a.2)
                } else if a.0 == 31899 && a.2.hasPrefix("palette-") {
                    PaletteCard(pubkey: a.1, identifier: a.2, relays: a.3).id(a.1 + ":" + a.2)
                } else if a.0 == 31892 {
                    DrawingCard(pubkey: a.1, identifier: a.2)
                } else {
                    AddrCard(kind: a.0, pubkey: a.1, identifier: a.2, relays: a.3)
                }
            }
        }
    }

    /// drop the line break that only separated the text from a quote card
    private var trimmedForQuotes: [Segment] {
        guard depth == 0, !quotes.isEmpty || !addrs.isEmpty else { return segments }
        var out = segments.filter {
            switch $0 { case .quote, .addr: return false; default: return true }
        }
        // several quotes leave one line break each behind
        while case let .text(t)? = out.last {
            let tt = t.trimmingCharacters(in: .whitespacesAndNewlines)
            if tt.isEmpty { out.removeLast() } else { out[out.count - 1] = .text(text: tt); break }
        }
        return out
    }

    /// the pictures at the end of a post leave one line break each behind
    private static func withoutTrailingMedia(_ segments: [Segment]) -> [Segment] {
        var out = segments
        while let last = out.last {
            switch last {
            case .image, .video: out.removeLast()
            case let .text(t):
                let end = t.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
                out.removeLast()
                if !end.isEmpty { return out + [.text(text: end)] }
            default: return out
            }
        }
        return out
    }

    private var hasText: Bool {
        segments.contains {
            switch $0 {
            case .image, .video, .song: return false
            case .quote, .addr: return depth > 0
            case let .text(t): return !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            default: return true
            }
        }
    }
}

/// One Text built from segments. Custom emoji are drawn as inline images once loaded.
struct InlineText: View {
    let segments: [Segment]
    var showQuoteInline = false
    let fontSize: CGFloat
    let foreground: Color
    let linkColor: Color
    @State private var emoji: [String: UIImage] = [:]
    @Environment(\.displayScale) private var scale
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openURL) private var openURL
    @Environment(\.openSearch) private var openSearch
    /// set where a tap on a custom emoji shows it large
    @Environment(\.openEmoji) private var openEmoji

    /// mention links use this scheme; tapping one opens the profile in the app
    static let mentionScheme = "nosnya-profile"
    static let hashtagScheme = "nosnya-hashtag"

    var body: some View {
        content
            .task(id: emojiURLs) {
                let px = Int(fontSize * 1.3 * scale)
                for url in emojiURLs where emoji[url] == nil {
                    if let img = await ImageLoader.shared.image(url, px: px) { emoji[url] = img }
                }
            }
    }

    /// Plain case: one Text. When some lines hold only emoji (custom or standard),
    /// the text is split into lines and runs of emoji-only lines are drawn with
    /// no gap between them, so emoji meant as tiles (e.g. a 3x3 picture) join up.
    @ViewBuilder private var content: some View {
        let lines = Self.splitLines(segments)
        if lines.contains(where: Self.isEmojiOnly) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(Self.blocks(lines).enumerated()), id: \.offset) { _, block in
                    if block.emoji {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(Array(block.lines.enumerated()), id: \.offset) { _, line in emojiRow(line) }
                        }
                    } else {
                        styled(build(Self.join(block.lines)))
                    }
                }
            }
        } else {
            styled(build(segments))
        }
    }

    @ViewBuilder private func styled(_ t: Text) -> some View {
        if let openEmoji {
            let all = Self.customEmoji(segments)
            selectable(t).modifier(EmojiTaps(emojis: all, open: openEmoji))
        } else {
            selectable(t)
        }
    }

    /// The custom emoji of a text, each once.
    static func customEmoji(_ segments: [Segment]) -> [CustomEmoji] {
        var seen = Set<CustomEmoji>()
        return segments.compactMap {
            guard case let .emoji(code, url) = $0 else { return nil }
            let e = CustomEmoji(shortcode: code, url: url, set: "")
            return seen.insert(e).inserted ? e : nil
        }
    }

    private func selectable(_ t: Text) -> some View {
        t.font(.system(size: fontSize))
            .foregroundStyle(foreground)
            .tint(linkColor)
            .textSelection(.enabled)
            .environment(\.openURL, OpenURLAction { url in
                if url.scheme == Self.mentionScheme, let pk = url.host(), !pk.isEmpty {
                    openProfile(pk)
                    return .handled
                }
                if url.scheme == Self.hashtagScheme {
                    // in the query: a host would turn non-ASCII tags into punycode
                    let tag = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "t" }?.value ?? ""
                    if !tag.isEmpty { openSearch("#" + tag) }
                    return .handled
                }
                openURL(url)
                return .handled
            })
    }

    /// one emoji-only line: images and emoji characters side by side, no gaps
    private func emojiRow(_ line: [Segment]) -> some View {
        let h = fontSize * 1.3
        return HStack(spacing: 0) {
            ForEach(Array(line.enumerated()), id: \.offset) { _, s in
                switch s {
                case let .emoji(code, url):
                    Group {
                        if let img = emoji[url] {
                            let w = img.size.height > 0 ? h * img.size.width / img.size.height : h
                            Image(uiImage: img).resizable().interpolation(.high).frame(width: w, height: h)
                        } else {
                            Text(":\(code):").font(.system(size: fontSize * 0.8)).foregroundStyle(.secondary).frame(height: h)
                        }
                    }
                    .modifier(EmojiTile(emoji: CustomEmoji(shortcode: code, url: url, set: ""), open: openEmoji))
                case let .text(t):
                    // each emoji in a fixed square, like a custom emoji tile (no font line gap)
                    ForEach(Array(t.filter { !$0.isWhitespace }.enumerated()), id: \.offset) { _, ch in
                        Text(String(ch)).font(.system(size: h * 0.86)).fixedSize()
                            .frame(width: h, height: h).clipped()
                    }
                default:
                    EmptyView()
                }
            }
        }
    }

    // MARK: line splitting

    struct Block { var emoji: Bool; var lines: [[Segment]] }

    /// segments split at newlines inside text segments
    static func splitLines(_ segs: [Segment]) -> [[Segment]] {
        var lines: [[Segment]] = [[]]
        for s in segs {
            if case let .text(t) = s {
                let parts = t.components(separatedBy: "\n")
                for (i, p) in parts.enumerated() {
                    if i > 0 { lines.append([]) }
                    if !p.isEmpty { lines[lines.count - 1].append(.text(text: p)) }
                }
            } else {
                lines[lines.count - 1].append(s)
            }
        }
        return lines
    }

    static func join(_ lines: [[Segment]]) -> [Segment] {
        var out: [Segment] = []
        for (i, l) in lines.enumerated() {
            if i > 0 { out.append(.text(text: "\n")) }
            out.append(contentsOf: l)
        }
        return out
    }

    static let maxTiles = 24

    /// a line with at least one emoji and nothing but emoji and spaces
    /// (a run too long for one row is ordinary text, so that it wraps)
    static func isEmojiOnly(_ line: [Segment]) -> Bool {
        var any = false, count = 0
        for s in line {
            switch s {
            case .emoji: any = true; count += 1
            case let .text(t):
                for ch in t where !ch.isWhitespace {
                    guard isEmojiChar(ch) else { return false }
                    any = true; count += 1
                    if count > maxTiles { return false }
                }
            case .image, .video: continue
            default: return false
            }
            if count > maxTiles { return false }
        }
        return any
    }

    static func isEmojiChar(_ ch: Character) -> Bool {
        guard let first = ch.unicodeScalars.first else { return false }
        if first.properties.isEmojiPresentation { return true }
        // text-default emoji made emoji by a variation selector / joiner sequence
        return first.properties.isEmoji && ch.unicodeScalars.count > 1
    }

    /// runs of emoji-only lines and runs of other lines
    static func blocks(_ lines: [[Segment]]) -> [Block] {
        var out: [Block] = []
        for l in lines {
            let e = isEmojiOnly(l)
            if var last = out.last, last.emoji == e {
                last.lines.append(l)
                out[out.count - 1] = last
            } else {
                out.append(Block(emoji: e, lines: [l]))
            }
        }
        // empty lines at the edges of a text block are just separators
        return out.compactMap { b in
            if b.emoji { return b }
            var ls = b.lines
            while let f = ls.first, f.isEmpty { ls.removeFirst() }
            while let l = ls.last, l.isEmpty { ls.removeLast() }
            return ls.isEmpty ? nil : Block(emoji: false, lines: ls)
        }
    }

    private var emojiURLs: [String] {
        segments.compactMap { if case let .emoji(_, url) = $0 { return url } else { return nil } }
    }

    private func build(_ segments: [Segment]) -> Text {
        var parts: [Text] = []
        for (i, s) in segments.enumerated() {
            switch s {
            case let .text(text):
                // drop the newline right before a trailing image
                let trimmed = isOnlyImagesAfter(i, in: segments) ? text.trimmingCharacters(in: .whitespacesAndNewlines) : text
                parts.append(Text(trimmed))
            case let .link(url):
                var a = AttributedString(shortURL(url))
                a.link = URL(string: url)
                parts.append(Text(a).foregroundColor(linkColor))
            case .image, .video, .song:
                break
            case let .emoji(code, url):
                if let img = emoji[url] {
                    let h = fontSize * 1.3
                    let w = img.size.height > 0 ? h * img.size.width / img.size.height : h
                    parts.append(marked(Text(Image(uiImage: resized(img, w: w, h: h))).baselineOffset(-fontSize * 0.25), code, url))
                } else {
                    parts.append(marked(Text(":\(code):").foregroundColor(.secondary), code, url))
                }
            case let .mention(pubkey, label):
                var a = AttributedString("@\(label)")
                a.link = URL(string: "\(Self.mentionScheme)://\(pubkey)")
                parts.append(Text(a).foregroundColor(linkColor).bold())
            case let .quote(id, _):
                if showQuoteInline { parts.append(Text("note:\(id.prefix(8))…").foregroundColor(linkColor)) }
            case let .addr(kind, _, identifier, _):
                if showQuoteInline { parts.append(Text("\(kind):\(identifier)").foregroundColor(linkColor)) }
            case let .hashtag(tag):
                var a = AttributedString("#\(tag)")
                var c = URLComponents(); c.scheme = Self.hashtagScheme; c.host = "tag"
                c.queryItems = [URLQueryItem(name: "t", value: tag)]
                a.link = c.url
                parts.append(Text(a).foregroundColor(linkColor))
            }
        }
        return Self.joined(parts[...])
    }

    /// Lets `EmojiTaps` find the emoji in the laid out text.
    private func marked(_ t: Text, _ code: String, _ url: String) -> Text {
        guard openEmoji != nil, #available(iOS 18, *) else { return t }
        return t.customAttribute(EmojiMark(emoji: CustomEmoji(shortcode: code, url: url, set: "")))
    }

    /// Joins in halves: SwiftUI resolves joined texts recursively, so a chain made one by
    /// one overflows the stack on posts with very many emoji, links or mentions.
    private static func joined(_ parts: ArraySlice<Text>) -> Text {
        guard parts.count > 1 else { return parts.first ?? Text(verbatim: "") }
        let middle = parts.startIndex + parts.count / 2
        return joined(parts[..<middle]) + joined(parts[middle...])
    }

    private func isOnlyImagesAfter(_ i: Int, in segments: [Segment]) -> Bool {
        let rest = segments.dropFirst(i + 1)
        return !rest.isEmpty && rest.allSatisfy { switch $0 { case .image, .video: return true; default: return false } }
    }

    private func shortURL(_ url: String) -> String {
        var s = url.replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "http://", with: "")
        if s.count > 40 { s = String(s.prefix(38)) + "…" }
        return s
    }

    private func resized(_ img: UIImage, w: CGFloat, h: CGFloat) -> UIImage {
        let r = UIGraphicsImageRenderer(size: CGSize(width: w, height: h))
        return r.image { _ in img.draw(in: CGRect(x: 0, y: 0, width: w, height: h)) }
    }
}

/// Thumbnail with a fixed max size; tap opens full screen.
private struct BlurImagesKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    /// blur inline images until tapped (adult channels)
    var blurImages: Bool {
        get { self[BlurImagesKey.self] }
        set { self[BlurImagesKey.self] = newValue }
    }
}

struct InlineImage: View {
    @Environment(\.blurImages) private var blurImages
    @State private var revealed = false
    let url: String
    /// all images and videos of the post, for swiping in the full-screen viewer
    var media: [MediaItem] = []
    var index: Int = 0
    @State private var image: UIImage?
    @State private var failed = false
    @State private var attempt = 0
    @State private var showFull = false
    @Environment(\.displayScale) private var scale

    var body: some View {
        // A row that scrolls back on screen can get a fresh view whose state has no
        // picture yet: take it from the memory cache, so the row is never measured
        // with the placeholder (taller or shorter than the picture). Otherwise the
        // list jumps by the difference each time the row crosses the edge.
        Group {
            if let image = image ?? ImageLoader.shared.cached(url, px: Int(240 * scale), animated: true) {
                Group {
                    if image.images != nil {
                        // animated GIF / WebP / APNG: fixed box with the image's shape
                        let s = min(240 / max(1, image.size.width), 240 / max(1, image.size.height))
                        AnimatedImage(image: image).frame(width: image.size.width * s, height: image.size.height * s)
                            .overlay(alignment: .bottomLeading) {
                                Image(systemName: "play.fill").font(.system(size: 8, weight: .bold)).padding(4)
                                    .background(Circle().fill(.black.opacity(0.5))).foregroundStyle(.white).padding(5)
                                    .accessibilityHidden(true)
                            }
                    } else {
                        Image(uiImage: image).resizable().scaledToFit()
                    }
                }
                    .frame(maxWidth: 240, maxHeight: 240, alignment: .leading)
                    .blur(radius: blurImages && !revealed ? 24 : 0)
                    .overlay { if blurImages && !revealed { Label("タップで表示", systemImage: "eye.slash").font(.caption.bold()).foregroundStyle(.white) } }
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                    .onTapGesture { if blurImages && !revealed { withAnimation { revealed = true } } else { showFull = true } }
            } else if failed {
                // tap to try again (the file may have been uploaded a moment after the post)
                Button { failed = false; attempt += 1 } label: {
                    Label("画像を読み込めませんでした（タップでもう一度）", systemImage: "arrow.clockwise").font(.caption)
                }
                .buttonStyle(.plain).foregroundStyle(.secondary)
            } else {
                RoundedRectangle(cornerRadius: 10).fill(Color(.tertiarySystemFill)).frame(width: 200, height: 140)
                    .overlay(ProgressView())
            }
        }
        .task(id: "\(url)#\(attempt)") {
            image = await ImageLoader.shared.image(url, px: Int(240 * scale), animated: true)
            failed = image == nil
        }
        .fullScreenCover(isPresented: $showFull) {
            ImageGallery(media: media.isEmpty ? [MediaItem(url: url, video: false)] : media, start: index)
        }
    }
}

/// Many pictures and videos of one post: squares in as many columns as the width
/// has room for. Its height is known before anything loads. Tap opens full screen.
struct MediaGrid: View {
    /// up to this many are shown one below the other, in their own shape
    static let stacked = 4

    let media: [MediaItem]
    @Environment(\.blurImages) private var blurImages
    @State private var revealed = false
    @State private var opened: Opened?
    private struct Opened: Identifiable { let id: Int }

    var body: some View {
        MediaGridSpace(count: media.count) {
            // the space is already the grid's own size: the columns are right in the first frame
            GeometryReader { space in
                squares(MediaGridLayout(width: space.size.width, count: media.count))
            }
        }
        .fullScreenCover(item: $opened) { ImageGallery(media: media, start: $0.id) }
    }

    private func squares(_ grid: MediaGridLayout) -> some View {
        VStack(alignment: .leading, spacing: MediaGridLayout.gap) {
            ForEach(Array(stride(from: 0, to: grid.shown, by: grid.columns)), id: \.self) { row in
                HStack(spacing: MediaGridLayout.gap) {
                    ForEach(row..<min(row + grid.columns, grid.shown), id: \.self) { i in tile(i, grid) }
                }
            }
        }
    }

    private func tile(_ i: Int, _ grid: MediaGridLayout) -> some View {
        MediaTile(item: media[i], side: grid.pictureSide)
            .frame(width: grid.side, height: grid.side)
            .blur(radius: blurImages && !revealed ? 24 : 0)
            .overlay {
                if blurImages && !revealed {
                    Image(systemName: "eye.slash").foregroundStyle(.white)
                } else if i == grid.shown - 1, grid.hidden > 0 {
                    Color.black.opacity(0.5).overlay(Text("+\(grid.hidden)").font(.title2.bold()).foregroundStyle(.white))
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .contentShape(Rectangle())
            .onTapGesture { if blurImages && !revealed { withAnimation { revealed = true } } else { opened = Opened(id: i) } }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(i + 1) / \(media.count)")
            .accessibilityAddTraits([.isButton, .isImage])
    }
}

/// Takes the size of a `MediaGrid` of `count` pictures in the width it is offered.
private struct MediaGridSpace: Layout {
    let count: Int

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        MediaGridLayout(width: proposal.width, count: count).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for v in subviews { v.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size)) }
    }
}

/// One square of `MediaGrid`: a still picture, cut to fill it.
private struct MediaTile: View {
    let item: MediaItem
    /// the size to load the picture in, in points
    let side: CGFloat
    @State private var image: UIImage?
    @State private var failed = false
    @Environment(\.displayScale) private var scale
    private var px: Int { Int(side * scale) }

    var body: some View {
        Color(.tertiarySystemFill)
            .overlay {
                if let image = image ?? (item.video ? nil : ImageLoader.shared.cached(item.url, px: px, square: true)) {
                    Image(uiImage: image).resizable().scaledToFill()
                } else if failed {
                    Image(systemName: "photo").foregroundStyle(.secondary)
                } else if !item.video {
                    ProgressView()
                }
            }
            .overlay {
                if item.video {
                    Image(systemName: "play.circle.fill").font(.system(size: 34)).foregroundStyle(.white.opacity(0.9)).shadow(radius: 6)
                }
            }
            .clipped()
            .task(id: item) {
                if item.video {
                    if URL(string: item.url)?.pathExtension.lowercased() != "webm" { image = await VideoPoster.shared.poster(item.url) }
                } else {
                    image = await ImageLoader.shared.image(item.url, px: px, few: true, square: true)
                    failed = image == nil && !Task.isCancelled
                }
            }
    }
}

/// Full-screen viewer (UIKit, so the gestures cooperate):
/// - swipe left / right between the post's images
/// - pinch in / out and double-tap to zoom; pan while zoomed
/// - swipe up or down to close, also while zoomed once the image edge is reached
/// - single tap toggles the controls
/// One picture or video of a post.
struct MediaItem: Hashable {
    let url: String
    let video: Bool
}

struct ImageGallery: View {
    let media: [MediaItem]
    let start: Int
    /// where a video was playing in the timeline (continues from there)
    var startSeconds: Double = 0
    /// called before closing when the post itself is asked for (nil: no such button)
    var onPost: (() -> Void)?

    init(media: [MediaItem], start: Int, startSeconds: Double = 0, onPost: (() -> Void)? = nil) {
        self.media = media; self.start = start; self.startSeconds = startSeconds; self.onPost = onPost
    }
    /// images only (profile pictures, banners)
    init(urls: [String], start: Int) {
        self.init(media: urls.map { MediaItem(url: $0, video: false) }, start: start)
    }
    private var urls: [MediaItem] { media }
    @Environment(\.dismiss) private var dismiss
    @State private var page = 0
    @State private var chrome = true
    @State private var fade: CGFloat = 1
    /// stops every video before the viewer goes away
    @State private var closing = CloseSignal()

    var body: some View {
        ZStack(alignment: .top) {
            Color.black.opacity(fade).ignoresSafeArea()
            GalleryPager(media: media, start: start, startSeconds: startSeconds, page: $page, closing: closing, fade: $fade,
                         onClose: { dismiss() }, onTap: { withAnimation(.easeOut(duration: 0.15)) { chrome.toggle() } })
                .ignoresSafeArea()
            HStack {
                if urls.count > 1 {
                    Text("\(page + 1) / \(urls.count)").font(.subheadline.monospacedDigit().bold()).foregroundStyle(.white)
                        .padding(.horizontal, 12).padding(.vertical, 6).background(Capsule().fill(.white.opacity(0.18)))
                }
                Spacer()
                if let onPost {
                    Button { onPost(); closing.fire(); dismiss() } label: {
                        GalleryButtonFace { Image(systemName: "text.bubble") }
                    }
                    .accessibilityLabel("元の投稿を開く")
                }
                if urls.indices.contains(page) { SaveMediaButton(url: urls[page].url) }
                Button { closing.fire(); dismiss() } label: {
                    GalleryButtonFace { Image(systemName: "xmark") }
                }
            }
            .padding(.horizontal).padding(.top, 8)
            .opacity(chrome && fade > 0.95 ? 1 : 0)
            if urls.indices.contains(page) {
                SaveMediaMessage(url: urls[page].url).padding(.top, 60).opacity(fade > 0.95 ? 1 : 0)
            }
        }
        .statusBarHidden()
        .presentationBackground(.clear)
        .onAppear { page = min(max(0, start), max(0, urls.count - 1)) }
    }
}

/// Lets the SwiftUI side (× button) stop the UIKit pages.
final class CloseSignal {
    var action: (() -> Void)?
    func fire() { action?() }
}

/// Horizontal paging scroll view holding one zoomable page per image.
/// Layout happens in layoutSubviews, so it works whenever the size settles.
final class PagerView: UIScrollView, UIScrollViewDelegate {
    var pages: [GalleryPage] = []
    var startIndex = 0
    var onPage: ((Int) -> Void)?
    private var laidOutFor: CGSize = .zero
    private var current = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isPagingEnabled = true
        showsHorizontalScrollIndicator = false
        backgroundColor = .clear
        contentInsetAdjustmentBehavior = .never
        delegate = self
    }

    required init?(coder: NSCoder) { fatalError() }

    func setPages(_ p: [GalleryPage], start: Int) {
        pages.forEach { $0.removeFromSuperview() }
        pages = p
        p.forEach { addSubview($0) }
        startIndex = min(max(0, start), max(0, p.count - 1))
        current = startIndex
        laidOutFor = .zero
        loadNear()
        setNeedsLayout()
    }

    /// only the page on screen and the ones beside it hold a picture
    private func loadNear() {
        for (j, p) in pages.enumerated() { p.setNear(abs(j - current) <= 1) }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let size = bounds.size
        guard size.width > 0, size != laidOutFor else { return }
        laidOutFor = size
        for (i, p) in pages.enumerated() {
            p.frame = CGRect(x: CGFloat(i) * size.width, y: 0, width: size.width, height: size.height)
            p.relayout()
        }
        contentSize = CGSize(width: size.width * CGFloat(pages.count), height: size.height)
        contentOffset = CGPoint(x: CGFloat(current) * size.width, y: 0)
        activate()
    }

    /// the viewer is closing / closed: nothing may start playing again
    private(set) var closed = false
    func close() {
        closed = true
        pages.forEach { $0.leave() }
    }

    /// the page on screen plays (a video), the others stop
    private func activate() {
        guard !closed, window != nil else { pages.forEach { $0.leave() }; return }
        for (j, p) in pages.enumerated() { if j == current { p.enter() } else { p.leave() } }
    }

    // gone from the screen (closed, or another tab / app on top): stop everything
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { pages.forEach { $0.leave() } } else if !closed { setNeedsLayout() }
    }

    func scrollViewDidScroll(_ sv: UIScrollView) {
        guard bounds.width > 0 else { return }
        let i = Int((contentOffset.x / bounds.width).rounded())
        if i != current, i >= 0, i < pages.count {
            current = i
            onPage?(i)
            for (j, p) in pages.enumerated() where j != i { p.resetZoom() }
            if !closed { loadNear() }
            activate()
        }
    }
}

private struct GalleryPager: UIViewRepresentable {
    let media: [MediaItem]
    let start: Int
    let startSeconds: Double
    @Binding var page: Int
    let closing: CloseSignal
    @Binding var fade: CGFloat
    let onClose: () -> Void
    let onTap: () -> Void

    func makeUIView(context: Context) -> PagerView {
        let pager = PagerView()
        let pages = media.enumerated().map { i, m -> GalleryPage in
            let z: GalleryPage = m.video ? VideoPage(url: m.url, startSeconds: i == start ? startSeconds : 0) : ZoomPage(url: m.url)
            z.onTap = { onTap() }
            z.onDismissProgress = { p in fade = 1 - min(0.8, p) }
            // stop the videos before the viewer goes (the slide-away animation lays out
            // again, which must not start playback anew)
            z.onDismiss = { [weak pager] in pager?.close(); onClose() }
            return z
        }
        pager.setPages(pages, start: start)
        pager.onPage = { i in page = i }
        closing.action = { [weak pager] in pager?.close() }
        return pager
    }

    func updateUIView(_ pager: PagerView, context: Context) {}
    static func dismantleUIView(_ pager: PagerView, coordinator: ()) { pager.close() }
}

/// A page of the full-screen viewer: callbacks for tap / close, and the
/// vertical "swipe to close" shared by pictures and videos.
class GalleryPage: UIView, UIGestureRecognizerDelegate {
    var onTap: (() -> Void)?
    var onDismiss: (() -> Void)?
    var onDismissProgress: ((CGFloat) -> Void)?
    fileprivate var dismissPan: UIPanGestureRecognizer!
    /// what moves with the finger while closing
    var movingView: UIView { self }

    func installDismissPan() {
        dismissPan = UIPanGestureRecognizer(target: self, action: #selector(dismissPanned(_:)))
        dismissPan.delegate = self
        addGestureRecognizer(dismissPan)
    }

    /// the page became / stopped being the one on screen
    func enter() {}
    func leave() {}
    /// the page is on screen or beside it / further away
    func setNear(_ near: Bool) {}
    func relayout() {}
    func resetZoom() {}
    /// may the close swipe start now (e.g. not while zoomed in the middle)
    func canStartDismiss(velocity v: CGPoint) -> Bool { true }

    @objc private func dismissPanned(_ g: UIPanGestureRecognizer) {
        let t = g.translation(in: self)
        switch g.state {
        case .changed:
            movingView.transform = CGAffineTransform(translationX: 0, y: t.y)
            onDismissProgress?(abs(t.y) / 500)
        case .ended, .cancelled:
            let v = g.velocity(in: self).y
            if abs(t.y) > 120 || abs(v) > 900 {
                UIView.animate(withDuration: 0.18, animations: {
                    self.movingView.transform = CGAffineTransform(translationX: 0, y: (t.y + v * 0.1) >= 0 ? self.bounds.height : -self.bounds.height)
                }) { _ in self.onDismiss?() }
            } else {
                UIView.animate(withDuration: 0.25, delay: 0, usingSpringWithDamping: 0.8, initialSpringVelocity: 0) {
                    self.movingView.transform = .identity
                }
                onDismissProgress?(0)
            }
        default: break
        }
    }

    override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
        guard g === dismissPan, let pan = g as? UIPanGestureRecognizer else { return super.gestureRecognizerShouldBegin(g) }
        let v = pan.velocity(in: self)
        guard abs(v.y) > abs(v.x) * 1.3 else { return false }   // horizontal: paging
        return canStartDismiss(velocity: v)
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { false }
}

/// One image: a zooming UIScrollView. Vertical drag past the edge closes.
final class ZoomPage: GalleryPage, UIScrollViewDelegate {
    let url: String
    private let zoom = UIScrollView()
    private let imageView = UIImageView()
    private let spinner = UIActivityIndicatorView(style: .large)
    private var task: Task<Void, Never>?
    /// an SVG is first shown smaller, and drawn sharp while its page is on screen
    private var sharpen: Task<Void, Never>?
    private var first: UIImage?
    private var loaded = false
    private var onScreen = false
    override var movingView: UIView { zoom }

    init(url: String) {
        self.url = url
        super.init(frame: .zero)
        zoom.delegate = self
        zoom.maximumZoomScale = 5
        zoom.minimumZoomScale = 1
        zoom.showsVerticalScrollIndicator = false
        zoom.showsHorizontalScrollIndicator = false
        zoom.contentInsetAdjustmentBehavior = .never
        zoom.decelerationRate = .fast
        addSubview(zoom)
        imageView.contentMode = .scaleAspectFit
        zoom.addSubview(imageView)
        spinner.color = .white
        addSubview(spinner)
        spinner.startAnimating()

        let double = UITapGestureRecognizer(target: self, action: #selector(doubleTap(_:)))
        double.numberOfTapsRequired = 2
        addGestureRecognizer(double)
        let single = UITapGestureRecognizer(target: self, action: #selector(singleTap))
        single.require(toFail: double)
        addGestureRecognizer(single)
        installDismissPan()
    }

    override func setNear(_ near: Bool) {
        if !near {
            task?.cancel()
            task = nil
            loaded = false
            first = nil
            imageView.image = nil
            spinner.startAnimating()
        } else if task == nil {
            task = Task { [weak self, url] in
                let img = await ImageLoader.shared.image(url, px: 2048, animated: true, opened: true)
                guard let self, !Task.isCancelled else { return }
                self.first = img
                self.loaded = true
                if img != nil { self.spinner.stopAnimating() }
                self.imageView.image = img
                self.relayout()
                self.sharpenIfShown()
            }
        }
    }

    override func enter() { onScreen = true; sharpenIfShown() }

    override func leave() {
        onScreen = false
        sharpen?.cancel()
        sharpen = nil
        // only the page on screen keeps a large bitmap (when closing, it slides away as it is)
        if imageView.image !== first, (superview as? PagerView)?.closed != true { imageView.image = first }
    }

    private func sharpenIfShown() {
        guard loaded, onScreen, sharpen == nil else { return }
        sharpen = Task { [weak self, url] in
            let img = await ImageLoader.shared.openedSVG(url, px: 2048, animated: true)
            guard let self, !Task.isCancelled else { return }
            self.spinner.stopAnimating()
            guard let img else { return }
            let empty = self.imageView.image == nil
            self.imageView.image = img
            // the same shape in the same place: zoom and position stay
            if empty { self.relayout() } else { self.limitZoom() }
        }
    }

    required init?(coder: NSCoder) { fatalError() }
    deinit { task?.cancel(); sharpen?.cancel() }

    private var laidOut: CGSize = .zero
    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.size != laidOut { laidOut = bounds.size; relayout() }
    }

    override func relayout() {
        zoom.frame = bounds
        spinner.center = CGPoint(x: bounds.midX, y: bounds.midY)
        zoom.zoomScale = 1
        guard let img = imageView.image, img.size.width > 0, bounds.width > 0 else { return }
        let s = min(bounds.width / img.size.width, bounds.height / img.size.height)
        let size = CGSize(width: img.size.width * s, height: img.size.height * s)
        imageView.frame = CGRect(origin: .zero, size: size)
        zoom.contentSize = size
        center()
        limitZoom()
    }

    /// allow zooming until the image's own pixels fill the screen, at least 3x
    private func limitZoom() {
        guard let img = imageView.image, img.size.width > 0, bounds.width > 0 else { return }
        let s = min(bounds.width / img.size.width, bounds.height / img.size.height)
        zoom.maximumZoomScale = max(3, min(8, 1 / s * 2))
    }

    override func resetZoom() { if zoom.zoomScale != 1 { zoom.setZoomScale(1, animated: false) } }

    private func center() {
        let w = imageView.frame.width, h = imageView.frame.height
        zoom.contentInset = UIEdgeInsets(top: max(0, (bounds.height - h) / 2), left: max(0, (bounds.width - w) / 2),
                                         bottom: max(0, (bounds.height - h) / 2), right: max(0, (bounds.width - w) / 2))
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { imageView }
    func scrollViewDidZoom(_ scrollView: UIScrollView) { center() }

    @objc private func singleTap() { onTap?() }

    @objc private func doubleTap(_ g: UITapGestureRecognizer) {
        if zoom.zoomScale > 1.01 {
            zoom.setZoomScale(1, animated: true)
        } else {
            let p = g.location(in: imageView)
            let scale: CGFloat = 2.5
            let w = zoom.bounds.width / scale, h = zoom.bounds.height / scale
            zoom.zoom(to: CGRect(x: p.x - w / 2, y: p.y - h / 2, width: w, height: h), animated: true)
        }
    }

    /// Vertical drag closes; while zoomed only when the image is at its top / bottom edge.
    override func canStartDismiss(velocity v: CGPoint) -> Bool {
        if zoom.zoomScale <= 1.01 { return true }
        let top = zoom.contentOffset.y <= -zoom.contentInset.top + 1
        let bottom = zoom.contentOffset.y >= zoom.contentSize.height - zoom.bounds.height + zoom.contentInset.bottom - 1
        return (v.y > 0 && top) || (v.y < 0 && bottom)
    }
}

/// Open Graph card for a link (title, site, image). Data comes from the Rust
/// core, which fetches and caches pages; this view re-asks on each change tick.
struct LinkCard: View {
    let url: String
    @EnvironmentObject var model: AppModel
    /// read from the cache when the row is made, so a cached card is there in
    /// the very first frame (no blank, no jump); the core fetched it ahead of time
    @State private var preview: LinkPreview?

    init(url: String) {
        self.url = url
        _preview = State(initialValue: AppModel.shared?.engine.linkPreview(url: url))
    }
    @State private var asked = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Group {
            if let p = preview {
                Button { if let u = URL(string: p.url) { openURL(u) } } label: {
                    if let post = p.post { XPostCard(post: post) } else { card(p) }
                }
                .buttonStyle(.plain)
            }
        }
        .onAppear(perform: load)
        .onCoreChange { if preview == nil { load() } }
    }

    private func load() {
        if let p = model.engine.linkPreview(url: url), p != preview { preview = p }
    }

    @ViewBuilder private func card(_ p: LinkPreview) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let img = p.image {
                Color(.tertiarySystemFill)
                    .frame(maxWidth: .infinity).frame(height: 130)
                    .overlay { OGImage(url: img) }
                    .clipped()
                    .contentShape(Rectangle())
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(p.site).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                if !p.title.isEmpty { Text(p.title).font(.footnote.bold()).foregroundStyle(.primary).lineLimit(2) }
                if !p.description.isEmpty { Text(p.description).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: 300)
        .background(Color(.secondarySystemBackground))
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color(.separator), lineWidth: 0.5))
    }
}

/// A post on X shown like the post itself (X's page has no text and an empty picture).
struct XPostCard: View {
    let post: SocialPost
    @ObservedObject private var settings = Settings.shared
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                RemoteImage(url: post.avatar, size: 40) { Color(.tertiarySystemFill) }.clipShape(Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text(post.name).font(.subheadline.bold()).lineLimit(1)
                    Text("@\(post.handle)" + (post.createdAt > 0 ? " · " + Self.date(post.createdAt) : ""))
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 4)
                Text("𝕏").font(.title3.bold()).foregroundStyle(.primary).accessibilityLabel("X")
            }
            if !post.text.isEmpty {
                Text(post.text).font(.system(size: max(13, settings.bodySize - 1))).foregroundStyle(.primary)
                    .lineLimit(12).fixedSize(horizontal: false, vertical: true)
            }
            if let photo = post.photo {
                Color(.tertiarySystemFill)
                    .frame(maxWidth: .infinity).frame(height: 160)
                    .overlay { OGImage(url: photo) }
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                    .contentShape(Rectangle())
            }
            HStack { Spacer(); Text("X で開く").font(.caption.bold()).foregroundStyle(.secondary) }
        }
        .padding(12)
        .frame(maxWidth: 340, alignment: .leading)
        .background(Color(.secondarySystemBackground))
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(Color(.separator), lineWidth: 0.5))
    }

    static func date(_ ts: UInt64) -> String {
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        f.dateFormat = L("yyyy年M月d日")
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
    }
}

private struct OGImage: View {
    let url: String
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale

    init(url: String) {
        self.url = url
        // already decoded: show it in the first frame
        _image = State(initialValue: ImageLoader.shared.cachedOrDisk(url, px: Int(300 * UIScreen.main.scale)))
    }
    var body: some View {
        GeometryReader { g in
            if let image {
                Image(uiImage: image).resizable().scaledToFill().frame(width: g.size.width, height: g.size.height).clipped()
            }
        }
        // clipping only hides the parts of the picture outside the frame; they would still take taps
        .allowsHitTesting(false)
        .task(id: url) { if image == nil { image = await ImageLoader.shared.image(url, px: Int(300 * scale)) } }
    }
}

/// Several quoted notes side by side: swipe sideways to see every one.
struct QuoteStrip: View {
    let quotes: [(String, [String])]
    let depth: Int
    /// every card is this tall; longer notes fade out at the bottom and open in full on tap
    static let cardHeight: CGFloat = 260

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .top, spacing: 8) {
                ForEach(Array(quotes.enumerated()), id: \.offset) { i, q in
                    QuoteCard(id: q.0, relays: q.1, depth: depth, height: Self.cardHeight)
                        // (a card takes the place of one hidden by muting: not with what that one had loaded)
                        .id(q.0)
                        .containerRelativeFrame(.horizontal) { w, _ in w * 0.86 }
                        .overlay(alignment: .topTrailing) {
                            Text("\(i + 1)/\(quotes.count)")
                                .font(.caption2.monospacedDigit())
                                .padding(.horizontal, 6).padding(.vertical, 2)
                                .background(Capsule().fill(.ultraThinMaterial))
                                .offset(x: -6, y: -8)
                                .accessibilityHidden(true)
                        }
                }
            }
            .scrollTargetLayout()
            .padding(.top, 8)
        }
        .frame(height: Self.cardHeight + 8)
        .scrollTargetBehavior(.viewAligned)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(L("引用 %@ 件", quotes.count)))
    }
}

/// Embedded quoted note (nostr:note / nevent), like other clients.
struct QuoteCard: View {
    let id: String
    let relays: [String]
    let depth: Int
    /// fixed card height (the sideways strip): longer notes are cut and fade out; tap opens the whole note
    var height: CGFloat? = nil
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote
    @State private var note: FeedRow?
    /// the core's names when `note` was read
    @State private var names: UInt64 = 0
    @State private var waited = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            // from the first frame when it is stored: a row measured before the note
            // was read could keep that height
            if let n = note ?? model.engine.quotedNote(id: id, relays: relays) {
                quoted(n).id(n.id)
            } else {
                HStack(spacing: 6) {
                    if waited {
                        Image(systemName: "questionmark.bubble").foregroundStyle(.secondary)
                        Text("引用先の投稿が見つかりません").font(.footnote).foregroundStyle(.secondary)
                    } else {
                        ProgressView().controlSize(.small)
                        Text("引用を読み込み中").font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
        }
        .modifier(CutToHeight(height: height.map { $0 - 20 }))
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground).opacity(0.6)))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color(.separator), lineWidth: 0.5))
        .contentShape(RoundedRectangle(cornerRadius: 12))
        .onTapGesture { openNote(id) }
        // a tap on an emoji opens the quoted post too
        .environment(\.openEmoji, nil)
        .onAppear(perform: load)
        // a name (the author's, or one in the text) may arrive after the note
        .onCoreChange { if note == nil || names != model.engine.namesVersion() { load() } }
        .task { try? await Task.sleep(for: .seconds(10)); if note == nil { waited = true } }
    }

    @ViewBuilder private func quoted(_ n: FeedRow) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                RemoteImage(url: n.picture, size: 22) {
                    Theme.color(for: n.pubkey).overlay(Text(String(n.author.prefix(1))).font(.system(size: 10, weight: .bold)).foregroundStyle(.white))
                }
                .clipShape(Circle())
                .onTapGesture { openProfile(n.pubkey) }
                Text(n.author).font(.system(size: settings.bodySize - 2, weight: .bold)).lineLimit(1)
                Spacer(minLength: 4)
                ProtectedMark(shown: n.protected)
                Text(TimeFormat.string(n.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
            }
            if let t = n.targetContent, n.target != nil, n.kind == 1 {
                Text(L("返信: %@", t)).font(.system(size: settings.bodySize - 3)).foregroundStyle(.secondary).lineLimit(1)
            }
            ContentWarningCover(id: n.id, reason: n.contentWarning) {
                RichContent(segments: n.segments, fontSize: settings.bodySize - 1, foreground: .primary, linkColor: Theme.accent, depth: depth + 1)
                    .lineLimit(12)
            }
        }
    }

    private func load() {
        let v = model.engine.namesVersion()
        if v != names { names = v }
        if let n = model.engine.quotedNote(id: id, relays: relays), n != note { note = n }
    }
}

/// Lays the content out at its own height, then shows only the top `height` points, fading the bottom edge.
private struct CutToHeight: ViewModifier {
    let height: CGFloat?

    func body(content: Content) -> some View {
        if let height {
            content
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .topLeading)
                .clipped()
                .mask(LinearGradient(stops: [.init(color: .black, location: 0), .init(color: .black, location: 1 - 28 / height), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
        } else {
            content
        }
    }
}

/// Card for an addressable event (naddr): kind, title, summary, author.
struct AddrCard: View {
    let kind: UInt32
    let pubkey: String
    let identifier: String
    let relays: [String]
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openNote) private var openNote
    @Environment(\.openProfile) private var openProfile
    @State private var ev: AddrEvent?
    @State private var emojiSet: EmojiSetTarget?
    @State private var waited = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: icon).foregroundStyle(Theme.accent)
                Text(kindName).font(.caption.bold()).foregroundStyle(.secondary)
                Spacer()
            }
            if let e = ev {
                Text(e.title).font(.system(size: settings.bodySize, weight: .bold)).lineLimit(2)
                    // or a tap here goes to the author right below
                    .onTapGesture(perform: open)
                if !e.summary.isEmpty {
                    Text(e.summary).font(.system(size: settings.bodySize - 2)).foregroundStyle(.secondary).lineLimit(3)
                }
                HStack(spacing: 6) {
                    RemoteImage(url: e.picture, size: 18) { Theme.color(for: e.pubkey) }.clipShape(Circle())
                    Text(e.author).font(.caption).lineLimit(1)
                    Text("· " + TimeFormat.absolute(e.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
                .onTapGesture { openProfile(e.pubkey) }
            } else if waited {
                Text(L("%@（見つかりません）", identifier)).font(.footnote).foregroundStyle(.secondary).lineLimit(2)
            } else {
                HStack(spacing: 6) { ProgressView().controlSize(.small); Text(identifier).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground).opacity(0.6)))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color(.separator), lineWidth: 0.5))
        .contentShape(RoundedRectangle(cornerRadius: 12))
        .onTapGesture(perform: open)
        .sheet(item: $emojiSet) { EmojiSetSheet(target: $0).environmentObject(model).environmentObject(settings) }
        .onAppear(perform: load)
        .onCoreChange { if ev == nil { load() } }
        .task { try? await Task.sleep(for: .seconds(10)); if ev == nil { waited = true } }
    }

    private func open() {
        if kind == 30030 {
            emojiSet = EmojiSetTarget(address: "\(kind):\(pubkey):\(identifier)", relays: relays)
        } else if let e = ev {
            openNote(e.id)
        }
    }

    private func load() {
        if let e = model.engine.addressable(kind: kind, pubkey: pubkey, identifier: identifier, relays: relays) { ev = e }
    }

    private var kindName: String {
        switch kind {
        case 30023: return L("記事（kind 30023）")
        case 30024: return L("下書き（kind 30024）")
        case 30030: return L("絵文字セット（kind 30030）")
        case 30311: return L("ライブ配信（kind 30311）")
        case 31922, 31923: return L("カレンダー（kind %@）", kind)
        case 30402: return L("出品（kind 30402）")
        case 30078: return L("アプリのデータ（kind 30078）")
        default: return "kind \(kind)"
        }
    }

    private var icon: String {
        switch kind {
        case 30023, 30024: return "doc.richtext"
        case 30030: return "face.smiling"
        case 30311: return "dot.radiowaves.left.and.right"
        case 31922, 31923: return "calendar"
        case 30078: return "music.note.list"
        default: return "square.stack.3d.up"
        }
    }
}
