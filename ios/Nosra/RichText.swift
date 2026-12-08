import SwiftUI
import UIKit

/// Renders Rust-parsed segments: inline text/links/mentions/hashtags/custom
/// emoji in one Text, and images below it as thumbnails.
struct RichContent: View {
    let segments: [Segment]
    let fontSize: CGFloat
    let foreground: Color
    let linkColor: Color

    var body: some View {
        let images = segments.compactMap { if case let .image(url) = $0 { return url } else { return nil } }
        VStack(alignment: .leading, spacing: 6) {
            if hasText {
                InlineText(segments: segments, fontSize: fontSize, foreground: foreground, linkColor: linkColor)
            }
            ForEach(images.prefix(4), id: \.self) { url in
                InlineImage(url: url)
            }
        }
    }

    private var hasText: Bool {
        segments.contains {
            switch $0 {
            case .image: return false
            case let .text(t): return !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            default: return true
            }
        }
    }
}

/// One Text built from segments. Custom emoji are drawn as inline images once loaded.
struct InlineText: View {
    let segments: [Segment]
    let fontSize: CGFloat
    let foreground: Color
    let linkColor: Color
    @State private var emoji: [String: UIImage] = [:]
    @Environment(\.displayScale) private var scale

    var body: some View {
        build()
            .font(.system(size: fontSize))
            .foregroundStyle(foreground)
            .tint(linkColor)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
            .task(id: emojiURLs) {
                let px = Int(fontSize * 1.3 * scale)
                for url in emojiURLs where emoji[url] == nil {
                    if let img = await ImageLoader.shared.image(url, px: px) { emoji[url] = img }
                }
            }
    }

    private var emojiURLs: [String] {
        segments.compactMap { if case let .emoji(_, url) = $0 { return url } else { return nil } }
    }

    private func build() -> Text {
        var t = Text("")
        for (i, s) in segments.enumerated() {
            switch s {
            case let .text(text):
                // drop the newline right before a trailing image
                let trimmed = isOnlyImagesAfter(i) ? text.trimmingCharacters(in: .whitespacesAndNewlines) : text
                t = t + Text(trimmed)
            case let .link(url):
                var a = AttributedString(shortURL(url))
                a.link = URL(string: url)
                t = t + Text(a).foregroundColor(linkColor)
            case .image:
                break
            case let .emoji(code, url):
                if let img = emoji[url] {
                    let h = fontSize * 1.3
                    let w = img.size.height > 0 ? h * img.size.width / img.size.height : h
                    t = t + Text(Image(uiImage: resized(img, w: w, h: h))).baselineOffset(-fontSize * 0.25)
                } else {
                    t = t + Text(":\(code):").foregroundColor(.secondary)
                }
            case let .mention(_, label):
                t = t + Text("@\(label)").foregroundColor(linkColor).bold()
            case let .quote(id):
                t = t + Text("📝note:\(id.prefix(8))").foregroundColor(linkColor)
            case let .hashtag(tag):
                t = t + Text("#\(tag)").foregroundColor(linkColor)
            }
        }
        return t
    }

    private func isOnlyImagesAfter(_ i: Int) -> Bool {
        let rest = segments.dropFirst(i + 1)
        return !rest.isEmpty && rest.allSatisfy { if case .image = $0 { return true } else { return false } }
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
struct InlineImage: View {
    let url: String
    @State private var image: UIImage?
    @State private var failed = false
    @State private var showFull = false
    @Environment(\.displayScale) private var scale

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image).resizable().scaledToFit()
                    .frame(maxWidth: 240, maxHeight: 240, alignment: .leading)
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                    .onTapGesture { showFull = true }
            } else if failed {
                Link(destination: URL(string: url) ?? URL(string: "about:blank")!) {
                    Label("画像を開けませんでした", systemImage: "photo").font(.caption)
                }
            } else {
                RoundedRectangle(cornerRadius: 10).fill(Color(.tertiarySystemFill)).frame(width: 200, height: 140)
                    .overlay(ProgressView())
            }
        }
        .task(id: url) {
            image = await ImageLoader.shared.image(url, px: Int(240 * scale))
            failed = image == nil
        }
        .fullScreenCover(isPresented: $showFull) { FullImage(url: url) }
    }
}

struct FullImage: View {
    let url: String
    @Environment(\.dismiss) private var dismiss
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let image { Image(uiImage: image).resizable().scaledToFit() } else { ProgressView() }
        }
        .onTapGesture { dismiss() }
        .task { image = await ImageLoader.shared.image(url, px: 2048) }
    }
}
