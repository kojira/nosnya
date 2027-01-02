import SwiftUI

/// Opens the sheet of a song shown next to a name: whose it is, the id of its event, and the line as shown.
struct OpenSongAction {
    let open: (_ pubkey: String, _ event: String, _ line: String) -> Void
    func callAsFunction(_ pubkey: String, event: String, line: String) { open(pubkey, event, line) }
}

private struct OpenSongKey: EnvironmentKey {
    static let defaultValue = OpenSongAction { _, _, _ in }
}

extension EnvironmentValues {
    var openSong: OpenSongAction {
        get { self[OpenSongKey.self] }
        set { self[OpenSongKey.self] = newValue }
    }
}

extension View {
    /// The one song sheet of a screen with posts: it stays when the row it was opened from goes away.
    func songSheet() -> some View { modifier(SongSheetHost()) }

    /// "Open song details" among the VoiceOver actions of a post whose writer is listening to a song.
    func songAction(_ pubkey: String, event: String?, line: String?) -> some View {
        modifier(SongAction(pubkey: pubkey, event: event, line: line))
    }
}

private struct SongSheetHost: ViewModifier {
    private struct Opened: Identifiable {
        let pubkey: String
        let detail: SongDetail
        /// muted already when it was opened: no reason to close it
        let muted: Bool
        var id: UUID { detail.id }
    }

    @EnvironmentObject private var model: AppModel
    @State private var opened: Opened?

    func body(content: Content) -> some View {
        content
            .environment(\.openSong, OpenSongAction { pubkey, event, line in
                let s = model.engine.songOfStatus(event: event, line: line)
                let detail = SongDetail(song: s.song, segments: s.segments, page: s.page.flatMap(URL.init(string:)), cover: s.cover, missing: s.coverMissing)
                opened = Opened(pubkey: pubkey, detail: detail, muted: model.engine.isSongMuted(pubkey: pubkey, song: s.song))
            })
            .sheet(item: $opened) { SongSheet(detail: $0.detail) }
            .onCoreChange {
                // it keeps the song it was opened with, also when that ends or another one starts
                if let o = opened, !o.muted, model.engine.isSongMuted(pubkey: o.pubkey, song: o.detail.song) { opened = nil }
            }
    }
}

private struct SongAction: ViewModifier {
    let pubkey: String
    let event: String?
    let line: String?
    @Environment(\.openSong) private var openSong

    func body(content: Content) -> some View {
        content.accessibilityActions {
            if let event, let line { Button(L("曲の詳細を開く")) { openSong(pubkey, event: event, line: line) } }
        }
    }
}

/// What whoever wrote a post is listening to, or their general status. On a line that
/// is there anyway, so a row stays as high when it comes or goes. A song opens its sheet.
struct StatusLine: View {
    let text: String
    /// `text` with its custom emoji; empty when it has none
    let segments: [Segment]
    /// the event of the song; nil for a general status, which is no button
    let song: String?
    let pubkey: String
    /// font size of the name on the same line
    var nameSize: CGFloat = Self.size
    /// how far the area to press reaches over and under that line: never onto the text of the post
    var above: CGFloat = 8
    var below: CGFloat = 2
    /// false inside a button, which is one element for VoiceOver
    var spoken = true
    @Environment(\.openSong) private var openSong
    @Environment(\.openEmoji) private var openEmoji

    private static let size: CGFloat = 11

    var body: some View {
        if let song {
            let area = area
            line
                .accessibilityAddTraits(spoken ? .isButton : [])
                .accessibilityAction { openSong(pubkey, event: song, line: text) }
                .accessibilityHint(spoken ? L("曲の詳細を開く") : "")
                .overlay {
                    ExactTap(action: { openSong(pubkey, event: song, line: text) }, hold: showEmoji)
                        .padding(EdgeInsets(top: -area.top, leading: -area.leading, bottom: -area.bottom, trailing: -area.trailing))
                        .accessibilityHidden(true)
                }
                .modifier(ShowEmojiAction(open: showEmoji))
        } else if let showEmoji {
            line
                .overlay { ExactTap(action: showEmoji, hold: showEmoji).accessibilityHidden(true) }
                .modifier(ShowEmojiAction(open: showEmoji))
        } else {
            line
        }
    }

    /// Shows the emoji of the status large; nil without any, and in timelines.
    private var showEmoji: (() -> Void)? {
        let emojis = InlineText.customEmoji(segments)
        guard let openEmoji, !emojis.isEmpty else { return nil }
        return { openEmoji(emojis) }
    }

    private var line: some View {
        StatusText(text: text, segments: segments, uiFont: .systemFont(ofSize: Self.size))
            .font(.system(size: Self.size)).foregroundStyle(Color.secondary)
    }

    private var area: EdgeInsets {
        let rest = max(0, UIFont.boldSystemFont(ofSize: nameSize).lineHeight - UIFont.systemFont(ofSize: Self.size).lineHeight) / 2
        return EdgeInsets(top: rest + above, leading: 3, bottom: rest + below, trailing: 10)
    }
}

/// Takes taps on itself only. `onTapGesture` also takes those some points around it,
/// which here are meant for the name, the post above or the text below.
private struct ExactTap: UIViewRepresentable {
    let action: () -> Void
    /// for a long press
    var hold: (() -> Void)?

    final class Coordinator: NSObject {
        var action: () -> Void = {}
        var hold: (() -> Void)?
        @objc func tapped() { action() }
        @objc func held(_ press: UILongPressGestureRecognizer) { if press.state == .began { hold?() } }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.addGestureRecognizer(UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped)))
        if hold != nil { view.addGestureRecognizer(UILongPressGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.held))) }
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        context.coordinator.action = action
        context.coordinator.hold = hold
    }
}
