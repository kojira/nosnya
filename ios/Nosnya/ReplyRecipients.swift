import SwiftUI

/// Whom the reply being written notifies. Kept for one post: closing the big
/// composer keeps it, another post, posting or another account does not.
@MainActor
final class ReplyChoice: ObservableObject {
    private(set) var postId: String?
    /// nil: the post is not on the device, so nobody can tell
    @Published private(set) var people: [ReplyRecipient]?
    /// what the user changed
    @Published private var picked: [String: Bool] = [:]

    /// `id`: the post now answered; nil (none at the moment) keeps the choice.
    func answer(_ id: String?, engine: Engine) {
        guard let id else { return }
        if id != postId { clear(); postId = id }
        refresh(engine)
    }

    /// Names and pictures that arrived, or the post itself.
    func refresh(_ engine: Engine) {
        guard let postId else { return }
        let now = engine.replyRecipients(eventId: postId)
        if now != people { people = now }
    }

    func clear() {
        postId = nil
        if people != nil { people = nil }
        if !picked.isEmpty { picked = [:] }
    }

    func isOn(_ p: ReplyRecipient) -> Bool { picked[p.pubkey] ?? p.initial }
    func toggle(_ p: ReplyRecipient) { picked[p.pubkey] = !isOn(p) }
    /// Nobody but who wrote the post (whether or not they are on).
    var onlyAuthor: Bool { people?.allSatisfy { $0.author || !isOn($0) } ?? true }
    /// Everyone, or only who wrote the post.
    func set(all: Bool) {
        for p in people ?? [] { picked[p.pubkey] = all || p.author }
    }
    /// not whom the reply would notify by itself
    var changed: Bool { people?.contains { isOn($0) != $0.initial } ?? false }

    /// The people to send a reply to `id` to; nil when they are not known.
    func chosen(for id: String) -> [String]? {
        guard id == postId else { return nil }
        return people?.filter(isOn).map(\.pubkey)
    }

    /// How many people are notified, with those the text mentions.
    func count(mentioned: [String], me: String?) -> Int {
        Set((people ?? []).filter(isOn).map(\.pubkey) + mentioned).subtracting([me].compactMap { $0 }).count
    }

    static var notHere: String { L("返信先の投稿をまだ読み込めていません。宛先が分からないため送っていません") }
}

/// The people of `choice` in the big composer: a tap takes one out or puts them back.
struct RecipientPicker: View {
    @ObservedObject var choice: ReplyChoice
    let text: String
    @EnvironmentObject private var model: AppModel

    var body: some View {
        let mentioned = model.engine.mentionedIn(content: text)
        VStack(alignment: .leading, spacing: 4) {
            if let people = choice.people {
                let nobody = choice.count(mentioned: mentioned, me: model.engine.myPubkey()) == 0
                HStack {
                    Text(nobody ? L("だれにも通知しません") : L("通知する相手"))
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if people.count > 1 {
                        // our own post has nobody else who wrote it
                        let fewer = people.contains(where: \.author) ? L("書いた人だけ") : L("全員を外す")
                        Button(choice.onlyAuthor ? L("全員に通知") : fewer) { choice.set(all: choice.onlyAuthor) }
                            .font(.caption.bold()).buttonStyle(.borderless).foregroundStyle(Theme.accent)
                            .padding(.vertical, 6).contentShape(Rectangle())
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
                // larger, the two do not fit side by side and push the text field away
                .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                if !people.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(spacing: 8) {
                            ForEach(people, id: \.pubkey) { p in
                                chip(p, mentioned: mentioned.contains(p.pubkey))
                            }
                        }
                        .fixedSize(horizontal: false, vertical: true)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                if people.contains(where: { !choice.isOn($0) && mentioned.contains($0.pubkey) }) {
                    Text("本文に書いた人には、外しても通知が届きます").font(.caption).foregroundStyle(.secondary)
                }
            } else {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("返信先の投稿を読み込んでいます").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    /// Someone the text mentions is notified anyway: shown as on, and not to be taken out here.
    private func chip(_ p: ReplyRecipient, mentioned: Bool) -> some View {
        let on = mentioned || choice.isOn(p)
        let name = p.muted ? L("ミュート中の人") : p.name
        return Button { choice.toggle(p) } label: {
            HStack(spacing: 6) {
                Group {
                    if p.muted {
                        Image(systemName: "person.crop.circle.badge.xmark").font(.system(size: 20)).foregroundStyle(.secondary)
                    } else {
                        RemoteImage(url: p.picture, size: 26) {
                            Theme.color(for: p.pubkey).overlay(Text(String(p.name.prefix(1))).font(.system(size: 12, weight: .bold)).foregroundStyle(.white))
                        }
                        .clipShape(Circle())
                    }
                }
                .frame(width: 26, height: 26)
                Text(name).font(.footnote.bold()).lineLimit(1).truncationMode(.middle).frame(maxWidth: 180)
                if on { Image(systemName: mentioned ? "at" : "checkmark").font(.footnote.bold()).foregroundStyle(Theme.accent) }
            }
            .fixedSize()
            .padding(.horizontal, 10).frame(minHeight: 44)
            .background(Capsule().fill(on ? Theme.accentBg : Color(.secondarySystemBackground)))
            .opacity(on ? 1 : 0.5)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(mentioned)
        .accessibilityLabel(name)
        .accessibilityHint(mentioned ? L("本文に書いた人には、外しても通知が届きます") : "")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// At the small text field, when the people were changed: how many are notified. A tap opens the picker.
struct RecipientCount: View {
    @ObservedObject var choice: ReplyChoice
    let text: String
    let open: () -> Void
    @EnvironmentObject private var model: AppModel

    var body: some View {
        if choice.changed {
            let n = choice.count(mentioned: model.engine.mentionedIn(content: text), me: model.engine.myPubkey())
            Button(action: open) {
                Label(n == 0 ? L("だれにも通知しません") : L("通知する相手 %@ 人", n), systemImage: "person.2")
                    .font(.caption).foregroundStyle(.secondary)
                    .padding(.horizontal, 10).padding(.vertical, 5)
                    .background(Capsule().fill(Color(.tertiarySystemFill)))
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.horizontal, 14)
            .accessibilityHint("宛先を選んで返信")
        }
    }
}

/// The reply button of a post: a tap replies, a long press chooses whom to notify first.
struct ReplyButton: View {
    let reply: () -> Void
    let choose: () -> Void
    @Environment(\.inPostButtonRow) private var inRow

    var body: some View {
        Button(action: reply) { Image(systemName: "arrowshape.turn.up.left").postButtonArea() }
            .buttonStyle(TapOrHold(hold: hold, extra: inRow ? 0 : 10))
            .accessibilityLabel("返信")
            .accessibilityAction(.default, reply)
            .accessibilityAction(named: Text("宛先を選んで返信"), choose)
    }

    private func hold() {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        choose()
    }
}

/// One or the other: lifting the finger after a long press is no tap.
private struct TapOrHold: PrimitiveButtonStyle {
    let hold: () -> Void
    /// easier to hold; takes no room in the row
    let extra: CGFloat
    @State private var pressing = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(pressing ? 0.4 : 1)
            .padding(extra).contentShape(Rectangle())
            .background(HoldArea())
            .onTapGesture { configuration.trigger() }
            .onLongPressGesture(minimumDuration: 0.4, perform: hold) { pressing = $0 }
            .padding(-extra)
    }
}

/// Marks where a long press belongs to the button, not to the menu of its row.
private struct HoldArea: UIViewRepresentable {
    final class Area: UIView {}
    func makeUIView(context: Context) -> Area { Area() }
    func updateUIView(_ view: Area, context: Context) {}
}

extension UICollectionView {
    /// A long press at `point` is for a reply button: the row shows no menu.
    func holdsReplyButton(at point: CGPoint) -> Bool {
        guard let ip = indexPathForItem(at: point), let cell = cellForItem(at: ip) else { return false }
        func marked(_ view: UIView) -> Bool {
            if view is HoldArea.Area { return view.bounds.contains(convert(point, to: view)) }
            return view.subviews.contains(where: marked)
        }
        return marked(cell)
    }
}
