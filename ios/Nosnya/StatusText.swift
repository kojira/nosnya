import SwiftUI
import UIKit

/// The text of a NIP-38 status with its custom emoji, which are as high as the line: it
/// stays as high before they are loaded, without them and with wide ones. Until an emoji
/// is there its `:name:` is shown, as in the text of a post, and the picture is the same.
/// The font is the caller's; `uiFont` is the same one, to measure with.
struct StatusText: View {
    let text: String
    /// empty when `text` has no custom emoji
    let segments: [Segment]
    let uiFont: UIFont
    /// at most this many lines; nil: all of it
    var lines: Int? = 1
    @ObservedObject private var settings = Settings.shared
    @State private var loaded: [String: UIImage] = [:]
    @Environment(\.displayScale) private var scale

    var body: some View {
        if segments.isEmpty {
            Text(verbatim: text).lineLimit(lines)
        } else {
            let shown = shown
            let urls = Self.emojiURLs(shown)
            Group {
                if lines == 1 {
                    drawn(shown).lineLimit(1).frame(height: (uiFont.lineHeight * scale).rounded(.up) / scale)
                } else if lines == nil {
                    drawn(shown)
                } else {
                    // as high as with the names, so that nothing below moves when the pictures come
                    Text(verbatim: Self.named(shown)).lineLimit(lines).hidden()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlay(alignment: .topLeading) { drawn(shown).lineLimit(lines).fixedSize(horizontal: false, vertical: true) }
                }
            }
                .accessibilityLabel(Self.spoken(segments))
                .task(id: urls) { await load(urls) }
        }
    }

    /// The size the emoji of posts are kept in, so that one loaded there is not loaded again.
    private var px: Int { Int(settings.bodySize * 1.3 * scale) }

    private func load(_ urls: [String]) async {
        let px = px
        await withTaskGroup(of: (String, UIImage?).self) { group in
            for url in urls where loaded[url] == nil {
                group.addTask { (url, await ImageLoader.shared.image(url, px: px)) }
            }
            for await (url, image) in group { if let image { loaded[url] = image } }
        }
    }

    /// As much as there can be room for: nothing is loaded for what is cut off.
    private var shown: [Segment] {
        guard let lines else { return segments }
        var left = UIScreen.main.bounds.width * CGFloat(lines)
        for (i, s) in segments.enumerated() {
            if case let .text(t) = s {
                left -= (t as NSString).size(withAttributes: [.font: uiFont]).width
            } else {
                left -= uiFont.lineHeight
            }
            if left < 0 { return segments[...i] + (i + 1 < segments.count ? [.text(text: "…")] : []) }
        }
        return segments
    }

    private func drawn(_ segments: [Segment]) -> Text {
        segments.reduce(Text(verbatim: "")) { line, s in
            switch s {
            case let .text(t): return line + Text(verbatim: t)
            case let .emoji(name, url):
                guard let image = (loaded[url] ?? ImageLoader.shared.cached(url, px: px)).flatMap(fitted) else { return line + Text(verbatim: ":\(name):") }
                return line + Text(Image(uiImage: image)).baselineOffset(lines == 1 ? uiFont.descender : uiFont.descender / 2)
            default: return line
            }
        }
    }

    /// The same bitmap, as high as the line. With more lines than one only as high as the
    /// letters: a higher one pushes the lines apart.
    private func fitted(_ image: UIImage) -> UIImage? {
        let height = lines == 1 ? uiFont.lineHeight : uiFont.ascender
        return image.cgImage.map { UIImage(cgImage: $0, scale: CGFloat($0.height) / height, orientation: .up) }
    }

    private static func named(_ segments: [Segment]) -> String {
        segments.map {
            switch $0 {
            case let .text(t): t
            case let .emoji(name, _): ":\(name):"
            default: ""
            }
        }.joined()
    }

    private static func emojiURLs(_ segments: [Segment]) -> [String] {
        var seen = Set<String>()
        return segments.compactMap { if case let .emoji(_, url) = $0, seen.insert(url).inserted { url } else { nil } }
    }

    /// With the names of the emoji, for VoiceOver.
    static func spoken(_ segments: [Segment]) -> String {
        segments.map {
            switch $0 {
            case let .text(t): t
            case let .emoji(name, _): " \(name) "
            default: ""
            }
        }.joined()
    }
}
