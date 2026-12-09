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

    private var quotes: [(String, [String])] {
        depth > 0 ? [] : segments.compactMap { if case let .quote(id, relays) = $0 { return (id, relays) } else { return nil } }
    }

    var body: some View {
        let images = segments.compactMap { if case let .image(url) = $0 { return url } else { return nil } }
        let links = segments.compactMap { if case let .link(url) = $0 { return url } else { return nil } }
        VStack(alignment: .leading, spacing: 6) {
            if hasText {
                InlineText(segments: trimmedForQuotes, showQuoteInline: depth > 0, fontSize: fontSize, foreground: foreground, linkColor: linkColor)
            }
            ForEach(images.prefix(4), id: \.self) { url in
                InlineImage(url: url)
            }
            // one card for the first link, like most clients
            if settings.linkPreviews, images.isEmpty, let first = links.first {
                LinkCard(url: first)
            }
            ForEach(Array(quotes.prefix(2).enumerated()), id: \.offset) { _, q in
                QuoteCard(id: q.0, relays: q.1, depth: depth)
            }
        }
    }

    /// drop the line break that only separated the text from a quote card
    private var trimmedForQuotes: [Segment] {
        guard depth == 0, !quotes.isEmpty else { return segments }
        var out = segments.filter { if case .quote = $0 { return false } else { return true } }
        if case let .text(t)? = out.last {
            let tt = t.trimmingCharacters(in: .whitespacesAndNewlines)
            if tt.isEmpty { out.removeLast() } else { out[out.count - 1] = .text(text: tt) }
        }
        return out
    }

    private var hasText: Bool {
        segments.contains {
            switch $0 {
            case .image: return false
            case .quote: return depth > 0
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

    var body: some View {
        build()
            .font(.system(size: fontSize))
            .foregroundStyle(foreground)
            .tint(linkColor)
            .textSelection(.enabled)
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
            case let .quote(id, _):
                if showQuoteInline { t = t + Text("note:\(id.prefix(8))…").foregroundColor(linkColor) }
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

/// Open Graph card for a link (title, site, image). Data comes from the Rust
/// core, which fetches and caches pages; this view re-asks on each change tick.
struct LinkCard: View {
    let url: String
    @EnvironmentObject var model: AppModel
    @State private var preview: LinkPreview?
    @State private var asked = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Group {
            if let p = preview {
                Button { if let u = URL(string: p.url) { openURL(u) } } label: { card(p) }
                    .buttonStyle(.plain)
            }
        }
        .onAppear(perform: load)
        .onChange(of: model.tick) { _, _ in if preview == nil { load() } }
    }

    private func load() {
        if let p = model.engine.linkPreview(url: url) { preview = p }
    }

    @ViewBuilder private func card(_ p: LinkPreview) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let img = p.image {
                Color(.tertiarySystemFill)
                    .frame(maxWidth: .infinity).frame(height: 130)
                    .overlay { OGImage(url: img) }
                    .clipped()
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

private struct OGImage: View {
    let url: String
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale
    var body: some View {
        GeometryReader { g in
            if let image {
                Image(uiImage: image).resizable().scaledToFill().frame(width: g.size.width, height: g.size.height).clipped()
            }
        }
        .task(id: url) { image = await ImageLoader.shared.image(url, px: Int(300 * scale)) }
    }
}

/// Embedded quoted note (nostr:note / nevent), like other clients.
struct QuoteCard: View {
    let id: String
    let relays: [String]
    let depth: Int
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote
    @State private var note: FeedRow?
    @State private var waited = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let n = note {
                HStack(spacing: 8) {
                    RemoteImage(url: n.picture, size: 22) {
                        Theme.color(for: n.pubkey).overlay(Text(String(n.author.prefix(1))).font(.system(size: 10, weight: .bold)).foregroundStyle(.white))
                    }
                    .clipShape(Circle())
                    .onTapGesture { openProfile(n.pubkey) }
                    Text(n.author).font(.system(size: settings.bodySize - 2, weight: .bold)).lineLimit(1)
                    Spacer(minLength: 4)
                    Text(TimeFormat.string(n.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
                }
                if let t = n.targetContent, n.target != nil, n.kind == 1 {
                    Text("返信: \(t)").font(.system(size: settings.bodySize - 3)).foregroundStyle(.secondary).lineLimit(1)
                }
                RichContent(segments: n.segments, fontSize: settings.bodySize - 1, foreground: .primary, linkColor: Theme.accent, depth: depth + 1)
                    .lineLimit(12)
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
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground).opacity(0.6)))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Color(.separator), lineWidth: 0.5))
        .contentShape(RoundedRectangle(cornerRadius: 12))
        .onTapGesture { openNote(id) }
        .onAppear(perform: load)
        .onChange(of: model.tick) { _, _ in if note == nil { load() } }
        .task { try? await Task.sleep(for: .seconds(10)); if note == nil { waited = true } }
    }

    private func load() {
        if let n = model.engine.quotedNote(id: id, relays: relays) { note = n }
    }
}
