import SwiftUI

struct ReportTarget: Identifiable {
    let pubkey: String
    let name: String
    /// nil = report the person
    let noteId: String?
    var id: String { pubkey + (noteId ?? "") }
}

/// NIP-56 report: choose a reason, optional comment. Offers to mute too.
struct ReportSheet: View {
    let target: ReportTarget
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var type = "spam"
    @State private var comment = ""
    @State private var alsoMute = true
    @AppStorage("muteLocalByDefault") private var muteLocal = false
    @State private var error: String?
    @State private var done = false

    static let types: [(String, String)] = [
        ("spam", "スパム・宣伝"),
        ("profanity", "嫌がらせ・差別・暴言"),
        ("nudity", "性的な内容"),
        ("illegal", "違法な内容"),
        ("impersonation", "なりすまし"),
        ("malware", "詐欺・マルウェア"),
        ("other", "その他"),
    ]

    var body: some View {
        NavigationStack {
            Form {
                if done {
                    VStack(spacing: 10) {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 44)).foregroundStyle(Theme.ok)
                        Text("通報しました").font(.headline)
                        Text("通報は Nostr の通報イベント（NIP-56）として送られ、リレーの運営者やほかのアプリが見られます。違法な内容はキュレーターが確認します。").font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 12)
                } else {
                    Section("理由") {
                        Picker("", selection: $type) {
                            ForEach(Self.types, id: \.0) { Text($0.1).tag($0.0) }
                        }
                        .pickerStyle(.inline).labelsHidden()
                    }
                    Section("くわしく（なくてもよい）") {
                        TextField("", text: $comment, axis: .vertical).lineLimit(2...5)
                    }
                    Section {
                        Toggle("\(target.name) さんをミュートする", isOn: $alsoMute)
                        if alsoMute {
                            Picker("ミュートの保存先", selection: $muteLocal) {
                                Text("ミュートリスト（ほかのアプリと共通）").tag(false)
                                Text("この端末だけ").tag(true)
                            }
                        }
                    } footer: {
                        Text("ミュートすると、この人の投稿・メッセージ・通知が見えなくなります。⚙️ →「ミュート」で戻せます。")
                    }
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                }
            }
            .navigationTitle(target.noteId == nil ? "\(target.name) さんを通報" : "投稿を通報")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(done ? "閉じる" : "やめる") { dismiss() } }
                if !done { ToolbarItem(placement: .confirmationAction) { Button("送る", action: send) } }
            }
        }
        .presentationDetents([.large])
    }

    private func send() {
        do {
            if let n = target.noteId {
                _ = try model.engine.reportNote(noteId: n, author: target.pubkey, reportType: type, comment: comment)
            } else {
                _ = try model.engine.reportUser(pubkey: target.pubkey, reportType: type, comment: comment)
            }
            if alsoMute {
                if muteLocal { _ = try? model.engine.setMutedLocal(pubkey: target.pubkey, mute: true) } else { _ = try? model.engine.setMuted(pubkey: target.pubkey, mute: true) }
            }
            done = true
        } catch {
            self.error = error.message
        }
    }
}

/// ⋯ menu on posts / messages: mute, report, copy.
@MainActor enum BroadcastPost {
    static let title = "ブロードキャスト"
    static let icon = "antenna.radiowaves.left.and.right"

    static func actions(_ id: String) -> [UIAction] {
        guard let model = AppModel.shared, model.engine.canBroadcast(id: id) else { return [] }
        return [UIAction(title: title, image: UIImage(systemName: icon)) { _ in run(id, model: model) }]
    }

    static func run(_ id: String, model: AppModel) {
        do {
            let count = try model.engine.broadcastPost(id: id)
            model.toast = count == 0 ? "接続中のリレーがありません" : "\(count) 件のリレーに送信を依頼しました"
        } catch { model.toast = error.message }
    }
}

struct ModerationMenu: View {
    let pubkey: String
    let name: String
    let noteId: String?
    var text: String = ""
    @EnvironmentObject var model: AppModel

    var body: some View {
        Menu {
            if !text.isEmpty {
                Button { UIPasteboard.general.string = text } label: { Label("テキストをコピー", systemImage: "doc.on.doc") }
            }
            if let noteId, model.engine.canBroadcast(id: noteId) {
                Button { BroadcastPost.run(noteId, model: model) } label: {
                    Label(BroadcastPost.title, systemImage: BroadcastPost.icon)
                }
            }
            if notMe {
                Menu {
                    Button { _ = try? model.engine.setMutedLocal(pubkey: pubkey, mute: true) } label: {
                        Label("この端末だけでミュート", systemImage: "iphone")
                    }
                    if canPublish {
                        Button { _ = try? model.engine.setMuted(pubkey: pubkey, mute: true) } label: {
                            Label("ミュートリストに入れる（ほかのアプリと共通）", systemImage: "list.bullet")
                        }
                    }
                } label: { Label("\(name) さんをミュート", systemImage: "speaker.slash") }
            }
            if canPublish && notMe {
                Button(role: .destructive) { model.reportTarget = ReportTarget(pubkey: pubkey, name: name, noteId: noteId) } label: {
                    Label(noteId == nil ? "この人を通報" : "この投稿を通報", systemImage: "exclamationmark.bubble")
                }
            }
            if canPublish && !notMe, noteId != nil {
                Button(role: .destructive) { confirmDelete = true } label: { Label("この投稿を消す", systemImage: "trash") }
            }
        } label: {
            Image(systemName: "ellipsis").frame(width: 24, height: 20).contentShape(Rectangle())
        }
        .accessibilityLabel("その他")
        .confirmationDialog("この投稿を消しますか？", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("消す", role: .destructive) { if let id = noteId { DeletePost.run(id, model: model) } }
        } message: { Text(DeletePost.note) }
    }
    @State private var confirmDelete = false

    private var notMe: Bool { pubkey != model.engine.myPubkey() }
    private var canPublish: Bool { model.npub != nil && model.engine.signerKind() != "readonly" }
}

struct DeleteTarget: Identifiable { let id: String }

/// Deleting my own post (NIP-09).
enum DeletePost {
    static let note = "リレーに削除をお願いします（NIP-09）。対応していないリレーやアプリ、すでに見た人の端末には残ることがあります。"
    /// from long-press menus: asks first (AppModel shows the dialog)
    @MainActor static func confirm(_ id: String) { AppModel.shared?.deleteTarget = DeleteTarget(id: id) }

    @MainActor static func run(_ id: String, model: AppModel) {
        do { try model.engine.deleteEvent(id: id) } catch { model.toast = "消せませんでした：\(error.message)" }
    }
}

/// Settings → ミュート
struct MuteSettingsView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var list = MuteList(people: [], words: [])
    @State private var local = MuteList(people: [], words: [])
    @State private var word = ""
    @State private var wordLocal = true

    private var canPublish: Bool { model.npub != nil && model.engine.signerKind() != "readonly" }

    var body: some View {
        Form {
            Section {
                Toggle("フォロー外からのリンク付きリプライを隠す", isOn: $settings.hideStrangerLinks)
                    .onChange(of: settings.hideStrangerLinks) { _, v in model.engine.setHideStrangerLinks(on: v) }
            } footer: {
                Text("フォローしていない人からの返信・メンションで、URL が入っているものを、通知・スレッド・タイムラインに出しません。捨て鍵のスパム（エアドロップの偽ページなど）よけです。")
            }
            Section {
                HStack {
                    TextField("ミュートする言葉", text: $word).textInputAutocapitalization(.never)
                    Button("追加") {
                        if wordLocal || !canPublish { _ = try? model.engine.setMutedWordLocal(word: word, mute: true) } else { _ = try? model.engine.setMutedWord(word: word, mute: true) }
                        word = ""
                        reload()
                    }
                    .disabled(word.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                if canPublish {
                    Picker("保存先", selection: $wordLocal) {
                        Text("この端末だけ").tag(true)
                        Text("ミュートリスト").tag(false)
                    }
                    .pickerStyle(.segmented)
                }
            } header: {
                Text("言葉を追加")
            }
            group(title: "この端末だけ", footer: "リレーには送りません。ほかの人やほかのアプリからは見えません。この端末のアプリを消すと消えます。", l: local, isLocal: true)
            if canPublish {
                group(title: "ミュートリスト（NIP-51）", footer: "Nostr のミュートリストとしてリレーに保存されます。ほかの Nostr アプリと共通で、公開の項目は誰でも読めます。", l: list, isLocal: false)
            }
        }
        .navigationTitle("ミュート")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: reload)
    }

    @ViewBuilder private func group(title: String, footer: String, l: MuteList, isLocal: Bool) -> some View {
        Section {
            ForEach(l.people, id: \.pubkey) { p in
                HStack {
                    RemoteImage(url: p.picture, size: 32) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                    Text(p.name).lineLimit(1)
                    Spacer()
                    Button("解除") {
                        if isLocal { _ = try? model.engine.setMutedLocal(pubkey: p.pubkey, mute: false) } else { _ = try? model.engine.setMuted(pubkey: p.pubkey, mute: false) }
                        reload()
                    }
                    .buttonStyle(.bordered)
                }
            }
            ForEach(l.words, id: \.self) { w in
                HStack {
                    Label(w, systemImage: "textformat")
                    Spacer()
                    Button("解除") {
                        if isLocal { _ = try? model.engine.setMutedWordLocal(word: w, mute: false) } else { _ = try? model.engine.setMutedWord(word: w, mute: false) }
                        reload()
                    }
                    .buttonStyle(.bordered)
                }
            }
            if l.people.isEmpty && l.words.isEmpty { Text("ありません").foregroundStyle(.secondary) }
        } header: {
            Text(title)
        } footer: {
            Text(footer)
        }
    }

    private func reload() {
        list = model.engine.muteList()
        local = model.engine.localMuteList()
    }
}

/// 利用規約とプライバシー（アプリ内）
struct TermsView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text(Terms.text).font(.callout)
                Link("問い合わせ: GitHub Issues", destination: URL(string: "https://github.com/kojira/nosnya/issues")!)
            }
            .padding()
        }
        .navigationTitle("利用規約とプライバシー")
        .navigationBarTitleDisplayMode(.inline)
    }
}

enum Terms {
    static let version = 1
    static let text = """
    のすにゃ 利用規約

    のすにゃは、分散型のネットワーク Nostr を読み書きするためのアプリです。投稿はあなたの鍵で署名され、あなたが選んだリレー（Nostr のサーバー）に送られます。のすにゃの開発者は、投稿を保存したり、消したりする立場にはありません。

    禁止事項
    のすにゃを使って、次のことをしてはいけません。不適切な内容や迷惑行為は許容されません（zero tolerance）。
    ・児童の性的な搾取にあたる内容、違法な内容の投稿や共有
    ・他人への嫌がらせ、脅迫、差別、暴力をあおる内容
    ・スパム、詐欺、マルウェアの配布
    ・他人へのなりすまし

    見たくないものへの対処
    ・投稿やメッセージの「⋯」、またはプロフィールから、相手をミュート（ブロック）できます。ミュートした人の投稿、メッセージ、通知は表示されません。ミュートは、この端末だけに保存するか、Nostr のミュートリスト（ほかのアプリと共通）に入れるかを選べます。
    ・同じメニューから通報できます。通報は Nostr の通報（NIP-56）として送られます。違法な内容の通報はキュレーターが 24 時間以内を目安に確認し、該当するものはアプリ上で表示されなくします。
    ・成人向けのチャンネルは、設定でオンにしない限り表示されません。

    プライバシー
    ・のすにゃは、あなたの秘密鍵を端末のキーチェーンにだけ保存し、外に送りません。
    ・のすにゃの開発者は、利用状況の収集や広告のための追跡をしていません。
    ・投稿、リアクション、フォロー、ミュートの一覧などは、Nostr の公開イベントとしてリレーに送られ、誰でも読めます。
    ・画像は、あなたが選んだ Blossom サーバーにアップロードされます。

    問い合わせ
    下のリンク（GitHub Issues）からお知らせください。
    """
}

/// First launch: agree to the terms before using the app.
struct TermsGate: ViewModifier {
    @AppStorage("termsAccepted") private var accepted = 0

    func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: Binding(get: { accepted < Terms.version }, set: { _ in })) {
            NavigationStack {
                VStack(spacing: 0) {
                    ScrollView { Text(Terms.text).font(.callout).padding() }
                    Button { accepted = Terms.version } label: {
                        Text("同意してはじめる").font(.headline).frame(maxWidth: .infinity).padding(.vertical, 6)
                    }
                    .buttonStyle(.borderedProminent).tint(Theme.accent).padding()
                }
                .navigationTitle("利用規約").navigationBarTitleDisplayMode(.inline)
                .background(Color(.systemBackground))
            }
            .presentationBackground(Color(.systemBackground))
            .interactiveDismissDisabled()
        }
    }
}

// MARK: - Reactions on posts (Discord-style chips) and who reacted

/// One chip per kind of reaction with its count (a custom emoji is the same
/// reaction only with the same image); mine is highlighted. Tap someone's to
/// send the same one (custom emoji included), tap mine to take it back
/// (deletion, NIP-09); long-press shows who reacted.
struct ReactionChips: View {
    let reactions: [ReactionCount]
    let noteId: String
    let author: String

    var body: some View {
        if !reactions.isEmpty {
            FlowLayout(spacing: 5) {
                ForEach(reactions.prefix(12), id: \.key) { r in
                    ReactionChip(r: r, noteId: noteId, author: author)
                }
            }
        }
    }
}

/// The reactions under any post or message (timeline, chat, post screen):
/// the shared chips, leading or trailing. Nothing when there are none.
struct ReactionRow: View {
    let reactions: [ReactionCount]
    let noteId: String
    let author: String
    var trailing = false

    var body: some View {
        if !reactions.isEmpty {
            HStack(spacing: 0) {
                if trailing { Spacer(minLength: 0) }
                ReactionChips(reactions: reactions, noteId: noteId, author: author)
                    .fixedSize(horizontal: false, vertical: true)
                if !trailing { Spacer(minLength: 0) }
            }
        }
    }
}

struct ReactionChip: View {
    let r: ReactionCount
    let noteId: String
    let author: String
    @EnvironmentObject private var model: AppModel

    private var fill: Color { r.mine ? Theme.accentBg : Color(.secondarySystemBackground) }
    private var edge: Color { r.mine ? Theme.accent : Color(.separator) }
    private var label: String { r.content == "+" ? "いいね" : r.content }

    var body: some View {
        HStack(spacing: 4) {
            ReactionContent(content: r.content, url: r.url, size: 15)
            Text(String(r.count)).font(.system(size: 12, weight: .semibold).monospacedDigit())
                .foregroundStyle(r.mine ? Theme.accent : Color.secondary)
        }
        .padding(.horizontal, 8).padding(.vertical, 3)
        .background(Capsule().fill(fill))
        .overlay(Capsule().stroke(edge, lineWidth: r.mine ? 1 : 0.5))
        .contentShape(Capsule())
        .onTapGesture(perform: toggle)
        .onLongPressGesture { model.reactorsTarget = ReactorsTarget(noteId: noteId, focus: r.key) }
        .accessibilityLabel(label + " " + String(r.count))
        .accessibilityHint(r.mine ? "タップで取り消す。長押しでリアクションした人" : "タップで同じリアクション。長押しでリアクションした人")
    }

    private func toggle() {
        guard !noteId.isEmpty, model.engine.myPubkey() != nil, model.engine.signerKind() != "readonly" else { return }
        do {
            if r.mine {
                _ = try model.engine.unreact(noteId: noteId, content: r.content, emojiUrl: r.url)
            } else {
                _ = try model.engine.reactWith(noteId: noteId, author: author, content: r.content, emojiUrl: r.url)
            }
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        } catch {
            model.toast = error.message
        }
    }
}

extension ReactionCount {
    /// same text and same image (two custom emoji may share a shortcode)
    var key: String { content + "|" + (url ?? "") }
}

extension ReactionGroup {
    var key: String { content + "|" + (url ?? "") }
}

/// A reaction's emoji: custom image, or the character ("+" is ♥).
struct ReactionContent: View {
    let content: String
    let url: String?
    var size: CGFloat = 15
    var body: some View {
        if let url {
            RemoteImage(url: url, size: size) { Text(content).font(.system(size: size * 0.7)) }
        } else if content == "+" || content.isEmpty {
            Image(systemName: "heart.fill").font(.system(size: size * 0.8)).foregroundStyle(.pink)
        } else if content == "-" {
            Image(systemName: "hand.thumbsdown.fill").font(.system(size: size * 0.8)).foregroundStyle(.secondary)
        } else {
            Text(content).font(.system(size: size)).lineLimit(1)
        }
    }
}

struct ReactorsTarget: Identifiable {
    let id = UUID()
    let noteId: String
    /// the reaction to open on (nil = all)
    var focus: String?
}

/// Who reacted, by reaction (like Discord's reaction list).
struct ReactorsView: View {
    let noteId: String
    var focus: String?
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.dismiss) private var dismiss
    @State private var groups: [ReactionGroup] = []
    @State private var selected: String?

    var body: some View {
        VStack(spacing: 0) {
            if groups.isEmpty {
                ContentUnavailableView("まだリアクションはありません", systemImage: "face.smiling")
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        tab(nil, label: AnyView(Text("すべて \(groups.reduce(0) { $0 + $1.people.count })").font(.footnote.bold())))
                        ForEach(groups, id: \.key) { g in
                            tab(g.key, label: AnyView(HStack(spacing: 4) {
                                ReactionContent(content: g.content, url: g.url, size: 16)
                                Text("\(g.people.count)").font(.footnote.bold().monospacedDigit())
                            }))
                        }
                    }
                    .padding(.horizontal, 14).padding(.vertical, 10)
                }
                List {
                    ForEach(shown, id: \.0) { _, content, url, p in
                        Button { dismiss(); openProfile(p.pubkey) } label: {
                            HStack(spacing: 10) {
                                RemoteImage(url: p.picture, size: 36) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(p.mine ? "\(p.name)（自分）" : p.name).font(.subheadline.bold()).lineLimit(1)
                                    Text(TimeFormat.absolute(p.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                                }
                                Spacer()
                                ReactionContent(content: content, url: url, size: 20)
                            }
                        }
                        .buttonStyle(.plain)
                    }
                }
                .listStyle(.plain)
            }
        }
        .navigationTitle("リアクションした人").navigationBarTitleDisplayMode(.inline)
        .onAppear { selected = focus; reload() }
        .onChange(of: model.tick) { _, _ in reload() }
    }

    /// (id, reaction, url, person), newest first
    private var shown: [(String, String, String?, Reactor)] {
        groups.filter { selected == nil || $0.key == selected }
            .flatMap { g in g.people.map { ("\(g.content)|\($0.pubkey)", g.content, g.url, $0) } }
            .sorted { $0.3.createdAt > $1.3.createdAt }
    }

    private func tab(_ key: String?, label: AnyView) -> some View {
        Button { selected = key } label: {
            label.padding(.horizontal, 12).padding(.vertical, 6)
                .background(Capsule().fill(selected == key ? Theme.accentBg : Color(.secondarySystemBackground)))
                .overlay(Capsule().stroke(selected == key ? Theme.accent : .clear, lineWidth: 1))
                .foregroundStyle(selected == key ? Theme.accent : .primary)
        }
        .buttonStyle(.plain)
    }

    private func reload() {
        let g = model.engine.noteReactors(id: noteId)
        if g != groups { groups = g }
    }
}

/// Simple wrapping row of chips.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxW = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, rowH: CGFloat = 0, widest: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x > 0 && x + s.width > maxW { y += rowH + spacing; x = 0; rowH = 0 }
            x += s.width + spacing; rowH = max(rowH, s.height); widest = max(widest, x - spacing)
        }
        return CGSize(width: min(widest, maxW), height: y + rowH)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, rowH: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x > bounds.minX && x + s.width > bounds.maxX { y += rowH + spacing; x = bounds.minX; rowH = 0 }
            v.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(s))
            x += s.width + spacing; rowH = max(rowH, s.height)
        }
    }
}
