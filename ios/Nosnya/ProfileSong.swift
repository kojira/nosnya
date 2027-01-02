import SwiftUI

/// The song of a profile (NIP-38) as it was when its sheet was opened.
struct SongDetail: Identifiable {
    let id = UUID()
    let song: String
    /// `song` with its custom emoji; empty when it has none
    let segments: [Segment]
    let page: URL?
    let cover: String?
    /// why this device found no cover for our own song
    var missing: CoverMissing?
}

/// The song on a profile, with its cover in the place of ♪ when there is one.
/// The place is taken before the cover is there. A tap opens its sheet.
struct ProfileSong: View {
    let detail: SongDetail
    let open: (SongDetail) -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button { open(detail) } label: {
            row.padding(.vertical, detail.cover == nil ? 4 : 6)
                .frame(minWidth: 44, minHeight: 36, alignment: .topLeading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L("聴いている曲：%@", detail.segments.isEmpty ? detail.song : StatusText.spoken(detail.segments)))
        .accessibilityHint(L("曲の詳細を開く"))
    }

    @ViewBuilder private var row: some View {
        if let cover = detail.cover {
            HStack(spacing: 8) {
                RemoteImage(url: cover, size: SongCover.rowSize) {
                    Image(systemName: "music.note").font(.system(size: 14)).foregroundStyle(.secondary)
                        .frame(width: SongCover.rowSize, height: SongCover.rowSize).background(Color(.tertiarySystemFill))
                }
                .clipShape(RoundedRectangle(cornerRadius: 5))
                title.font(.footnote).foregroundStyle(.secondary)
            }
        } else {
            Label { title } icon: { Image(systemName: "music.note") }.font(.footnote).foregroundStyle(.secondary)
        }
    }

    private var title: some View {
        StatusText(text: detail.song, segments: detail.segments, uiFont: .preferred(.footnote, at: typeSize), lines: 2)
    }
}

/// The song of a profile, large: its cover, its whole text and a button to its page.
struct SongSheet: View {
    let detail: SongDetail
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            GeometryReader { g in
                ScrollView {
                    VStack(spacing: 20) {
                        // smaller on a low screen, so that the text below is seen too
                        SongCover(url: detail.cover, side: max(0, min(g.size.width - 48, g.size.height * 0.66)))
                        if let missing = detail.missing {
                            Text(missing == .notFound ? L("Apple Music で見つかりませんでした") : L("Apple に問い合わせできませんでした"))
                                .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                        }
                        if detail.segments.isEmpty {
                            SelectableTitle(text: detail.song)
                        } else {
                            StatusText(text: detail.song, segments: detail.segments, uiFont: .preferred(.title3, at: typeSize), lines: nil)
                                .font(.title3.bold()).multilineTextAlignment(.center).textSelection(.enabled)
                        }
                        if let page = detail.page { pageButton(page) }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 24)
                    .padding(.bottom, 24)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button(L("閉じる")) { dismiss() } } }
        }
        .presentationDetents([typeSize.isAccessibilitySize ? .large : .fraction(0.8)])
        .presentationDragIndicator(.visible)
    }

    private func pageButton(_ page: URL) -> some View {
        let host = page.host() ?? ""
        let apple = host == "music.apple.com"
        return Button { openURL(page) } label: {
            VStack(spacing: 2) {
                Text(apple ? L("Apple Music で開く") : L("曲のページを開く")).font(.body.bold())
                // the end of a host name says whose it is
                if !apple { Text(host).font(.footnote).lineLimit(1).truncationMode(.head) }
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered).buttonBorderShape(.roundedRectangle(radius: 16)).controlSize(.large).tint(Theme.accent)
        .accessibilityAddTraits(.isLink)
    }
}

/// The cover in a square of `side`: the small picture of the row until the large one is there,
/// ♪ when there is none.
struct SongCover: View {
    static let rowSize: CGFloat = 32
    let url: String?
    let side: CGFloat
    @State private var small: UIImage?
    @State private var large: UIImage?
    @Environment(\.displayScale) private var scale

    var body: some View {
        Color(.systemGray5)
            .frame(width: side, height: side)
            .overlay {
                if let image = large ?? small ?? url.flatMap({ ImageLoader.shared.cached($0, px: rowPx) }) {
                    Image(uiImage: image).resizable().scaledToFill().frame(width: side, height: side)
                } else {
                    Image(systemName: "music.note").font(.system(size: side * 0.3)).foregroundStyle(.secondary)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 16))
            .accessibilityHidden(true)
            .task { if let url { small = await ImageLoader.shared.image(url, px: rowPx) } }
            .task {
                guard let url else { return }
                let larger = songCoverLarge(url: url)
                large = await ImageLoader.shared.image(larger, px: 1200, patient: false)
                // the row's picture is kept only as small as the row shows it
                if large == nil, larger != url, !Task.isCancelled { large = await ImageLoader.shared.image(url, px: 1200, patient: false) }
            }
    }

    private var rowPx: Int { Int(Self.rowSize * scale) }
}

extension UIFont {
    /// SwiftUI's font of this style at this text size
    static func preferred(_ style: TextStyle, at size: DynamicTypeSize) -> UIFont {
        preferredFont(forTextStyle: style, compatibleWith: UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size)))
    }
}

/// Text of which a part can be selected (SwiftUI's `textSelection` only copies all of it).
private struct SelectableTitle: UIViewRepresentable {
    let text: String

    func makeUIView(context: Context) -> UITextView {
        let v = UITextView()
        v.isEditable = false
        v.isScrollEnabled = false
        v.backgroundColor = .clear
        v.textColor = .label
        v.textAlignment = .center
        v.textContainerInset = .zero
        v.textContainer.lineFragmentPadding = 0
        return v
    }

    func updateUIView(_ v: UITextView, context: Context) {
        if v.text != text { v.text = text }
        let base = UIFont.preferred(.title3, at: context.environment.dynamicTypeSize)
        let font = UIFont.systemFont(ofSize: base.pointSize, weight: .bold)
        if v.font != font { v.font = font }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height)
    }
}
