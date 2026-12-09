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
    @State private var query = ""

    static let standard: [(String, [String])] = [
        ("よく使う", ["❤️", "👍", "😂", "🤣", "😊", "🥰", "😭", "😮", "🤔", "🙏", "👏", "🎉", "🔥", "✨", "💯", "⭐", "👀", "🫡", "🍣", "🍺"]),
        ("顔", ["😀", "😃", "😄", "😁", "😆", "😅", "🙂", "😉", "😍", "🤩", "😘", "😋", "😛", "😜", "🤪", "😎", "🥳", "😏", "😒", "😞", "😔", "😟", "🥺", "😢", "😤", "😠", "😳", "🥶", "😱", "😴", "🤯", "🫠", "🤗", "🤭", "🫢", "🤫", "😶", "😐", "🙄", "😬"]),
        ("手", ["👍", "👎", "👌", "🤌", "✌️", "🤞", "🫶", "🙌", "👐", "🤝", "✋", "👋", "💪", "🫵", "☝️", "👇"]),
        ("ハート", ["❤️", "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "💕", "💖", "💗", "💘", "💝"]),
        ("もの", ["⚡", "🌸", "🌈", "☀️", "🌙", "⭐", "🍵", "☕", "🍙", "🍜", "🍰", "🍓", "🐈", "🐕", "🐧", "🦀", "🐙", "🚀", "🎮", "📷", "💰", "🎁", "📌", "✅", "❌", "⭕", "❓", "‼️"]),
    ]

    private let cols = [GridItem(.adaptive(minimum: 42), spacing: 6)]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                if query.isEmpty, !settings.recentReactions.isEmpty {
                    section("最近使った", settings.recentReactions)
                }
                if !filteredCustom.isEmpty {
                    ForEach(customGroups, id: \.0) { g in
                        section(g.0.isEmpty ? "カスタム絵文字" : g.0, g.1.map { ReactionChoice(content: ":\($0.shortcode):", url: $0.url) })
                    }
                }
                if query.isEmpty {
                    ForEach(Self.standard, id: \.0) { g in section(g.0, g.1.map { ReactionChoice(content: $0) }) }
                }
                if !query.isEmpty, filteredCustom.isEmpty {
                    Text("見つかりません").foregroundStyle(.secondary).font(.footnote)
                }
                if custom.isEmpty, query.isEmpty {
                    Text("カスタム絵文字は、ほかのクライアントで登録した絵文字リスト（NIP-51 kind 10030）から読み込みます。")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .padding()
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "カスタム絵文字を検索")
        .navigationTitle("リアクション")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("閉じる") { dismiss() } } }
        .onAppear { custom = model.engine.myEmojis() }
        .onChange(of: model.tick) { _, _ in
            let n = model.engine.myEmojis()
            if n != custom { custom = n }
        }
    }

    private var filteredCustom: [CustomEmoji] {
        query.isEmpty ? custom : custom.filter { $0.shortcode.localizedCaseInsensitiveContains(query) }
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
            LazyVGrid(columns: cols, spacing: 6) {
                ForEach(items, id: \.self) { c in
                    Button {
                        onPick(c)
                        dismiss()
                    } label: {
                        ReactionGlyph(choice: c, size: 30)
                            .frame(width: 42, height: 42)
                            .background(RoundedRectangle(cornerRadius: 8).fill(Color(.tertiarySystemFill).opacity(0.5)))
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
    let noteId: String
    let author: String
    var reacted: Bool = false
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var picking = false
    @State private var sent: ReactionChoice?

    var body: some View {
        HStack(spacing: 22) {
            Button { send(settings.defaultReaction) } label: {
                if settings.defaultReaction == .like {
                    Image(systemName: (reacted || sent != nil) ? "heart.fill" : "heart")
                        .foregroundStyle((reacted || sent != nil) ? Color.pink : Color.secondary)
                } else {
                    ReactionGlyph(choice: settings.defaultReaction, size: 18)
                        .opacity((reacted || sent != nil) ? 1 : 0.75)
                }
            }
            Button { picking = true } label: {
                if let s = sent, s != settings.defaultReaction {
                    ReactionGlyph(choice: s, size: 18)
                } else {
                    Image(systemName: "face.smiling").foregroundStyle(.secondary)
                }
            }
        }
        .buttonStyle(.borderless)
        .disabled(model.npub == nil || model.engine.signerKind() == "readonly")
        .sheet(isPresented: $picking) {
            NavigationStack { EmojiPicker { send($0) } }
                .presentationDetents([.medium, .large])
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
