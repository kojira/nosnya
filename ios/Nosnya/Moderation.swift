import SwiftUI

// Network reads and remote signing can take several seconds. Bind every edit
// to the account session in which the user initiated it, before leaving main.
@MainActor
extension AppModel {
    func editPrivateMutes(_ edit: @escaping @Sendable (Engine, UInt64) throws -> [String],
                          completion: @escaping (String?) -> Void = { _ in }) {
        let session = engine.muteSession()
        let core = engine
        Task {
            let failure = await Task.detached {
                do {
                    _ = try edit(core, session)
                    return nil as String?
                } catch { return error.message }
            }.value
            if let failure { toast = failure }
            completion(failure)
        }
    }
}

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

    static var types: [(String, String)] { [
        ("spam", L("スパム・宣伝")),
        ("profanity", L("嫌がらせ・差別・暴言")),
        ("nudity", L("性的な内容")),
        ("illegal", L("違法な内容")),
        ("impersonation", L("なりすまし")),
        ("malware", L("詐欺・マルウェア")),
        ("other", L("その他")),
    ] }

    var body: some View {
        NavigationStack {
            Form {
                if done {
                    VStack(spacing: 10) {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 44)).foregroundStyle(Theme.ok)
                        Text("通報しました").font(.headline)
                        if let error { Text(error).font(.footnote).foregroundStyle(.red) }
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
                        Toggle(L("%@ さんをミュートする", target.name), isOn: $alsoMute)
                        if alsoMute {
                            Picker("ミュートの保存先", selection: $muteLocal) {
                                Text("暗号化して同期").tag(false)
                                Text("この端末だけ").tag(true)
                            }
                        }
                    } footer: {
                        Text("ミュートすると、この人の投稿・メッセージ・アプリ内通知が見えなくなります。⚙️ →「ミュート」で戻せます。")
                    }
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                }
            }
            .navigationTitle(target.noteId == nil ? L("%@ さんを通報", target.name) : L("投稿を通報"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(done ? L("閉じる") : L("やめる")) { dismiss() } }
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
                let pk = target.pubkey
                if muteLocal {
                    _ = try? model.engine.setMutedLocal(pubkey: pk, mute: true)
                } else {
                    model.editPrivateMutes({ try $0.setMuted(session: $1, pubkey: pk, mute: true) }) { self.error = $0 }
                }
            }
            done = true
        } catch {
            self.error = error.message
        }
    }
}

/// ⋯ menu on posts / messages: mute, report, copy.
@MainActor enum BroadcastPost {
    static var title: String { L("ブロードキャスト") }
    static let icon = "antenna.radiowaves.left.and.right"

    static func actions(_ id: String) -> [UIAction] {
        guard let model = AppModel.shared, model.engine.canBroadcast(id: id) else { return [] }
        return [UIAction(title: title, image: UIImage(systemName: icon)) { _ in run(id, model: model) }]
    }

    static func run(_ id: String, model: AppModel) {
        do {
            let count = try model.engine.broadcastPost(id: id)
            model.toast = count == 0 ? L("接続中のリレーがありません") : L("%@ 件のリレーに送信を依頼しました", count)
        } catch { model.toast = error.message }
    }
}

/// Pinning my own post to my profile, or taking it off.
@MainActor enum PinPost {
    static func title(_ pinned: Bool) -> String { pinned ? L("ピン留めを外す") : L("プロフィールにピン留め") }
    static func icon(_ pinned: Bool) -> String { pinned ? "pin.slash" : "pin" }

    static func actions(_ id: String) -> [UIAction] {
        guard let model = AppModel.shared, model.engine.canPin(id: id) else { return [] }
        let pinned = model.engine.isPinned(id: id)
        return [UIAction(title: title(pinned), image: UIImage(systemName: icon(pinned))) { _ in run(id, pin: !pinned, model: model) }]
    }

    /// Reads the list from the relays and may wait for a remote signer: off the main thread.
    static func run(_ id: String, pin: Bool, model: AppModel) {
        let engine = model.engine
        if engine.signerKind() == "remote" { model.toast = L("署名アプリの承認を待っています") }
        Task {
            let failure = await Task.detached { () -> String? in
                do { try engine.setPinned(id: id, pinned: pin); return nil } catch { return error.message }
            }.value
            model.toast = failure ?? (pin ? L("ピン留めしました") : L("ピン留めを外しました"))
        }
    }
}

/// Who reacted to a post, opened from its menu: everyone.
@MainActor enum ReactedPeople {
    static var title: String { L("リアクションした人") }
    static let icon = "person.2"

    static func action(_ id: String) -> UIAction {
        UIAction(title: title, image: UIImage(systemName: icon)) { _ in AppModel.shared?.reactorsTarget = ReactorsTarget(noteId: id) }
    }
}

struct ModerationMenu: View {
    let pubkey: String
    let name: String
    let noteId: String?
    var text: String = ""

    var body: some View {
        Menu {
            ModerationMenuItems(pubkey: pubkey, name: name, noteId: noteId, text: text)
        } label: {
            Image(systemName: "ellipsis").frame(width: 24, height: 20).contentShape(Rectangle()).postButtonArea()
        }
        .accessibilityLabel("その他")
    }
}

/// The items ask the core several things (signer, relays, the note itself). As a
/// view of their own they do that when the menu opens, not for every list cell.
private struct ModerationMenuItems: View {
    let pubkey: String
    let name: String
    let noteId: String?
    let text: String
    @EnvironmentObject var model: AppModel

    var body: some View {
        Group {
            if !text.isEmpty {
                Button { UIPasteboard.general.string = text } label: { Label("テキストをコピー", systemImage: "doc.on.doc") }
            }
            if let noteId {
                Button { model.reactorsTarget = ReactorsTarget(noteId: noteId) } label: {
                    Label(ReactedPeople.title, systemImage: ReactedPeople.icon)
                }
            }
            if let noteId, model.engine.canBroadcast(id: noteId) {
                Button { BroadcastPost.run(noteId, model: model) } label: {
                    Label(BroadcastPost.title, systemImage: BroadcastPost.icon)
                }
            }
            if let noteId {
                ForEach(BookmarkPost.choices(noteId, model: model), id: \.self) { to in
                    Button { BookmarkPost.run(noteId, to: to, model: model) } label: {
                        Label(BookmarkPost.title(to), systemImage: BookmarkPost.icon(to))
                    }
                }
            }
            if let noteId, model.engine.canPin(id: noteId) {
                let pinned = model.engine.isPinned(id: noteId)
                Button { PinPost.run(noteId, pin: !pinned, model: model) } label: {
                    Label(PinPost.title(pinned), systemImage: PinPost.icon(pinned))
                }
            }
            if notMe {
                Menu {
                    Button { _ = try? model.engine.setMutedLocal(pubkey: pubkey, mute: true) } label: {
                        Label("この端末だけでミュート", systemImage: "iphone")
                    }
                    if canPublish {
                        Button { model.editPrivateMutes { [pubkey] in try $0.setMuted(session: $1, pubkey: pubkey, mute: true) } } label: {
                            Label("暗号化してミュート", systemImage: "list.bullet")
                        }
                    }
                } label: { Label(L("%@ さんをミュート", name), systemImage: "speaker.slash") }
            }
            if canPublish && notMe {
                Button(role: .destructive) { model.reportTarget = ReportTarget(pubkey: pubkey, name: name, noteId: noteId) } label: {
                    Label(noteId == nil ? L("この人を通報") : L("この投稿を通報"), systemImage: "exclamationmark.bubble")
                }
            }
            if canPublish && !notMe, noteId != nil {
                Button(role: .destructive) { if let noteId { DeletePost.confirm(noteId) } } label: { Label("この投稿を消す", systemImage: "trash") }
            }
        }
    }

    private var notMe: Bool { pubkey != model.engine.myPubkey() }
    private var canPublish: Bool { model.npub != nil && model.engine.signerKind() != "readonly" }
}

struct DeleteTarget: Identifiable { let id: String }

/// Deleting my own post (NIP-09).
enum DeletePost {
    static var note: String { L("リレーに削除をお願いします（NIP-09）。対応していないリレーやアプリ、すでに見た人の端末には残ることがあります。") }
    /// Asks first. The app root shows the dialog: one per list cell made
    /// scrolling noticeably slower.
    @MainActor static func confirm(_ id: String) { AppModel.shared?.deleteTarget = DeleteTarget(id: id) }

    @MainActor static func run(_ id: String, model: AppModel) {
        do { try model.engine.deleteEvent(id: id) } catch { model.toast = L("消せませんでした：%@", error.message) }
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
    @State private var revision: String?
    @State private var confirming: String?
    @State private var failure: String?
    @State private var readable = true
    @State private var busy = false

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
                        if wordLocal || !canPublish {
                            _ = try? model.engine.setMutedWordLocal(word: word, mute: true)
                            word = ""
                            reload()
                        } else {
                            let value = word
                            update(clearWord: true) { try $0.setMutedWord(session: $1, word: value, mute: true) }
                        }
                    }
                    .disabled(word.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                if canPublish {
                    Picker("保存先", selection: $wordLocal) {
                        Text("この端末だけ").tag(true)
                        Text("暗号化して同期").tag(false)
                    }
                    .pickerStyle(.segmented)
                }
            } header: {
                Text("言葉を追加")
            }
            group(title: L("この端末だけ"), footer: L("リレーには送りません。ほかの人やほかのアプリからは見えません。この端末のアプリを消すと消えます。"), l: local, isLocal: true)
            if canPublish {
                if let failure { Text(failure).foregroundStyle(.red) }
                if !readable { Text("非公開項目を読み込めません。署名アプリの承認を確認してください。") }
                if let revision {
                    Section {
                        Button("公開項目を非公開に移す") { confirming = revision }
                    } footer: {
                        Text("公開項目があります。非公開に移すまで同期リストの変更は送信しません。")
                    }
                }
                if busy { ProgressView() }
                group(title: L("ミュートリスト（NIP-51）"), footer: L("新しい項目は自分宛てに暗号化して同期します。"), l: list, isLocal: false)
            }
        }
        .disabled(busy)
        .confirmationDialog("公開項目を非公開に移す", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }), presenting: confirming) { id in
            Button("非公開に移す") { update { try $0.migrateMutes(session: $1, revision: id) } }
            Button("やめる", role: .cancel) {}
        } message: { _ in
            Text("この画面にない種類も含む公開ミュート項目をすべて暗号化します。過去に公開されたデータはリレーなどに残ることがあります。")
        }
        .navigationTitle("ミュート")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: reload)
        .onChange(of: model.engine.curationVersion()) { _, _ in reload() }
        .onChange(of: model.npub) { _, _ in confirming = nil; failure = nil; word = ""; reload() }
    }

    private func update(clearWord: Bool = false, _ edit: @escaping @Sendable (Engine, UInt64) throws -> [String]) {
        busy = true
        failure = nil
        model.editPrivateMutes(edit) { error in
            failure = error
            busy = false
            if clearWord && error == nil { word = "" }
            reload()
        }
    }

    @ViewBuilder private func group(title: String, footer: String, l: MuteList, isLocal: Bool) -> some View {
        Section {
            ForEach(l.people, id: \.pubkey) { p in
                HStack {
                    RemoteImage(url: p.picture, size: 32) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                    Text(p.name).lineLimit(1)
                    Spacer()
                    Button("解除") {
                        if isLocal { _ = try? model.engine.setMutedLocal(pubkey: p.pubkey, mute: false) } else { update { [pk = p.pubkey] in try $0.setMuted(session: $1, pubkey: pk, mute: false) } }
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
                        if isLocal { _ = try? model.engine.setMutedWordLocal(word: w, mute: false) } else { update { try $0.setMutedWord(session: $1, word: w, mute: false) } }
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
        revision = model.engine.publicMuteRevision()
        readable = model.engine.privateMutesReadable()
        list = model.engine.muteList()
        local = model.engine.localMuteList()
    }
}

/// 利用規約とプライバシー（アプリ内）
struct TermsView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text(Terms.linked).font(.callout)
            }
            .padding()
        }
        .navigationTitle("利用規約とプライバシー")
        .navigationBarTitleDisplayMode(.inline)
    }
}

enum Terms {
    static let version = 2
    static var text: String { L("terms.body") }
    /// the text with its URLs tappable
    static var linked: AttributedString {
        var a = AttributedString(text)
        let ns = text as NSString
        let found = (try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue))?
            .matches(in: text, range: NSRange(location: 0, length: ns.length)) ?? []
        for m in found {
            guard let url = m.url, let r = Range(m.range, in: text),
                  let lo = AttributedString.Index(r.lowerBound, within: a),
                  let hi = AttributedString.Index(r.upperBound, within: a) else { continue }
            a[lo..<hi].link = url
        }
        return a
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
    var zaps: ZapTotal?

    var body: some View {
        if !reactions.isEmpty || (zaps?.count ?? 0) > 0 {
            FlowLayout(spacing: 5) {
                if let zaps, zaps.count > 0 { ZapChip(total: zaps, noteId: noteId) }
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
    /// the post screen only: timelines and chats stay as they are
    var zaps: ZapTotal?

    var body: some View {
        if !reactions.isEmpty || (zaps?.count ?? 0) > 0 {
            HStack(spacing: 0) {
                if trailing { Spacer(minLength: 0) }
                ReactionChips(reactions: reactions, noteId: noteId, author: author, zaps: zaps)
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
    @Environment(\.openEmoji) private var openEmoji

    private var fill: Color { r.mine ? Theme.accentBg : Color(.secondarySystemBackground) }
    private var edge: Color { r.mine ? Theme.accent : Color(.separator) }
    private var label: String { r.content == "+" ? L("いいね") : r.content }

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
        .modifier(ReactionHold(emoji: openEmoji == nil ? nil : r.customEmoji, open: openEmoji, people: showPeople))
        .accessibilityLabel(label + " " + String(r.count))
        .accessibilityHint(r.mine ? L("タップで取り消す。長押しでリアクションした人") : L("タップで同じリアクション。長押しでリアクションした人"))
    }

    private func showPeople() { model.reactorsTarget = ReactorsTarget(noteId: noteId, focus: r.key) }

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

extension ReactionCount {
    var customEmoji: CustomEmoji? {
        url.map { CustomEmoji(shortcode: content.trimmingCharacters(in: CharacterSet(charactersIn: ":")), url: $0, set: "") }
    }
}

/// A long press shows who reacted; where emoji can be shown large, a custom one asks which.
private struct ReactionHold: ViewModifier {
    let emoji: CustomEmoji?
    let open: OpenEmojiAction?
    let people: () -> Void

    func body(content: Content) -> some View {
        if let emoji, let open {
            content.contextMenu {
                Button { open([emoji]) } label: { Label(L("大きく表示"), systemImage: "plus.magnifyingglass") }
                Button(action: people) { Label(L("リアクションした人"), systemImage: "person.2") }
            }
        } else {
            content.onLongPressGesture(perform: people)
        }
    }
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

/// Who zapped and who reacted, by reaction (like Discord's reaction list).
struct ReactorsView: View {
    /// `focus` for the Zaps (a reaction's key always has a "|")
    static let zapKey = "zap"
    let noteId: String
    var focus: String?
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.dismiss) private var dismiss
    @State private var groups: [ReactionGroup] = []
    @State private var zaps: [Zapper] = []
    @State private var selected: String?

    var body: some View {
        VStack(spacing: 0) {
            if groups.isEmpty && zaps.isEmpty {
                ContentUnavailableView("まだリアクションはありません", systemImage: "face.smiling")
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        tab(nil, label: AnyView(Text(L("すべて %@", groups.reduce(zaps.count) { $0 + $1.people.count })).font(.footnote.bold())))
                        if !zaps.isEmpty {
                            tab(Self.zapKey, label: AnyView(HStack(spacing: 4) {
                                Image(systemName: "bolt.fill").font(.system(size: 13)).foregroundStyle(Theme.zap)
                                Text("\(zaps.count)").font(.footnote.bold().monospacedDigit())
                            }.accessibilityElement(children: .ignore).accessibilityLabel("Zap \(zaps.count)")))
                        }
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
                    if !zaps.isEmpty, selected == nil || selected == Self.zapKey {
                        Section {
                            ForEach(zaps, id: \.id) { z in
                                if z.zap.anonymous {
                                    ZapperRow(z: z, settings: settings)
                                } else {
                                    Button { dismiss(); openProfile(z.pubkey) } label: { ZapperRow(z: z, settings: settings) }.buttonStyle(.plain)
                                }
                            }
                        } header: {
                            Text(zapHeader).font(.footnote.bold().monospacedDigit()).textCase(nil)
                        }
                    }
                    ForEach(shown, id: \.0) { _, content, url, p in
                        Button { dismiss(); openProfile(p.pubkey) } label: {
                            HStack(spacing: 10) {
                                RemoteImage(url: p.picture, size: 36) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(p.mine ? L("%@（自分）", p.name) : p.name).font(.subheadline.bold()).lineLimit(1)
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
        .onCoreChange { reload() }
    }

    private var zapHeader: String {
        let people = Set(zaps.map(\.pubkey)).count
        guard let total = ZapText.total(zaps.map(\.zap)) else { return L("Zap・%@ 人", people) }
        return L("合計 %@・%@ 人", total, people)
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
        let z = model.engine.noteZappers(id: noteId)
        if z != zaps { zaps = z }
        if selected == Self.zapKey, !z.isEmpty { return }
        if let selected, !g.contains(where: { $0.key == selected }) { self.selected = nil }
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
