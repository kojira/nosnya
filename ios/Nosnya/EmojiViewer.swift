import SwiftUI

/// Shows custom emoji large. Set on the opened post only: elsewhere a tap opens the post.
struct OpenEmojiAction {
    let open: ([CustomEmoji]) -> Void
    func callAsFunction(_ emojis: [CustomEmoji]) { open(emojis) }
}

private struct OpenEmojiKey: EnvironmentKey {
    static let defaultValue: OpenEmojiAction? = nil
}

extension EnvironmentValues {
    var openEmoji: OpenEmojiAction? {
        get { self[OpenEmojiKey.self] }
        set { self[OpenEmojiKey.self] = newValue }
    }
}

/// On the emoji of a text, so that they are found again once it is laid out.
@available(iOS 18, *)
struct EmojiMark: TextAttribute {
    let emoji: CustomEmoji
}

/// Makes the emoji in a text open large. Only the emoji take taps: links and the
/// selection of the text around them stay as they are.
struct EmojiTaps: ViewModifier {
    let emojis: [CustomEmoji]
    let open: OpenEmojiAction

    func body(content: Content) -> some View {
        if emojis.isEmpty {
            content
        } else if #available(iOS 18, *) {
            content
                .overlayPreferenceValue(Text.LayoutKey.self) { texts in
                    GeometryReader { space in
                        ForEach(Array(places(texts, in: space).enumerated()), id: \.offset) { _, place in
                            Color.clear.contentShape(Rectangle())
                                .onTapGesture { open([place.emoji]) }
                                .frame(width: place.rect.width, height: place.rect.height)
                                .position(x: place.rect.midX, y: place.rect.midY)
                        }
                    }
                    .accessibilityHidden(true)
                }
                .modifier(ShowEmojiAction(open: { open(emojis) }))
        } else {
            // iOS 17 does not say where in a text a picture is
            VStack(alignment: .leading, spacing: 4) {
                content
                Button { open(emojis) } label: {
                    Image(systemName: "plus.magnifyingglass").font(.footnote).foregroundStyle(.secondary)
                        .frame(width: 44, height: 32, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(L("絵文字を大きく表示"))
            }
        }
    }

    @available(iOS 18, *)
    private func places(_ texts: Text.LayoutKey.Value, in space: GeometryProxy) -> [(emoji: CustomEmoji, rect: CGRect)] {
        var out: [(emoji: CustomEmoji, rect: CGRect)] = []
        for text in texts {
            let origin = space[text.origin]
            for line in text.layout {
                for run in line {
                    guard let mark = run[EmojiMark.self] else { continue }
                    out.append((mark.emoji, run.typographicBounds.rect.offsetBy(dx: origin.x, dy: origin.y)))
                }
            }
        }
        return out
    }
}

/// "Show emoji large" among the VoiceOver actions of a text or status.
struct ShowEmojiAction: ViewModifier {
    let open: (() -> Void)?

    func body(content: Content) -> some View {
        content.accessibilityActions {
            if let open { Button(L("絵文字を大きく表示"), action: open) }
        }
    }
}

/// An emoji that stands by itself.
struct EmojiTile: ViewModifier {
    let emoji: CustomEmoji
    let open: OpenEmojiAction?

    func body(content: Content) -> some View {
        if let open {
            content
                .contentShape(Rectangle())
                .onTapGesture { open([emoji]) }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(emoji.shortcode)
                .accessibilityHint(L("大きく表示"))
                .accessibilityAddTraits([.isButton, .isImage])
        } else {
            content
        }
    }
}

struct LargeEmoji: Identifiable {
    let id = UUID()
    let emojis: [CustomEmoji]
}

/// One emoji in its own shape, its name, and what can be done with it. A tap beside it closes it.
struct EmojiViewer: View {
    let shown: LargeEmoji
    /// the post it was opened from
    var note: String?
    /// opened from its set: no button back to it
    var inSet = false
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var index = 0
    @State private var image: UIImage?
    @State private var failed = false
    @State private var details: EmojiDetails?
    @State private var openedSet: EmojiSetTarget?
    @StateObject private var saving = EmojiSaving()
    @Environment(\.displayScale) private var scale

    private static let side: CGFloat = 280

    private var emoji: CustomEmoji { shown.emojis[index] }

    var body: some View {
        ZStack {
            Color.clear.contentShape(Rectangle())
                .onTapGesture { dismiss() }
                .accessibilityElement()
                .accessibilityLabel(L("閉じる"))
                .accessibilityAddTraits(.isButton)
                .ignoresSafeArea()
            ViewThatFits(in: .vertical) {
                content
                ScrollView {
                    content.frame(maxWidth: .infinity)
                        .background { Color.clear.contentShape(Rectangle()).onTapGesture { dismiss() } }
                }
            }
        }
        .presentationBackground(.regularMaterial)
        .accessibilityAction(.escape) { dismiss() }
        .task(id: index) {
            image = nil
            failed = false
            details = nil
            readDetails()
            let made = await ImageLoader.shared.image(emoji.url, px: Int(Self.side * scale), animated: true, alpha: true)
            guard !Task.isCancelled else { return }
            image = made
            failed = made == nil
        }
        .onCoreChange { readDetails() }
        .sheet(item: $openedSet) { EmojiSetSheet(target: $0).environmentObject(model).environmentObject(settings) }
    }

    private var content: some View {
        VStack(spacing: 20) {
            picture
            Text(verbatim: ":\(emoji.shortcode):").font(.title3.monospaced()).multilineTextAlignment(.center).textSelection(.enabled)
            actions
            if shown.emojis.count > 1 { others }
        }
        .buttonBorderShape(.roundedRectangle(radius: 20))
        .padding(24)
    }

    @ViewBuilder private var picture: some View {
        if let image {
            // a tiny picture is not blown up to a blur
            let fit = min(Self.side / max(1, image.size.width), Self.side / max(1, image.size.height), 4)
            Group {
                if image.images != nil { AnimatedImage(image: image) } else { Image(uiImage: image).resizable().interpolation(.high) }
            }
            .frame(width: image.size.width * fit, height: image.size.height * fit)
            .accessibilityElement()
            .accessibilityLabel(emoji.shortcode)
            .accessibilityAddTraits(.isImage)
        } else if failed {
            Label(L("読み込めませんでした"), systemImage: "photo").font(.footnote).foregroundStyle(.secondary).frame(height: 120)
        } else {
            ProgressView().frame(width: 120, height: 120)
        }
    }

    @ViewBuilder private var actions: some View {
        VStack(spacing: 12) {
            EmojiSaveStatus(saving: saving)
            if let d = details {
                if d.have {
                    Label(L("自分の絵文字にあります"), systemImage: "checkmark").font(.subheadline).foregroundStyle(.secondary)
                } else if d.canAdd {
                    Button(action: add) {
                        if saving.busy { ProgressView() } else { Label(L("自分の絵文字に追加"), systemImage: "plus") }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(saving.busy)
                }
                if let set = d.set, !inSet {
                    Button { openedSet = EmojiSetTarget(address: set) } label: { Label(L("セットを見る"), systemImage: "square.grid.2x2") }
                        .buttonStyle(.bordered)
                }
            }
        }
    }

    private var others: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Array(shown.emojis.enumerated()), id: \.offset) { i, e in
                    Button { index = i } label: {
                        RemoteImage(url: e.url, size: 32, whole: true, alpha: true) { Text(verbatim: e.shortcode).font(.caption2).lineLimit(1) }
                            .padding(6)
                            .background(RoundedRectangle(cornerRadius: 8).fill(i == index ? Theme.accentBg : .clear))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(e.shortcode)
                    .accessibilityAddTraits(i == index ? .isSelected : [])
                }
            }
        }
        .fixedSize(horizontal: shown.emojis.count < 7, vertical: true)
        .disabled(saving.busy)
    }

    private func readDetails() {
        let (engine, e, note) = (model.engine, emoji, note)
        Task {
            let d = await Task.detached { engine.emojiDetails(shortcode: e.shortcode, url: e.url, note: note) }.value
            if e == emoji, d != details { details = d }
        }
    }

    private func add() {
        guard let me = model.engine.myPubkey() else { return }
        let (engine, e) = (model.engine, emoji)
        saving.run({ try engine.editEmojiList(pubkey: me, changes: [.add(shortcode: e.shortcode, url: e.url)]) }) { readDetails() }
    }
}
