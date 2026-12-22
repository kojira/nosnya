import SwiftUI

/// Rules for folding long posts: up to `shown` lines, then "Show more". When
/// opening would add only `spare` lines or fewer, everything is shown at once.
enum TextFold {
    static let shown = 12
    static let spare = 2
    static var most: Int { shown + spare }

    /// More than this never fits in `most` lines, in characters of ordinary text.
    private static let maxWeight = 3000
    /// Characters that fit in a line even in a narrow bubble with large text.
    private static let narrowLine = 10

    /// posts the user opened; kept until the app quits
    @MainActor static var opened: Set<String> = []

    /// Rough width of a segment, in characters.
    private static func weight(_ s: Segment) -> Int {
        switch s {
        case let .text(t): return t.utf8.count
        case let .link(url): return min(url.utf8.count, 40)
        case .emoji: return 8
        case let .mention(_, label): return label.utf8.count + 1
        case let .hashtag(tag): return tag.utf8.count + 1
        case .quote, .addr: return 13
        case .image, .video, .song: return 0
        }
    }

    /// True when the text is certain to need no folding, without laying it out.
    static func isShort(_ segments: [Segment]) -> Bool {
        var w = 0, lines = 1
        for s in segments {
            w += weight(s)
            if w > narrowLine * most { return false }
            if case let .text(t) = s { lines += t.utf8.reduce(0) { $1 == 10 ? $0 + 1 : $0 } }
        }
        return lines + w / narrowLine <= most
    }

    /// Drops what is certain to lie below the last visible line, so that a huge post
    /// costs no more than a long one. `cut` tells whether anything was dropped.
    static func cut(_ segments: [Segment], lines maxLines: Int = most) -> (segments: [Segment], cut: Bool) {
        var out: [Segment] = [], left = maxWeight, breaks = 0
        for s in segments {
            guard case let .text(t) = s else {
                let w = weight(s)
                if w > left { return (out, true) }
                left -= w
                out.append(s)
                continue
            }
            var end = t.startIndex
            while end < t.endIndex {
                let ch = t[end]
                if ch.isNewline {
                    breaks += 1
                    if breaks >= maxLines, !blank(t[end...], segments, after: out.count) { return (out + [.text(text: String(t[..<end]))], true) }
                }
                if left == 0 { return (out + [.text(text: String(t[..<end]))], true) }
                left -= 1
                end = t.index(after: end)
            }
            out.append(s)
        }
        return (out, false)
    }

    /// nothing visible in the rest of the text
    private static func blank(_ rest: Substring, _ segments: [Segment], after i: Int) -> Bool {
        rest.allSatisfy(\.isWhitespace) && segments.dropFirst(i + 1).allSatisfy {
            switch $0 {
            case .image, .video, .song: return true
            case let .text(t): return t.allSatisfy(\.isWhitespace)
            default: return false
            }
        }
    }
}

/// The text of a post, folded when long.
struct FoldedText: View {
    let id: String
    let segments: [Segment]
    let fontSize: CGFloat
    let foreground: Color
    let linkColor: Color
    let showQuoteInline: Bool
    @State private var open: Bool

    init(id: String, segments: [Segment], showQuoteInline: Bool, fontSize: CGFloat, foreground: Color, linkColor: Color) {
        self.showQuoteInline = showQuoteInline
        self.id = id; self.segments = segments; self.fontSize = fontSize
        self.foreground = foreground; self.linkColor = linkColor
        _open = State(initialValue: TextFold.opened.contains(id))
    }

    var body: some View {
        if TextFold.isShort(segments) {
            text(segments)
        } else if open {
            VStack(alignment: .leading, spacing: 4) {
                text(segments)
                button("続きを閉じる", "chevron.up")
            }
        } else {
            let head = TextFold.cut(segments)
            if head.cut {
                folded(head.segments)
            } else {
                // decided while laying out, so the row has its final height from the start
                FitLines {
                    limited(head.segments, TextFold.most).hidden().accessibilityHidden(true).allowsHitTesting(false)
                    ViewThatFits(in: .vertical) {
                        text(head.segments)
                        folded(head.segments)
                    }
                }
            }
        }
    }

    private func text(_ s: [Segment]) -> some View {
        InlineText(segments: s, showQuoteInline: showQuoteInline, fontSize: fontSize, foreground: foreground, linkColor: linkColor)
    }

    /// Emoji-only lines are drawn as rows of tiles, which a line limit does not count: limit the height there.
    @ViewBuilder private func limited(_ s: [Segment], _ lines: Int) -> some View {
        if InlineText.splitLines(s).contains(where: InlineText.isEmojiOnly) {
            MaxHeight(height: CGFloat(lines) * fontSize * 1.3) { text(s) }.clipped()
        } else {
            text(s).lineLimit(lines)
        }
    }

    private func folded(_ s: [Segment]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            limited(TextFold.cut(s, lines: TextFold.shown).segments, TextFold.shown)
            button("続きを見る", "chevron.down")
        }
    }

    private func button(_ title: LocalizedStringKey, _ icon: String) -> some View {
        Button {
            open.toggle()
            if open { TextFold.opened.insert(id) } else { TextFold.opened.remove(id) }
        } label: {
            HStack(spacing: 4) { Text(title); Image(systemName: icon).imageScale(.small).accessibilityHidden(true) }
                .font(.system(size: fontSize - 2, weight: .semibold))
                .foregroundStyle(linkColor)
                .padding(.vertical, 5).contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
    }
}

/// The content at its own height, or the top `height` points of it.
private struct MaxHeight: Layout {
    let height: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let s = subviews[0].sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        return CGSize(width: s.width, height: min(s.height, height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}

/// Offers the second view the height of the first one (the same text, limited in lines).
private struct FitLines: Layout {
    private func offer(_ width: CGFloat?, _ subviews: Subviews) -> ProposedViewSize {
        ProposedViewSize(width: width, height: subviews[0].sizeThatFits(ProposedViewSize(width: width, height: nil)).height + 0.5)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews[1].sizeThatFits(offer(proposal.width, subviews))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let p = offer(proposal.width ?? bounds.width, subviews)
        subviews[0].place(at: bounds.origin, proposal: p)
        subviews[1].place(at: bounds.origin, proposal: p)
    }
}
