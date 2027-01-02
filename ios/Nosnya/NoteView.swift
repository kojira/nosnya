import SwiftUI

/// Opens a single note from anywhere inside a tab's NavigationStack.
struct OpenNoteAction {
    var destination: QuoteDestination = .timeline
    let open: (String, QuoteDestination) -> Void
    func callAsFunction(_ id: String) { open(id, destination) }
    func quoting(to destination: QuoteDestination) -> Self {
        Self(destination: destination, open: open)
    }
}

private struct OpenNoteKey: EnvironmentKey {
    static let defaultValue = OpenNoteAction { _, _ in }
}

extension EnvironmentValues {
    var openNote: OpenNoteAction {
        get { self[OpenNoteKey.self] }
        set { self[OpenNoteKey.self] = newValue }
    }
}

struct NoteRoute: Hashable { let id: String; var destination: QuoteDestination = .timeline }

/// Single note: the posts it answers above, the note itself, all replies below, and a reply box.
struct NoteView: View {
    let id: String
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote
    @State private var note: FeedRow?
    /// nil until it was read once: the opened post and the posts above come together
    @State private var talk: Conversation?
    @State private var talkVersion = ""
    @State private var reactions: [ReactionCount] = []
    @State private var zaps: ZapTotal?
    @State private var bookmarked = Bookmarked.no
    @State private var seenOn: [String] = []
    /// who a reaction / Yo is addressed to, and what an unknown event says
    @State private var target: (String, String)?
    @State private var summary: AddrSummary?
    @State private var text = ""
    /// a post of the conversation answered instead of the opened one
    @State private var other: FeedRow?
    @StateObject private var choice = ReplyChoice()
    @State private var showCompose = false
    private var replyId: String { other?.id ?? id }
    /// the next post is protected (NIP-70); as the setting says again after each one
    @ProtectedChoice private var protected
    @State private var error: String?
    @StateObject private var tray = AttachmentTray()
    @State private var cursor = TextCursor()
    @State private var focused = false
    @State private var showJSON = false
    @State private var waited = false
    @State private var largeEmoji: LargeEmoji?

    var body: some View {
        VStack(spacing: 0) {
            if let talk {
                ThreadList(above: talk.above, replies: talk.replies, moreAbove: talk.moreAbove, moreReplies: talk.moreReplies, mainId: id, mainKey: mainKey, main: opened, fontStep: settings.fontStep, locale: settings.language.locale, onChooseRecipients: chooseRecipients)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            // reactions, Yo and profiles are not replied to
            if !(note.map(Self.isEventLike) ?? false) { composer }
        }
        .navigationTitle("投稿")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if let n = note {
                        Button { UIPasteboard.general.string = n.content } label: { Label("本文をコピー", systemImage: "doc.on.doc") }
                    }
                    Button { UIPasteboard.general.string = "nostr:" + (Bech32.note(id) ?? id) } label: { Label("note ID をコピー", systemImage: "number") }
                    Button { showJSON = true } label: { Label("JSON を表示", systemImage: "curlybraces") }
                } label: { Image(systemName: "ellipsis.circle") }
            }
        }
        .sheet(isPresented: $showCompose) {
            NavigationStack {
                ComposeSheet(tray: tray, text: $text, reply: (other ?? note).map { .init(pubkey: $0.pubkey, author: $0.author, content: $0.content) }, choice: choice, protected: $protected, error: error,
                             onCancelReply: other == nil ? nil : cancelReply, onSend: { send(warning: $0) })
            }
            .presentationDetents([.large])
        }
        .onChange(of: replyId) { _, id in error = nil; choice.answer(id, engine: model.engine) }
        .onChange(of: model.npub) { _, _ in choice.clear(); choice.answer(replyId, engine: model.engine) }
        .sheet(isPresented: $showJSON) { NavigationStack { EventJSONView(id: id) } }
        .task { try? await Task.sleep(for: .seconds(10)); if note == nil { waited = true } }
        .onAppear {
            MemLog.shared.mark("note")
            let engine = model.engine, id = id
            Self.reader.async { engine.openConversation(id: id) }
            reload()
        }
        .onDisappear {
            let engine = model.engine, id = id
            Self.reader.async { engine.closeConversation(id: id) }
        }
        .onCoreChange { reload() }
        .songSheet()
        .fullScreenCover(item: $largeEmoji) { EmojiViewer(shown: $0, note: id).environmentObject(model).environmentObject(settings) }
    }

    private func reload() {
        let n = model.engine.note(id: id)
        if n != note { note = n }
        choice.answer(replyId, engine: model.engine)
        readConversation()
        let rx = model.engine.noteReactions(id: id)
        if rx != reactions { reactions = rx }
        let z = model.engine.noteZaps(id: id)
        if z != zaps { zaps = z }
        let bm = model.engine.bookmarked(id: id)
        if bm != bookmarked { bookmarked = bm }
        let so = model.engine.seenOn(id: id)
        if so != seenOn { seenOn = so }
        // only the event page (not a post) shows these
        guard let n, Self.isEventLike(n) else { return }
        let t = targetPerson(n)
        if t?.0 != target?.0 || t?.1 != target?.1 { target = t }
        let a = model.engine.eventSummary(id: n.id)
        if a != summary { summary = a }
    }

    /// Conversations are opened, read and closed here, in that order: a long one takes a while.
    private static let reader = DispatchQueue(label: "nosnya.conversation", qos: .userInitiated)

    private func readConversation() {
        let engine = model.engine, id = id, seen = talkVersion
        Self.reader.async {
            let version = engine.conversationVersion(id: id)
            // empty: closed meanwhile
            guard version != seen, !version.isEmpty else { return }
            let c = engine.conversation(id: id)
            DispatchQueue.main.async {
                talkVersion = version
                if c != talk { talk = c }
            }
        }
    }

    /// What the opened post is drawn from.
    private struct MainKey: Equatable {
        let note: FeedRow?, status: String?, statusSong: String?, statusSegments: [Segment]?, reactions: [ReactionCount], zaps: ZapTotal?, bookmarked: Bookmarked, seenOn: [String]
        let target: String?, summary: AddrSummary?, waited: Bool, via: Bool, clock24: Bool
    }

    private var mainKey: MainKey {
        MainKey(note: note, status: talk?.status, statusSong: talk?.statusSong, statusSegments: talk?.statusSegments, reactions: reactions, zaps: zaps, bookmarked: bookmarked, seenOn: seenOn, target: target.map { $0.0 + $0.1 }, summary: summary,
                waited: waited, via: settings.showVia, clock24: settings.use24h)
    }

    private var opened: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let n = note {
                // opened on purpose (e.g. from a revealed quote): shown even when muted
                if Self.isEventLike(n) {
                    // not a post: show it as an event (who, what, to whom)
                    eventCard(n)
                } else {
                    main(n)
                }
            } else if waited {
                VStack(spacing: 8) {
                    Image(systemName: "questionmark.bubble").font(.title2).foregroundStyle(.secondary)
                    Text("このイベントが見つかりません").font(.footnote).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity).padding(40)
            } else {
                HStack { Spacer(); ProgressView(); Spacer() }.padding(40)
            }
            Divider()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .environment(\.openEmoji, OpenEmojiAction { largeEmoji = LargeEmoji(emojis: $0) })
    }

    /// The note itself, large.
    @ViewBuilder private func main(_ n: FeedRow) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                RemoteImage(url: n.picture, size: 44) {
                    Theme.color(for: n.pubkey).overlay(Text(String(n.author.prefix(1))).font(.system(size: 18, weight: .bold)).foregroundStyle(.white))
                }
                .clipShape(Circle())
                .onTapGesture { openProfile(n.pubkey) }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(n.author).font(.system(size: settings.bodySize, weight: .bold)).lineLimit(1)
                            .songAction(n.pubkey, event: talk?.statusSong, line: talk?.status)
                        if let s = talk?.status {
                            StatusLine(text: s, segments: talk?.statusSegments ?? [], song: talk?.statusSong, pubkey: n.pubkey, nameSize: settings.bodySize, above: 10, below: settings.showVia && n.client != nil ? 1 : 10)
                        }
                    }
                    if settings.showVia, let c = n.client { Text("via \(c)").font(.caption2).foregroundStyle(.tertiary) }
                }
            }
            ContentWarningCover(id: n.id, reason: n.contentWarning) {
                RichContent(segments: n.segments, fontSize: settings.bodySize + 2, foreground: .primary, linkColor: Theme.accent)
            }
            if n.kind == 1068 { PollCard(id: n.id) }
            HStack(spacing: 6) {
                Text(fullDate(n.createdAt)).font(.footnote.monospacedDigit()).foregroundStyle(.secondary)
                ProtectedMark(shown: n.protected)
                BookmarkMark(state: bookmarked)
                if n.kind == 1 || n.kind == 1068 || n.kind == 30023 {
                    NavigationLink(value: MomentRoute(id: n.id, pubkey: n.pubkey, createdAt: n.createdAt)) {
                        Image(systemName: "clock.arrow.circlepath").font(.system(size: 16))
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    // a list would add an arrow at the end of the line (Xcode 16 cannot say so)
                    #if compiler(>=6.2)
                    .navigationLinkIndicatorVisibility(.hidden)
                    #endif
                    // the area to press reaches into the gaps above and below the line
                    .padding(.vertical, -12)
                    .accessibilityLabel("この時点のタイムラインを見る")
                }
            }
            SeenOn(relays: seenOn)
            ReactionRow(reactions: reactions, noteId: n.id, author: n.pubkey, zaps: zaps)
            PostButtonRow {
                ReplyButton(reply: { cancelReply(); focused = true }, choose: { chooseRecipients(n) })
                RepostButton(destination: openNote.destination, noteId: n.id, author: n.author, preview: n.content)
                ReactionButtons(noteId: n.id, author: n.pubkey, reacted: reactions.contains { $0.mine })
                    .layoutValue(key: PostButtonRow.Count.self, value: 2)
                if !n.mine && n.zappable { ZapButton(pubkey: n.pubkey, noteId: n.id, name: n.author, showsTotal: false) }
                ModerationMenu(pubkey: n.pubkey, name: n.author, noteId: n.id, text: n.content)
                ShareLink(item: "nostr:" + (Bech32.note(n.id) ?? n.id)) { Label("共有", systemImage: "square.and.arrow.up").postButtonArea() }
            }
            .environment(\.inPostButtonRow, true)
            .labelStyle(.iconOnly).font(.system(size: 18)).foregroundStyle(.secondary)
            // the area to press reaches into the gaps above and below the row
            .padding(.vertical, -10)
            .padding(.top, 2)
        }
        .padding(16)
    }

    /// A reaction / Yo / profile event, shown as an event rather than a post.
    @ViewBuilder private func eventCard(_ n: FeedRow) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                ZapperIcon(pubkey: n.pubkey, name: n.author, picture: n.picture, anonymous: n.zap?.anonymous == true, size: 44)
                    .onTapGesture { if n.zap?.anonymous != true { openProfile(n.pubkey) } }
                VStack(alignment: .leading, spacing: 2) {
                    Text(n.shownAuthor).font(.system(size: settings.bodySize, weight: .bold)).lineLimit(1)
                    Text(kindLabel(n)).font(.footnote).foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 12) {
                if n.isYo {
                    Image("yo").resizable().frame(width: 64, height: 64)
                    Text("Yo!").font(.largeTitle.bold())
                } else if n.kind == 7 {
                    if let u = n.emojiUrl {
                        RemoteImage(url: u, size: 48) { Text(n.content) }
                            .modifier(EmojiTile(emoji: CustomEmoji(shortcode: n.content.trimmingCharacters(in: CharacterSet(charactersIn: ":")), url: u, set: ""), open: OpenEmojiAction { largeEmoji = LargeEmoji(emojis: $0) }))
                    }
                    else { Text(n.content == "+" || n.content.isEmpty ? "❤️" : n.content).font(.system(size: 44)) }
                } else if n.kind == 0 {
                    Text("プロフィールの更新").font(.headline)
                } else if case let .song(id)? = n.segments.first {
                    SongCard(fixedID: id).id(id)
                } else if let a = summary {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(a.title).font(.headline)
                        if !a.summary.isEmpty { Text(a.summary).font(.subheadline).foregroundStyle(.secondary).lineLimit(6) }
                    }
                }
            }
            if let to = target {
                Button { openProfile(to.0) } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.turn.down.right").foregroundStyle(.secondary)
                        Text("宛先：").foregroundStyle(.secondary)
                        Text(to.1).bold()
                    }
                    .font(.subheadline)
                }
                .buttonStyle(.plain)
            }
            if n.kind == 7, !n.isYo, let t = n.target {
                Button { openNote(t) } label: {
                    Label("リアクションした投稿を開く", systemImage: "arrow.up.forward.square").font(.subheadline)
                }
            }
            HStack(spacing: 6) {
                Text(fullDate(n.createdAt)).font(.footnote.monospacedDigit()).foregroundStyle(.secondary)
                BookmarkMark(state: bookmarked)
            }
            SeenOn(relays: seenOn)
            if n.isYo, n.pubkey != model.engine.myPubkey() {
                YoButton(pubkey: n.pubkey, label: L("Yo! を返す"))
            }
            Button { showJSON = true } label: { Label("JSON を表示", systemImage: "curlybraces") }.font(.footnote)
        }
        .padding(16)
    }

    /// Not a text post: reactions, Yo, profiles, and anything that is not kind 1 / 42.
    static func isEventLike(_ n: FeedRow) -> Bool { n.isYo || !(n.kind == 1 || n.kind == 42 || n.kind == 1068 || n.kind == 30023) }

    private func kindLabel(_ n: FeedRow) -> String {
        if case .song? = n.segments.first { return L("曲（sfx-song）") }
        if n.isYo { return "Yo（kind 7 / nostr-yo）" }
        switch n.kind {
        case 7: return L("リアクション（kind 7）")
        case 0: return L("プロフィール（kind 0）")
        case 30078: return L("アプリのデータ（kind 30078）")
        case 30030: return L("絵文字セット（kind 30030）")
        default: return "kind \(n.kind)"
        }
    }

    /// The person a reaction / Yo is addressed to (from the p tag via the engine).
    private func targetPerson(_ n: FeedRow) -> (String, String)? {
        guard let pk = model.engine.eventRecipient(id: n.id) else { return nil }
        return (pk, model.engine.authorName(pubkey: pk))
    }

    private func chooseRecipients(_ r: FeedRow) {
        guard model.npub != nil else { model.askToStart = true; return }
        other = r.id == id ? nil : r
        showCompose = true
    }

    /// Back to the opened post.
    private func cancelReply() { other = nil }

    private var composer: some View {
        VStack(spacing: 6) {
            SigningBanner()
            AttachmentStrip(tray: tray)
            if let r = other {
                HStack {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                    Text("\(r.author): \(r.content)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    Spacer()
                    Button { cancelReply() } label: { Image(systemName: "xmark.circle.fill") }.foregroundStyle(.secondary)
                }
                .frame(height: 22).padding(.horizontal, 14)
            }
            RecipientCount(choice: choice, text: text) { showCompose = true }
            ProtectedChip(isOn: $protected).padding(.horizontal, 14)
            HStack(alignment: .bottom, spacing: 8) {
                AttachButton(tray: tray)
                HStack(alignment: .bottom, spacing: 0) {
                    PostTextField(placeholder: model.npub == nil ? L("返信するには「自分」で鍵を設定") : L("%@さんに返信", (other ?? note)?.author ?? ""),
                                  text: $text, focused: $focused, tray: tray, fontSize: settings.bodySize, lines: 1...5, cursor: cursor)
                        .padding(.horizontal, 14).padding(.vertical, 9)
                    NowPlayingButton(cursor: cursor, tray: tray).padding(.trailing, 4)
                }
                .background(Capsule().fill(Color(.tertiarySystemFill)))
                .disabled(model.npub == nil)
                SendButton(disabled: (text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && tray.items.isEmpty) || tray.uploading || tray.hasFailed || model.npub == nil,
                           send: { send() }, sendWarned: { send(warning: $0) }, protected: $protected)
            }
            .padding(.horizontal, 10)
            if let e = error { Text(e).font(.caption).foregroundStyle(.red) }
        }
        .disabled(tray.sending)
        .asksToStartWhenSignedOut()
        .padding(.top, 6).padding(.bottom, 8)
        .background(.bar)
    }

    /// `warning`: NIP-36 reason ("" = none) when sent with a content warning.
    private func send(warning: String? = nil) {
        let submitted = text, target = replyId
        // those shown now, also when the photos take a while
        guard let people = choice.chosen(for: target) else { error = ReplyChoice.notHere; return }
        // let go of the keyboard before the bar is disabled for sending (see FeedView.send)
        focused = false
        tray.submit(engine: model.engine, settings: settings) {
            guard text == submitted, replyId == target else { return }
            publish(warning: warning, recipients: people)
        }
    }

    private func publish(warning: String?, recipients: [String]) {
        let body = tray.compose(text)
        guard !body.isEmpty else { return }
        do {
            // a kind 42 channel message is answered in its channel (kind 42), notes with kind 1
            _ = try model.engine.replyToEvent(eventId: replyId, content: body, contentWarning: warning, protected: protected, recipients: recipients)
            text = ""; tray.clear(); error = nil; _protected.reset()
            showCompose = false; other = nil
            choice.clear(); choice.answer(id, engine: model.engine)
        } catch { self.error = error.message; if !showCompose { focused = true } }
    }

    private func react(_ n: FeedRow, _ c: String) {
        do { _ = try model.engine.react(noteId: n.id, author: n.pubkey, content: c) } catch { self.error = error.message }
    }

    private func fullDate(_ ts: UInt64) -> String {
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        f.dateFormat = settings.use24h ? "yyyy/MM/dd HH:mm:ss" : "yyyy/MM/dd h:mm:ss a"
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
    }
}

enum Bech32 {
    static func note(_ hex: String) -> String? { try? noteBech32(id: hex) }
}

/// "受信したリレー": the relays this event was received from (tap to expand).
struct SeenOn: View {
    let relays: [String]
    @State private var open = false

    var body: some View {
        if !relays.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Button { withAnimation { open.toggle() } } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "antenna.radiowaves.left.and.right")
                        Text(L("%@ 台のリレーから受信", relays.count))
                        if !open { Text(short(relays.prefix(2).map(host).joined(separator: "、") + (relays.count > 2 ? L(" ほか") : ""))).foregroundStyle(.tertiary).lineLimit(1) }
                        Image(systemName: open ? "chevron.up" : "chevron.down").font(.caption2)
                    }
                    .font(.footnote).foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                if open {
                    ForEach(relays, id: \.self) { r in
                        Text(r).font(.system(.caption, design: .monospaced)).foregroundStyle(.secondary).textSelection(.enabled)
                            .padding(.leading, 22)
                    }
                }
            }
        }
    }

    private func host(_ u: String) -> String { URL(string: u)?.host ?? u }
    private func short(_ s: String) -> String { s.count > 40 ? String(s.prefix(38)) + "…" : s }
}
