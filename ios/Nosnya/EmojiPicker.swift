import SwiftUI

/// A reaction choice: a unicode emoji / "+" or a custom emoji (":code:" + url).
struct ReactionChoice: Codable, Hashable {
    var content: String
    var url: String?

    static let like = ReactionChoice(content: "+")
    var isCustom: Bool { url != nil }

    /// Text for showing it (custom emoji are drawn as images by the caller).
    var label: String { content == "+" ? "❤️" : content }
}

/// Settings storage for reactions.
extension Settings {
    var defaultReaction: ReactionChoice {
        get { (try? JSONDecoder().decode(ReactionChoice.self, from: Data(defaultReactionJSON.utf8))) ?? .like }
        set { defaultReactionJSON = (try? String(data: JSONEncoder().encode(newValue), encoding: .utf8)) ?? "" }
    }

    var recentReactions: [ReactionChoice] {
        get { (try? JSONDecoder().decode([ReactionChoice].self, from: Data(recentReactionsJSON.utf8))) ?? [] }
        set { recentReactionsJSON = (try? String(data: JSONEncoder().encode(Array(newValue.prefix(16))), encoding: .utf8)) ?? "[]" }
    }

    func noteUsed(_ r: ReactionChoice) {
        var list = recentReactions.filter { $0 != r }
        list.insert(r, at: 0)
        recentReactions = list
    }
}

/// Small view showing one reaction choice (emoji text or custom image).
struct ReactionGlyph: View {
    let choice: ReactionChoice
    var size: CGFloat = 22
    var body: some View {
        if let u = choice.url {
            RemoteImage(url: u, size: size) { Text(choice.content).font(.system(size: size * 0.5)) }
        } else {
            Text(choice.label).font(.system(size: size * 0.9))
        }
    }
}

/// Emoji picker sheet: recent, standard emoji, and the user's custom emoji sets.
struct EmojiPicker: View {
    let onPick: (ReactionChoice) -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var custom: [CustomEmoji] = []
    /// recently used, standard and custom mixed, most recent first
    @State private var recent: [ReactionChoice] = []
    @State private var standardHits: [String] = []
    @State private var query = ""

    /// a short "よく使う" row on top, then every standard emoji by category
    static let frequent = ["❤️", "👍", "😂", "🤣", "😊", "🥰", "😭", "😮", "🤔", "🙏", "👏", "🎉", "🔥", "✨", "💯", "⭐", "👀", "🫡", "🍣", "🍺", "😺", "🐈", "⚡", "🫶"]

    private let cols = [GridItem(.adaptive(minimum: 40), spacing: 4)]

    var body: some View {
        ScrollViewReader { proxy in
            VStack(spacing: 0) {
                if query.isEmpty { categoryBar(proxy) }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        if query.isEmpty {
                            if !recent.isEmpty {
                                section("最近使った", recent).id("recent")
                            }
                            section("よく使う", Self.frequent.map { ReactionChoice(content: $0) }).id("frequent")
                            // standard emoji first, custom emoji below
                            ForEach(EmojiCatalog.groups, id: \.0) { g in
                                section(g.0, g.1.map { ReactionChoice(content: $0.0) }).id(g.0)
                            }
                        } else if !standardHits.isEmpty {
                            section("絵文字", standardHits.map { ReactionChoice(content: $0) })
                        }
                        if !filteredCustom.isEmpty {
                            ForEach(customGroups, id: \.0) { g in
                                section(g.0.isEmpty ? "カスタム絵文字" : g.0, g.1.map { ReactionChoice(content: ":\($0.shortcode):", url: $0.url) })
                            }
                            .id("custom")
                        }
                        if !query.isEmpty, filteredCustom.isEmpty, standardHits.isEmpty {
                            Text("見つかりません").foregroundStyle(.secondary).font(.footnote)
                        }
                        if custom.isEmpty, query.isEmpty {
                            Text("カスタム絵文字は、ほかのクライアントで登録した絵文字リスト（NIP-51 kind 10030）から読み込みます。")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding()
                }
            }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "絵文字を検索（ねこ、cat、:shortcode など）")
        .onChange(of: query) { _, q in standardHits = EmojiCatalog.search(q.trimmingCharacters(in: CharacterSet(charactersIn: ": ")))
        }
        .navigationTitle("リアクション")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("閉じる") { dismiss() } } }
        .onAppear {
            custom = model.engine.myEmojis()
            recent = settings.recentReactions
            if let q = UserDefaults.standard.string(forKey: "testEmojiQuery") { query = q }  // UI test hook
        }
        .onChange(of: model.tick) { _, _ in
            let n = model.engine.myEmojis()
            if n != custom { custom = n }
        }
    }

    /// Jump to a category, like the system emoji keyboard.
    @ViewBuilder private func categoryBar(_ proxy: ScrollViewProxy) -> some View {
        let items: [(String, String)] = (recent.isEmpty ? [] : [("recent", "🕘")]) + [("frequent", "👍"), ("顔", "😀"), ("人・手", "👋"), ("動物・自然", "🐈"), ("食べ物", "🍙"),
                                         ("旅行・場所", "🚃"), ("活動", "⚽"), ("もの", "💡"), ("記号", "❤️"), ("旗", "🏳️")]
            + (custom.isEmpty ? [] : [("custom", "⭐")])
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                ForEach(items, id: \.0) { it in
                    Button { withAnimation { proxy.scrollTo(it.0, anchor: .top) } } label: {
                        Text(it.1).font(.system(size: 20)).frame(width: 36, height: 32)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
        }
        .padding(.vertical, 4)
        .background(.bar)
    }

    private var filteredCustom: [CustomEmoji] {
        let q = query.trimmingCharacters(in: CharacterSet(charactersIn: ": "))
        return q.isEmpty ? custom : custom.filter { $0.shortcode.localizedCaseInsensitiveContains(q) || $0.set.localizedCaseInsensitiveContains(q) }
    }

    private var customGroups: [(String, [CustomEmoji])] {
        var order: [String] = []
        var groups: [String: [CustomEmoji]] = [:]
        for e in filteredCustom {
            if groups[e.set] == nil { order.append(e.set) }
            groups[e.set, default: []].append(e)
        }
        return order.map { ($0, groups[$0]!) }
    }

    @ViewBuilder private func section(_ title: String, _ items: [ReactionChoice]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.caption.bold()).foregroundStyle(.secondary)
            LazyVGrid(columns: cols, spacing: 4) {
                ForEach(items, id: \.self) { c in
                    Button {
                        onPick(c)
                        dismiss()
                    } label: {
                        ReactionGlyph(choice: c, size: 30)
                            .frame(width: 40, height: 40)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

/// Settings: choose the default reaction (the ♡ button).
struct DefaultReactionSetting: View {
    @EnvironmentObject var settings: Settings
    @State private var picking = false

    var body: some View {
        Button { picking = true } label: {
            HStack {
                Text("デフォルトのリアクション").foregroundStyle(.primary)
                Spacer()
                ReactionGlyph(choice: settings.defaultReaction, size: 24)
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
            }
        }
        .sheet(isPresented: $picking) {
            NavigationStack { EmojiPicker { settings.defaultReaction = $0 } }
        }
    }
}

/// The two reaction buttons under a post: default (♡ / chosen emoji) and picker.
struct ReactionButtons: View {
    nonisolated(unsafe) static var testPressed = false
    let noteId: String
    let author: String
    var reacted: Bool = false
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var sent: ReactionChoice?

    var body: some View {
        HStack(spacing: 22) {
            // always an outlined ♡ until pressed; after that it shows what was sent
            // (a filled pink ♡ for ❤️ / "+", otherwise that emoji), so it is clear
            // whether this post has been reacted to
            Button { send(settings.defaultReaction) } label: {
                if let s = sent, s != .like, s.content != "❤️" {
                    ReactionGlyph(choice: s, size: 18)
                } else if sent != nil || reacted {
                    Image(systemName: "heart.fill").foregroundStyle(Color.pink)
                } else {
                    Image(systemName: "heart").foregroundStyle(Color.secondary)
                }
            }
            // the picker is presented by the app root (ReactionPickerHost): a sheet owned
            // by a list cell is torn down when the keyboard makes the list reconfigure
            Button {
                model.reactionTarget = ReactionTarget(noteId: noteId, author: author) { c in sent = c }
            } label: {
                Image(systemName: "face.smiling").foregroundStyle(.secondary)
            }
        }
        .buttonStyle(.borderless)
        .disabled(model.npub == nil || model.engine.signerKind() == "readonly")
        .task {
            // UI test hook: -testPressHeart YES presses ♡ on the first row that appears
            if UserDefaults.standard.bool(forKey: "testPressHeart"), !ReactionButtons.testPressed {
                ReactionButtons.testPressed = true
                sent = settings.defaultReaction
            }
        }
    }

    private func send(_ c: ReactionChoice) {
        do {
            _ = try model.engine.reactWith(noteId: noteId, author: author, content: c.content, emojiUrl: c.url)
            sent = c
            settings.noteUsed(c)
        } catch {}
    }
}

/// What the root-level emoji picker reacts to.
struct ReactionTarget: Identifiable {
    let id = UUID()
    let noteId: String
    let author: String
    var onSent: (ReactionChoice) -> Void = { _ in }
}

/// Presents the emoji picker for `model.reactionTarget`, from the app root.
struct ReactionPickerHost: ViewModifier {
    @ObservedObject var model: AppModel
    @ObservedObject var settings: Settings

    func body(content: Content) -> some View {
        content.sheet(item: $model.reactionTarget) { t in
            NavigationStack {
                EmojiPicker { c in
                    if (try? model.engine.reactWith(noteId: t.noteId, author: t.author, content: c.content, emojiUrl: c.url)) != nil {
                        settings.noteUsed(c)
                        t.onSent(c)
                    }
                }
            }
            .environmentObject(model)
            .environmentObject(settings)
            .presentationDetents([.medium, .large])
        }
        .sheet(item: $model.zapTarget) { t in
            ZapSheet(target: t).environmentObject(model).environmentObject(settings)
        }
        .sheet(item: $model.reportTarget) { t in
            ReportSheet(target: t).environmentObject(model).environmentObject(settings)
        }
        .sheet(item: $model.quoteTarget) { t in
            QuoteSheet(target: t).environmentObject(model).environmentObject(settings)
        }
    }
}
