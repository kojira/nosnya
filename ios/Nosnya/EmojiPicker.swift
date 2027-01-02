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
    /// show all of a wide or tall custom emoji
    var whole = false
    var body: some View {
        if let u = choice.url {
            RemoteImage(url: u, size: size, whole: whole) { Text(choice.content).font(.system(size: size * 0.5)) }
        } else {
            Text(choice.label).font(.system(size: size * 0.9))
        }
    }
}

/// Emoji picker sheet: recent, standard emoji, and the user's custom emoji sets.
struct EmojiPicker: View {
    let onPick: (ReactionChoice) -> Void
    /// palette mode (composers): stays open so several emoji can be entered in a row
    var keepOpen = false
    var title = L("リアクション")
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var custom: [CustomEmoji] = []
    /// recently used, standard and custom mixed, most recent first
    @State private var recent: [ReactionChoice] = []
    @State private var standardHits: [String] = []
    @State private var query = ""
    @State private var jumped: String?
    /// bumped on each tap (tapping the same category again jumps again)
    @State private var jumpSeq = 0
    @State private var editingMine = false

    /// a short "よく使う" row on top, then every standard emoji by category
    static let frequent = ["❤️", "👍", "😂", "🤣", "😊", "🥰", "😭", "😮", "🤔", "🙏", "👏", "🎉", "🔥", "✨", "💯", "⭐", "👀", "🫡", "🍣", "🍺", "😺", "🐈", "⚡", "🫶"]

    private let cols = [GridItem(.adaptive(minimum: 40), spacing: 4)]

    var body: some View {
        VStack(spacing: 0) {
                if query.isEmpty { categoryBar }
                // the reader holds only this list (with the category bar inside it too,
                // scrollTo picked the bar's horizontal scroll view and nothing moved)
                ScrollViewReader { proxy in
                ScrollView {
                    // sections are plain (so a jump can reach any of them); each grid stays lazy
                    VStack(alignment: .leading, spacing: 14) {
                        if query.isEmpty {
                            if !recent.isEmpty {
                                section(L("最近使った"), recent).id("recent")
                            }
                            section(L("よく使う"), Self.frequent.map { ReactionChoice(content: $0) }).id("frequent")
                            // standard emoji first, custom emoji below
                            ForEach(EmojiCatalog.groups, id: \.0) { g in
                                section(L(g.0), g.1.map { ReactionChoice(content: $0.0) }).id(g.0)
                            }
                        } else if !standardHits.isEmpty {
                            section(L("絵文字"), standardHits.map { ReactionChoice(content: $0) })
                        }
                        if !filteredCustom.isEmpty {
                            ForEach(customGroups, id: \.0) { g in
                                section(g.0.isEmpty ? L("カスタム絵文字") : g.0, g.1.map { ReactionChoice(content: ":\($0.shortcode):", url: $0.url) })
                            }
                            .id("custom")
                        }
                        if !query.isEmpty, filteredCustom.isEmpty, standardHits.isEmpty {
                            Text("見つかりません").foregroundStyle(.secondary).font(.footnote)
                        }
                        if custom.isEmpty, query.isEmpty {
                            if model.npub != nil {
                                Button { editingMine = true } label: { Label(L("カスタム絵文字を足す"), systemImage: "plus") }.font(.footnote)
                            }
                        }
                    }
                    .padding()
                }
                .onChange(of: jumpSeq) { _, _ in
                    if let j = jumped { withAnimation { proxy.scrollTo(j, anchor: .top) } }
                }
                }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: L("絵文字を検索（ねこ、cat、:shortcode など）"))
        .onChange(of: query) { _, q in standardHits = EmojiCatalog.search(q.trimmingCharacters(in: CharacterSet(charactersIn: ": ")))
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: keepOpen ? .confirmationAction : .cancellationAction) { Button(keepOpen ? L("完了") : L("閉じる")) { dismiss() } } }
        .onAppear {
            custom = model.engine.myEmojis()
            recent = settings.recentReactions
            if let q = UserDefaults.standard.string(forKey: "testEmojiQuery") { query = q }  // UI test hook
        }
        .sheet(isPresented: $editingMine) { EmojiListSheet().environmentObject(model).environmentObject(settings) }
        .onCoreChange {
            let n = model.engine.myEmojis()
            if n != custom { custom = n }
        }
    }

    /// Jump to a category, like the system emoji keyboard (category icons, not emoji).
    @ViewBuilder private var categoryBar: some View {
        let items: [(id: String, icon: String, name: String)] =
            (recent.isEmpty ? [] : [("recent", "clock", L("最近使った"))])
            + [("frequent", "hand.thumbsup", L("よく使う")), ("顔", "face.smiling", L("顔")), ("人・手", "hand.wave", L("人・手")),
               ("動物・自然", "pawprint", L("動物・自然")), ("食べ物", "fork.knife", L("食べ物")), ("旅行・場所", "car", L("旅行・場所")),
               ("活動", "soccerball", L("活動")), ("もの", "lightbulb", L("もの")), ("記号", "number", L("記号")), ("旗", "flag", L("旗"))]
            + (custom.isEmpty ? [] : [("custom", "star", L("カスタム絵文字"))])
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 2) {
                ForEach(items, id: \.id) { it in
                    Button {
                        jumped = it.id
                        jumpSeq += 1
                    } label: {
                        Image(systemName: it.icon).font(.system(size: 17))
                            .foregroundStyle(jumped == it.id ? Theme.accent : .secondary)
                            .frame(width: 38, height: 34)
                            .background(RoundedRectangle(cornerRadius: 8).fill(jumped == it.id ? Theme.accentBg : .clear))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(it.name)
                }
            }
            .padding(.horizontal, 10)
        }
        .safeAreaInset(edge: .trailing, spacing: 0) {
            if model.npub != nil {
                Button { editingMine = true } label: {
                    Image(systemName: "slider.horizontal.3").font(.system(size: 17)).frame(width: 44, height: 34).contentShape(Rectangle())
                }
                .buttonStyle(.plain).foregroundStyle(Theme.accent).background(.bar)
                .accessibilityLabel(L("カスタム絵文字の一覧を直す"))
            }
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
                        if keepOpen {
                            settings.noteUsed(c)
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        } else {
                            dismiss()
                        }
                    } label: {
                        ReactionGlyph(choice: c, size: 30, whole: true)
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
    @Environment(\.inPostButtonRow) private var inRow

    var body: some View {
        HStack(spacing: inRow ? 0 : 22) {
            // always an outlined ♡ until pressed; after that it shows what was sent
            // (a filled pink ♡ for ❤️ / "+", otherwise that emoji), so it is clear
            // whether this post has been reacted to
            Button { send(settings.defaultReaction) } label: {
                Group {
                    if let s = sent, s != .like, s.content != "❤️" {
                        ReactionGlyph(choice: s, size: 18)
                    } else if sent != nil || reacted {
                        Image(systemName: "heart.fill").foregroundStyle(Color.pink)
                    } else {
                        Image(systemName: "heart").foregroundStyle(Color.secondary)
                    }
                }
                .postButtonArea()
            }
            if inRow { Spacer(minLength: 0) }
            // the picker is presented by the app root (ReactionPickerHost): a sheet owned
            // by a list cell is torn down when the keyboard makes the list reconfigure
            Button {
                model.reactionTarget = ReactionTarget(noteId: noteId, author: author) { c in sent = c }
            } label: {
                Image(systemName: "face.smiling").foregroundStyle(.secondary).postButtonArea()
            }
        }
        .buttonStyle(.borderless)
        .disabled(model.npub == nil || model.engine.signerKind() == "readonly")
        .asksToStartWhenSignedOut()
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
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        NavigationLink { ReactorsView(noteId: t.noteId).environment(\.openProfile, model.openProfileFromSheet) } label: {
                            Label("リアクションした人", systemImage: "person.2")
                        }
                    }
                }
            }
            .environmentObject(model)
            .environmentObject(settings)
            .presentationDetents([.medium, .large])
        }
        .sheet(item: $model.reactorsTarget) { t in
            NavigationStack { ReactorsView(noteId: t.noteId, focus: t.focus).environment(\.openProfile, model.openProfileFromSheet) }
                .environmentObject(model).environmentObject(settings)
                .presentationDetents([.medium, .large])
        }
        .sheet(item: $model.pollVotersTarget) { t in
            NavigationStack { PollVotersView(pollId: t.pollId).environment(\.openProfile, model.openProfileFromSheet) }
                .environmentObject(model).environmentObject(settings)
                .presentationDetents([.medium, .large])
        }
        .sheet(item: $model.zapTarget) { t in
            ZapSheet(target: t).environmentObject(model).environmentObject(settings)
        }
        .sheet(item: $model.reportTarget) { t in
            ReportSheet(target: t).environmentObject(model).environmentObject(settings)
        }
        .confirmationDialog("この投稿を消しますか？", isPresented: Binding(get: { model.deleteTarget != nil }, set: { if !$0 { model.deleteTarget = nil } }), titleVisibility: .visible, presenting: model.deleteTarget) { t in
            Button("消す", role: .destructive) { DeletePost.run(t.id, model: model) }
        } message: { _ in Text(DeletePost.note) }
        .alert("ブックマークしますか？", isPresented: Binding(get: { model.bookmarkTarget != nil }, set: { if !$0 { model.bookmarkTarget = nil } }), presenting: model.bookmarkTarget) { id in
            Button("ブックマークする") { BookmarkPost.confirmed(id, model: model) }
            Button("やめる", role: .cancel) {}
        } message: { _ in Text("ブックマークは公開されます。だれでも見られます") }
        .showsToast(model)
        .sheet(item: $model.quoteTarget) { t in
            QuoteSheet(target: t).environmentObject(model).environmentObject(settings)
        }
    }
}

extension View {
    /// The one-line message of the model at the top. Once at the app root, and once
    /// in each full-screen cover, which hides the root's.
    func showsToast(_ model: AppModel) -> some View { modifier(ToastOverlay(model: model)) }
}

private struct ToastOverlay: ViewModifier {
    @ObservedObject var model: AppModel

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .top) {
                if let t = model.toast {
                    Text(t).font(.footnote).padding(.horizontal, 14).padding(.vertical, 9)
                        .background(Capsule().fill(Color(.secondarySystemBackground)))
                        .overlay(Capsule().stroke(Color(.separator), lineWidth: 0.5))
                        .padding(.top, 6)
                        .transition(.move(edge: .top).combined(with: .opacity))
                        .task(id: t) { try? await Task.sleep(for: .seconds(3)); withAnimation { model.toast = nil } }
                }
            }
    }
}

/// Emoji palette for composers: a button that opens the picker in palette mode
/// (stays open); every tap appends the emoji to the text, or puts it in at `cursor`. Custom emoji are
/// inserted as `:shortcode:` (the core adds the NIP-30 emoji tag when posting).
struct EmojiPaletteButton: View {
    @Binding var text: String
    var cursor: TextCursor?
    /// the text as it will look
    var preview: (String) -> [Segment] = Self.preview
    @State private var open = false
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings

    var body: some View {
        Button { open = true } label: {
            Image(systemName: "face.smiling").font(.system(size: 20)).foregroundStyle(.secondary)
                .frame(width: 34, height: 38)
        }
        .accessibilityLabel("絵文字")
        .sheet(isPresented: $open) {
            NavigationStack {
                VStack(spacing: 0) {
                    // what has been entered so far, so the user sees the result while tapping
                    HStack(spacing: 8) {
                        InlineText(segments: preview(text), fontSize: 17, foreground: .primary, linkColor: Theme.accent)
                            .lineLimit(2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Button { deleteLast() } label: { Image(systemName: "delete.left").font(.system(size: 18)) }
                            .disabled(text.isEmpty)
                            .accessibilityLabel("1 文字消す")
                    }
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(Color(.secondarySystemBackground))
                    EmojiPicker(onPick: insert, keepOpen: true, title: L("絵文字"))
                }
            }
            .environmentObject(model)
            .environmentObject(settings)
            .presentationDetents([.medium, .large])
        }
    }

    private func insert(_ c: ReactionChoice) {
        if let cursor {
            cursor.insert(replacing: true) { _, _ in c.isCustom ? c.content : c.label }
        } else if c.isCustom {
            // a custom emoji right after a word would be read as part of it: keep `:a::b:` apart is fine
            text += c.content
        } else {
            text += c.label
        }
    }

    /// delete the last emoji: a whole `:shortcode:` or one character (grapheme)
    private func deleteLast() {
        if let cursor { cursor.delete(Self.withoutLast) } else { text = Self.withoutLast(text) }
    }

    private static func withoutLast(_ whole: String) -> String {
        var text = whole
        if text.hasSuffix(":"), let r = text.dropLast().lastIndex(of: ":") {
            let code = text[text.index(after: r)..<text.index(before: text.endIndex)]
            if !code.isEmpty, code.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "_" || $0 == "-" }) {
                text.removeSubrange(r...)
                return text
            }
        }
        if !text.isEmpty { text.removeLast() }
        return text
    }

    /// show `:shortcode:` of our custom emoji as images in the preview
    static func preview(_ text: String) -> [Segment] {
        let mine = AppModel.shared?.engine.myEmojis() ?? []
        var out: [Segment] = []
        var rest = Substring(text)
        while let i = rest.firstIndex(of: ":") {
            let after = rest[rest.index(after: i)...]
            if let j = after.firstIndex(of: ":") {
                let code = String(after[..<j])
                if let e = mine.first(where: { $0.shortcode == code }) {
                    if i > rest.startIndex { out.append(.text(text: String(rest[..<i]))) }
                    out.append(.emoji(shortcode: code, url: e.url))
                    rest = after[after.index(after: j)...]
                    continue
                }
            }
            out.append(.text(text: String(rest[...i])))
            rest = rest[rest.index(after: i)...]
        }
        if !rest.isEmpty { out.append(.text(text: String(rest))) }
        return out
    }
}
