import SwiftUI
import UIKit

/// Timeline / notifications: chat-style (newest at the bottom), a window of at
/// most `window` rows paged in both directions, history fetched from relays.
struct FeedView: View {
    let feed: String          // "home" | "global" | "notifications"
    let composer: Bool
    /// tab this feed is the root of (re-tapping the tab acts on it); -1 = none
    var tabTag = -1
    /// order override (profile: always newest first); nil = the user's setting
    var newestFirst: Bool? = nil
    /// shown above the posts, scrolling with them (profile header)
    var header: AnyView? = nil
    /// posts pinned to the profile, under its header
    var pinned: [FeedRow] = []
    /// open at this post, with what was posted before and after it, instead of at the latest
    var moment: MomentRoute? = nil
    @State private var pinsOpen = false
    /// tells this view from others showing the same feed (see FeedSubscriptions)
    @State private var subscriber = UUID()
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.behindMedia) private var behindMedia
    @State private var rows: [FeedRow] = []
    @State private var atLatest = true
    @State private var olderState: ChannelView.OlderState = .idle
    @State private var version = ""
    @State private var text = ""
    @State private var replyTo: FeedRow?
    @State private var composerFocused = false
    @StateObject private var tray = AttachmentTray()
    @State private var cursor = TextCursor()
    @State private var error: String?
    /// bumped to make the list scroll to its bottom (latest / end of a jump)
    @State private var scrollToken = 0
    /// time-travel: showing notes up to this time (nil = following latest)
    @State private var travelUntil: UInt64?
    /// waiting for relays to fill the travel point
    @State private var travelFetching = false
    /// asking the relays for what is missing between the rows on screen
    @State private var filling: Task<Void, Never>?
    /// asking for the current profiles of the people on screen
    @State private var renaming: Task<Void, Never>?
    @State private var statusing: Task<Void, Never>?
    /// older rows were loaded since the list was opened
    @State private var paged = false
    @State private var paging = Paging()
    /// after posting: scroll to our note when it shows up
    @State private var awaitingMine = false
    @State private var showCompose = false
    @StateObject private var choice = ReplyChoice()
    /// the next post is protected (NIP-70); as the setting says again after each one
    @ProtectedChoice private var protected
    @State private var showPoll = false

    static let window = 600
    static let pageSize: UInt32 = 100

    var body: some View {
        VStack(spacing: 0) {
            if model.npub == nil && feed != "global" {
                Spacer()
                Text("「自分」で鍵を設定すると表示されます").foregroundStyle(.secondary)
                Spacer()
            } else {
                ZStack(alignment: .top) {
                FeedList(rows: feed == "notifications" ? NotificationGroup.group(rows) : rows, settings: settings, bubbles: (feed == "home" || feed == "global") && settings.timelineBubbles, newestFirst: newestFirst ?? settings.feedNewestFirst, header: header, pinned: pinned, pinsOpen: pinsOpen, onPins: { pinsOpen.toggle() }, olderState: olderState, followsLatest: atLatest, scrollToken: scrollToken, paging: paging, marked: moment?.id,
                         onReply: { paging.touched = true; replyTo = $0.asReplyTarget; if composer && !settings.chatComposer { showCompose = true } else { composerFocused = true } }, onChooseRecipients: chooseRecipients, onReact: react,
                         onTop: loadOlder, onBottom: loadNewer, onJumpLatest: jumpToLatest)
                    .id(newestFirst ?? settings.feedNewestFirst)
                    if let t = travelUntil, !atLatest {
                        HStack(spacing: 6) {
                            Image(systemName: "clock.arrow.circlepath")
                            Text(L("%@ ごろ", TimeFormat.absolute(t, settings: settings))).monospacedDigit()
                            if travelFetching { ProgressView().controlSize(.mini) }
                        }
                        .font(.footnote.bold())
                        .padding(.horizontal, 12).padding(.vertical, 6)
                        .background(Capsule().fill(.thinMaterial))
                        .padding(.top, 6)
                        .onTapGesture { jumpToLatest() }
                    }
                }
            }
            if composer && settings.chatComposer {
                if behindMedia { composerBar.hidden() } else { composerBar }
            }
            // notifications have no composer; replying opens one under the list
            if !composer && replyTo != nil { composerBar }
        }
        // a new reply starts clean (no message left from the last one); watched here
        // because under the notifications the bar itself goes away between replies
        .onChange(of: replyTo?.id) { _, id in error = nil; choice.answer(id, engine: model.engine) }
        // "+ button" mode: a floating button opens a separate compose sheet
        .overlay(alignment: .bottomTrailing) {
            if composer && !settings.chatComposer && model.npub != nil {
                // + is always a new post, never a reply left over from a row's reply button
                Button { replyTo = nil; showCompose = true } label: {
                    Image(systemName: "plus").font(.system(size: 24, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 58, height: 58)
                        .background(Circle().fill(Theme.accent))
                        .shadow(color: Theme.accent.opacity(0.45), radius: 10, y: 4)
                }
                .padding(.trailing, 18).padding(.bottom, 18)
                .accessibilityLabel("投稿する")
            }
        }
        // closing the sheet without posting drops the reply target, so the next + is a fresh post
        // (where there is a text field, the reply goes on in it)
        .sheet(isPresented: $showCompose, onDismiss: { if composer && !settings.chatComposer { replyTo = nil } }) {
            NavigationStack {
                ComposeSheet(tray: tray, text: $text, reply: replyTo.map { .init(pubkey: $0.pubkey, author: $0.author, content: $0.content) }, choice: choice, protected: $protected, error: error,
                             onCancelReply: cancelReply, onSend: { send(warning: $0) })
            }
            .presentationDetents(replyTo == nil ? [.medium, .large] : [.large])
        }
        .sheet(isPresented: $showPoll) {
            PollComposeSheet(question: text, protected: $protected) { pollSent() }
        }
        .onAppear {
            MemLog.shared.mark("feed:\(feed.hasPrefix("user:") ? "profile" : feed)")
            if composer, let p = UserDefaults.standard.string(forKey: "testAttach"), tray.items.isEmpty { tray.addTest(path: p) }
            if composer, let p = UserDefaults.standard.string(forKey: "testAttachPhoto"), tray.items.isEmpty { tray.addTestPhoto(path: p, engine: model.engine, settings: settings) }
            refreshStatuses()
            if let moment {
                if atLatest, !rows.isEmpty { subscribe() }
                // back from a screen opened from here: the place read is kept
                if rows.isEmpty { openMoment(moment) } else { reload(); fill() }
                return
            }
            subscribe()
            if tabTag == 1 {
                // Settings may have changed while another tab was visible.
                if settings.tabReselect == 1 {
                    if travelUntil == nil { freezeTimeline() }
                } else if travelUntil != nil {
                    travelUntil = nil
                    travelFetching = false
                    atLatest = true
                }
            }
            version = ""
            rows = []
            paged = false
            olderState = .idle
            reload()
            fill()
            refreshNames()
        }
        .onDisappear { filling?.cancel(); filling = nil; paging.checking?.cancel(); paging.checking = nil; renaming?.cancel(); renaming = nil; statusing?.cancel(); statusing = nil; FeedSubscriptions.close(feed, by: subscriber, model.engine) }
        // posts from while the app was away
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in fill(); refreshNames() }
        .onChange(of: settings.tabReselect) { _, mode in
            guard tabTag == 1 else { return }
            if mode == 1 {
                freezeTimeline()
            } else {
                jumpToLatest()
            }
        }
        // back from the media: the setting may have changed meanwhile
        .onChange(of: tabTag) { _, tag in
            guard tag == 1 else { return }
            if settings.tabReselect == 1 {
                if travelUntil == nil { freezeTimeline() }
            } else if travelUntil != nil {
                jumpToLatest()
            }
        }
        // around a post nothing new is shown until the list has reached the latest
        .onChange(of: atLatest) { _, latest in
            guard moment != nil else { return }
            if latest { subscribe() } else { FeedSubscriptions.close(feed, by: subscriber, model.engine) }
        }
        .onReceive(model.tabReselected) { t in
            guard t == tabTag else { return }
            if settings.tabReselect == 1 && feed != "notifications" { travelBack() } else { jumpToLatest() }
        }
        .onCoreChange { reload(); if replyTo != nil { choice.refresh(model.engine) } }
        .onReceive(model.relaysReplaced) { _ in
            // the new relays may have more
            if olderState == .none { olderState = .idle }
            fill()
        }
        .onChange(of: model.npub) { _, _ in
            choice.clear(); choice.answer(replyTo?.id, engine: model.engine)
            if let moment { openMoment(moment); return }
            rows = []; version = ""; paged = false; olderState = .idle; subscribe(); reload(); fill()
        }
        .songSheet()
    }

    private func subscribe() { FeedSubscriptions.open(feed, by: subscriber, model.engine) }

    private var composerBar: some View {
        VStack(spacing: 6) {
            SigningBanner()
            AttachmentStrip(tray: tray)
            if let r = replyTo {
                HStack {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                    Text("\(r.author): \(r.content)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    Spacer()
                    Button { cancelReply() } label: { Image(systemName: "xmark.circle.fill") }.foregroundStyle(.secondary)
                }
                .frame(height: 22).padding(.horizontal, 14)
            }
            if replyTo != nil { RecipientCount(choice: choice, text: text) { showCompose = true } }
            MentionSuggestions(text: $text, context: replyTo.map { [$0.pubkey] } ?? [])
            ProtectedChip(isOn: $protected).padding(.horizontal, 14)
            HStack(alignment: .bottom, spacing: 8) {
                AttachButton(tray: tray)
                EmojiPaletteButton(text: $text)
                HStack(alignment: .bottom, spacing: 0) {
                    PostTextField(placeholder: model.npub == nil ? L("投稿するには「自分」で鍵を設定") : (replyTo == nil ? L("いまどうしてる？") : L("返信を書く")),
                                  text: $text, focused: $composerFocused, tray: tray, fontSize: settings.bodySize, lines: 1...5, cursor: cursor)
                        .padding(.horizontal, 14).padding(.vertical, 9)
                    NowPlayingButton(cursor: cursor, tray: tray).padding(.trailing, 4)
                }
                .background(Capsule().fill(Color(.tertiarySystemFill)))
                .disabled(model.npub == nil)
                SendButton(disabled: (text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && tray.items.isEmpty) || tray.uploading || tray.hasFailed || model.npub == nil,
                           send: { send() }, sendWarned: { send(warning: $0) }, protected: $protected,
                           // a poll is a new post: not offered while replying or without a key
                           pollAction: composer && replyTo == nil && model.npub != nil ? { composerFocused = false; showPoll = true } : nil)
            }
            .padding(.horizontal, 10)
            if let e = error { Text(e).font(.caption).foregroundStyle(.red) }
        }
        .disabled(tray.sending)
        .asksToStartWhenSignedOut()
        .padding(.top, 6).padding(.bottom, 8)
        .background(.bar)
    }

    private func chooseRecipients(_ r: FeedRow) {
        guard model.npub != nil else { model.askToStart = true; return }
        paging.touched = true
        replyTo = r.asReplyTarget
        showCompose = true
    }

    private func cancelReply() { replyTo = nil; choice.clear() }

    /// The poll went out: the composer starts empty and follows our new post.
    private func pollSent() {
        text = ""; tray.clear(); error = nil; _protected.reset()
        jumpToLatest()
        awaitingMine = true
    }

    /// `warning`: NIP-36 reason ("" = none) when sent with a content warning.
    private func send(warning: String? = nil) {
        let submitted = text
        let recipient = replyTo?.id
        // those shown now, also when the photos take a while
        let people = recipient.flatMap { choice.chosen(for: $0) }
        if recipient != nil, people == nil { error = ReplyChoice.notHere; return }
        // let go of the keyboard before the bar is disabled for sending: a disabled
        // field that still holds focus gets it back (and the keyboard reopens) when
        // sending ends
        composerFocused = false
        tray.submit(engine: model.engine, settings: settings) {
            guard text == submitted, replyTo?.id == recipient else { return }
            publish(warning: warning, recipients: people)
        }
    }

    private func publish(warning: String?, recipients: [String]?) {
        let body = tray.compose(text)
        guard !body.isEmpty else { return }
        do {
            // a reply from the notifications may answer a channel message: the core decides
            let sent = try replyTo.map { try model.engine.replyToEvent(eventId: $0.id, content: body, contentWarning: warning, protected: protected, recipients: recipients) } ?? model.engine.postNote(content: body, replyTo: nil, contentWarning: warning, protected: protected)
            let wasReply = replyTo != nil
            text = ""; replyTo = nil; choice.clear(); tray.clear(); showCompose = false; _protected.reset()
            // notifications: the list stays where it was
            if wasReply && !composer { error = nil; return }
            error = (sent.isEmpty && model.engine.signerKind() == "local" && model.engine.connectedRelays() == 0) ? L("接続中のリレーがありません。つながったら自動で送ります") : nil
            jumpToLatest()
            // our note is stored asynchronously (or after the signer approves): follow it in
            awaitingMine = true
        } catch { self.error = error.message; if !showCompose { composerFocused = true } }
    }

    private func react(_ r: FeedRow) {
        let c = settings.defaultReaction
        let r = r.asReplyTarget   // a repost: react to the original note
        _ = try? model.engine.reactWith(noteId: r.id, author: r.pubkey, content: c.content, emojiUrl: c.url)
    }

    private func reload() {
        let v = model.engine.feedVersion(name: feed)
        guard v != version else { return }
        // after the head (time:count) come generations (meta, deletions, reactions):
        // when any changes, re-read the rows on screen
        let metaChanged = version.split(separator: ":").dropFirst(2) != v.split(separator: ":").dropFirst(2)
        // The last field is the mute generation. Rebuild this window on mute changes:
        // merging by ID would keep hidden notifications and miss newly unmuted rows.
        let mutesChanged = version.split(separator: ":").last != v.split(separator: ":").last
        version = v
        if rows.isEmpty || mutesChanged || (feed == "notifications" && atLatest && metaChanged) {
            let before = atLatest ? nil : (rows.last?.createdAt ?? travelUntil).map { $0 + 1 }
            if let first = rows.first {
                // rows that come back are not to push out the ones being read
                let limit = mutesChanged ? UInt32(Self.window) : max(Self.pageSize, UInt32(rows.count))
                var next = model.engine.feedPage(name: feed, limit: limit, before: before ?? History.now, floor: first.createdAt)
                if mutesChanged, next.count >= Self.window {
                    if olderState == .none { olderState = .idle }
                    // more came back than the window holds: keep the part around the row being read
                    if let id = paging.readingRow?(), let read = rows.first(where: { $0.id == id }), !next.contains(where: { $0.id == id }) {
                        let half = UInt32(Self.window / 2)
                        next = model.engine.feedPage(name: feed, limit: half, before: read.createdAt + 1, floor: first.createdAt)
                            + model.engine.feedPageAfter(name: feed, limit: half, after: read.createdAt, ceil: before ?? History.now)
                        atLatest = false
                        paging.solid = nil
                    }
                }
                rows = withMoment(next, shown: rows)
            }
            // (all of them may have been hidden)
            if rows.isEmpty { rows = model.engine.feed(name: feed, limit: Self.pageSize, before: before) }
            // too few to scroll, which is what loads older ones
            if mutesChanged, !rows.isEmpty, rows.count < 30 { loadOlder() }
            return
        }
        if atLatest, let last = rows.last {
            var seen = Set(rows.map(\.id))
            let add = model.engine.feedAfter(name: feed, after: last.createdAt > 0 ? last.createdAt - 1 : 0, limit: 500).filter { seen.insert($0.id).inserted }
            var next = rows + add
            if next.count > Self.window { next.removeFirst(next.count - Self.window); olderState = .idle }
            rows = next
            if awaitingMine, add.contains(where: { $0.mine }) {
                awaitingMine = false
                scrollToken &+= 1
            }
        }
        if metaChanged || atLatest { rows = refreshed(rows) }
        // posts deleted by their authors (NIP-09) leave the list at once
        // (reactions / zaps on a deleted note go too; reposts stay, showing "削除された")
        let gone = Set(model.engine.deletedAmong(ids: rows.flatMap { [$0.id] + ($0.target.map { [$0] } ?? []) }))
        if !gone.isEmpty {
            rows.removeAll { r in gone.contains(r.id) || ((r.kind == 7 || r.kind == 9735) && r.target.map { gone.contains($0) } == true) }
            rows = refreshed(rows)
        }
    }

    /// Re-read the rows on screen (names, pictures, target text that arrived later),
    /// adding rows that arrived dated inside the range shown.
    private func refreshed(_ list: [FeedRow]) -> [FeedRow] {
        guard let first = list.first, let last = list.last else { return list }
        let fresh = model.engine.feedPage(name: feed, limit: UInt32(list.count + 50), before: last.createdAt + 1, floor: first.createdAt)
        var next = mergedInRange(list, fresh, last: last.createdAt, at: \.createdAt)
        // the post opened from may not be one of this feed
        if let id = moment?.id, let i = next.firstIndex(where: { $0.id == id }), !fresh.contains(where: { $0.id == id }), let row = momentRow() {
            next[i] = row
        }
        return next
    }

    /// Show the feed at the time of a post: what is stored at once, the rest as it comes.
    private func openMoment(_ m: MomentRoute) {
        atLatest = false
        travelUntil = m.createdAt
        olderState = .idle
        paged = false
        paging.touched = false
        paging.solid = nil
        rows = withMoment(model.engine.feed(name: feed, limit: Self.pageSize, before: m.createdAt + 1), opening: true)
        version = model.engine.feedVersion(name: feed)
        travelFetching = true
        fill()
        loadNewer(ahead: true)
    }

    /// The post opened from, read on its own: the feed leaves out people not followed or muted.
    private func momentRow() -> FeedRow? {
        guard let moment, var row = model.engine.note(id: moment.id) else { return nil }
        if settings.feedReactions { row.reactions = model.engine.noteReactions(id: moment.id) }
        return row
    }

    /// `list` with the post opened from in its place, when that is in the stretch
    /// `list` covers or the post was among the rows `shown` before.
    private func withMoment(_ list: [FeedRow], shown: [FeedRow] = [], opening: Bool = false) -> [FeedRow] {
        guard let moment, !list.contains(where: { $0.id == moment.id }) else { return list }
        let at = moment.createdAt
        let inside = list.first.map { $0.createdAt <= at } == true && list.last.map { $0.createdAt >= at } == true
        guard opening || inside || shown.contains(where: { $0.id == moment.id }), let row = momentRow() else { return list }
        var next = list
        next.insert(row, at: list.firstIndex { $0.createdAt > at } ?? list.count)
        return next
    }

    /// Rows the relays have but the device misses, from the newest (or the travel
    /// point) down to the oldest row on screen.
    private func fill() {
        guard atLatest || travelUntil != nil, model.npub != nil || feed == "global" else { return }
        let travel = atLatest ? nil : travelUntil
        // the list may have been scrolled on past the travel point
        var top = travel.map { max($0, rows.last?.createdAt ?? 0) + 1 } ?? History.present
        if let moment, travel != nil {
            // scrolled on so far that the post itself is no longer among the rows
            if let first = rows.first, first.createdAt > moment.createdAt { return }
            // newer rows are filled going up from it (its date may be in the future)
            top = min(moment.createdAt + 1, History.present)
        }
        // newer rows may be added meanwhile (that sets `paged`)
        let paged = paged
        filling?.cancel()
        // this goes down to the oldest row too
        paging.checking?.cancel()
        paging.checking = nil
        filling = Task { [top] in
            let filled = await fillHoles(from: top, retries: travel == nil ? 4 : 0, few: { !paged && rows.filter { $0.createdAt < top }.count < 30 },
                                         settle: moment == nil && travel != nil && !paged)
            guard filled != .cancelled, !Task.isCancelled else { return }
            filling = nil
            paging.unsure = filled == .noAnswer ? top : nil
            travelFetching = moment != nil && paging.newer != nil
        }
    }

    /// Ask the relays for what is missing from `top` down to the oldest row, and put it
    /// in its place. `settle`: a jump back in time shows its end until the list is touched.
    private func fillHoles(from top: UInt64, retries: Int = 0, few: () -> Bool = { false }, settle: Bool = false) async -> History.Filled {
        let engine = model.engine, feed = feed
        let filled = await History.fill(engine, feed, top: top, retries: retries, oldest: { rows.first?.createdAt }, few: few) { floor, before in
            let settles = settle && !paging.touched
            let from = few() ? floor : max(floor, rows.first?.createdAt ?? 0)
            // newer than the rows here: shown by going on to them
            let to = atLatest || settles || rows.isEmpty ? before : min(before, rows.last!.createdAt + 1)
            let page = await History.away {
                History.stored(from, to, at: \FeedRow.createdAt) { engine.feedPage(name: feed, limit: 300, before: $0, floor: from) }
            }
            guard !Task.isCancelled, !page.isEmpty else { return }
            let end = rows.last { $0.createdAt < top }?.id
            let next = inserting(page, into: rows, at: \.createdAt)
            if settles, !paging.touched, let last = next.last(where: { $0.createdAt < top }), last.id != end {
                // the stored rows ended before the point gone back to: show that;
                // the newer rows follow again below
                rows = Array(next.filter { $0.createdAt < top }.suffix(Self.window))
                scrollToken &+= 1
                loadNewer(ahead: true)
            } else if next.count != rows.count {
                show(next)
            }
        }
        if case .tooLong(let floor) = filled, !Task.isCancelled { leaveOut(hole: floor) }
        return filled
    }

    /// Show these rows: when they are too many, the ones around the row being read.
    private func show(_ next: [FeedRow]) {
        let reading = paging.readingRow?().flatMap { id in next.firstIndex { $0.id == id } }
        let keep = rowsToKeep(count: next.count, most: Self.window, reading: reading)
        if keep.lowerBound > 0, olderState == .none { olderState = .idle }
        if keep.upperBound < next.count {
            atLatest = false
            paging.solid = paging.solid.map { min($0, next[keep.upperBound - 1].createdAt) }
        }
        rows = withMoment(Array(next[keep]), shown: rows)
    }

    /// A hole just below `hole` is too long to fill at once: only the side being read
    /// stays, the other one comes again by scrolling there.
    private func leaveOut(hole: UInt64) {
        guard let first = rows.first, first.createdAt < hole else { return }
        let read = paging.readingRow?().flatMap { id in rows.first { $0.id == id } } ?? rows.last!
        if read.createdAt >= hole {
            rows.removeAll { $0.createdAt < hole }
            if olderState == .none { olderState = .idle }
        } else {
            rows.removeAll { $0.createdAt >= hole }
            atLatest = false
            paging.solid = min(model.engine.historyCoveredAfter(name: feed, after: read.createdAt) - 1, rows.last!.createdAt)
        }
    }

    /// Older rows were shown from the device: ask for what may be missing between them.
    /// One that is running goes on down to the rows added meanwhile.
    private func checkOlder(from before: UInt64) {
        guard paging.checking == nil else { return }
        let top = max(before, paging.unsure ?? 0)
        paging.checking = Task {
            var (filled, oldest) = (History.Filled.done, rows.first?.createdAt)
            repeat {
                oldest = rows.first?.createdAt
                filled = await fillHoles(from: top)
            } while filled == .done && rows.first?.createdAt != oldest && !Task.isCancelled
            guard filled != .cancelled, !Task.isCancelled else { return }
            paging.checking = nil
            paging.unsure = filled == .noAnswer ? top : nil
        }
    }

    /// Home was opened or returned to: names and pictures on screen may have changed
    /// since. Waits for rows and a connection; the core limits how often it asks.
    private func refreshNames() {
        guard tabTag == 1 else { return }
        renaming?.cancel()
        renaming = Task {
            for i in 0..<20 {
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled else { return }
                let people = paging.visibleAuthors?() ?? []
                if !people.isEmpty, model.engine.refreshProfiles(pubkeys: people, waitForAll: i < 5) { return }
            }
        }
    }

    /// The statuses of the people on screen, also of those scrolled to. The core asks
    /// about nobody twice in ten minutes, and about nobody while the setting is off.
    private func refreshStatuses() {
        guard feed == "home" || feed == "global" else { return }
        statusing?.cancel()
        statusing = Task {
            var tries = 0
            while true {
                try? await Task.sleep(for: .seconds(2))
                guard !Task.isCancelled else { return }
                guard settings.feedStatuses, let people = paging.visibleAuthors?(), !people.isEmpty else { continue }
                _ = model.engine.refreshStatuses(pubkeys: people, waitForAll: tries < 5)
                tries += 1
            }
        }
    }

    /// Stored rows just above the oldest one.
    private func showOlder(than first: FeedRow) async -> Bool {
        let engine = model.engine, feed = feed
        let add = await History.away {
            engine.feedPage(name: feed, limit: Self.pageSize, before: first.createdAt, floor: 0)
                // the rest of the same second too
                + engine.feedPage(name: feed, limit: 200, before: first.createdAt + 1, floor: first.createdAt)
        }
        // the list went elsewhere meanwhile
        guard rows.first?.id == first.id else { return true }
        var seen = Set(rows.map(\.id))
        let new = add.filter { seen.insert($0.id).inserted }
        guard !new.isEmpty else { return false }
        var next = new.sorted { $0.createdAt < $1.createdAt } + rows
        if next.count > Self.window { next.removeLast(next.count - Self.window); atLatest = false; paging.solid = nil }
        rows = withMoment(next)
        paged = true
        return true
    }

    private func loadOlder() {
        guard olderState != .none, !paging.older, let first = rows.first else { return }
        // (the first page is still coming)
        if filling != nil, rows.count < 30 { return }
        paging.older = true
        // (a post dated in the future: relays answer up to now)
        let before = min(first.createdAt + 1, History.present)
        let engine = model.engine
        Task {
            defer { paging.older = false; if olderState == .fetching { olderState = .idle } }
            // a stretch without posts to show: keep going back
            for _ in 0..<9 {
                // what is stored at once, what is missing in between as it comes
                if await showOlder(than: first) { checkOlder(from: before); return }
                let floor = await History.covered(engine, feed, before)
                guard rows.first?.id == first.id else { return }
                if floor == 0 { olderState = .none; return }
                olderState = .fetching
                let ok = await History.load(engine, feed, before: floor)
                guard ok, rows.first?.id == first.id else { return }
            }
        }
    }

    /// Going on to newer posts, from a travel point or after scrolling far back.
    private func loadNewer() { loadNewer(ahead: false) }

    /// `ahead`: right after a jump, before the user scrolls: stays in time travel
    /// even when there is nothing newer.
    private func loadNewer(ahead: Bool) {
        guard !atLatest, let end = rows.last?.createdAt else { return }
        if !ahead {
            // what is stored at once; holes before it are filled below, from here on
            if paging.solid == nil { paging.solid = end }
            addNewer(model.engine.feedPageAfter(name: feed, limit: Self.pageSize, after: end, ceil: History.now))
            guard paging.newer == nil else { return }
        }
        paging.newer?.cancel()
        paging.newerRun += 1
        let run = paging.newerRun
        let engine = model.engine, feed = feed
        // ask for about as long a stretch as a page took so far
        var span = max(600, end - rows[max(0, rows.count - Int(Self.pageSize))].createdAt)
        let step = moment == nil ? UInt64(max(5, settings.timeTravelMinutes)) * 60 : 3600
        if ahead { paging.solid = travelUntil.map { min($0, History.present - 1) } }
        paging.newer = Task {
            defer { if paging.newerRun == run { paging.newer = nil; if filling == nil { travelFetching = false } } }
            if ahead, let t = travelUntil {
                // what the device has can be scrolled to at once; holes are filled below
                let offline = moment != nil && engine.connectedRelays() == 0
                let ceil = offline ? History.now : min(t + step, History.now)
                let stored = await History.away { engine.feedPageAfter(name: feed, limit: Self.pageSize, after: t, ceil: ceil) }
                guard !Task.isCancelled, !atLatest else { return }
                addNewer(stored)
            }
            var asked = 0
            while asked < 12 {
                guard !Task.isCancelled, !atLatest, let last = rows.last?.createdAt else { return }
                // up to here there are no holes (it may be past the last row, over a
                // stretch without posts: going back to that row would never end)
                let base = paging.solid ?? last
                var up = await History.away { engine.historyCoveredAfter(name: feed, after: base) }
                guard !Task.isCancelled, !atLatest else { return }
                // up to a moment ago: the live subscription has the rest
                let latest = up + 60 >= History.present
                if latest { up = History.now }
                if up > base + 1 {
                    let page = await History.away {
                        // the rest of the same second too
                        engine.feedPage(name: feed, limit: 200, before: base + 1, floor: base)
                            + engine.feedPageAfter(name: feed, limit: Self.pageSize, after: base, ceil: up)
                    }
                    guard !Task.isCancelled, !atLatest else { return }
                    let reached = page.last.map(\.createdAt).flatMap { $0 > base ? $0 : nil }
                    paging.solid = reached ?? (up - 1)
                    addNewer(page)
                    if let reached {
                        // around a post: enough to fill the screen below it too
                        let few = ahead && moment.map { m in rows.filter { $0.createdAt > m.createdAt }.count < 30 } == true
                        if reached > last, !few { return }
                        continue
                    }
                    if latest {
                        if ahead { return }
                        // nothing newer than the last row: follow the latest again
                        travelUntil = nil
                        atLatest = true
                        return
                    }
                    continue
                }
                travelFetching = true
                asked += 1
                let ok = await History.away { [span] in engine.loadHistoryAfter(name: feed, after: base, span: span) }
                guard !Task.isCancelled, !atLatest else { return }
                if !ok {
                    // offline: go on with what is stored
                    let offline = engine.connectedRelays() == 0
                    guard offline || moment != nil else { return }
                    let page = await History.away { engine.feedPageAfter(name: feed, limit: Self.pageSize, after: last, ceil: History.now) }
                    guard !Task.isCancelled, !atLatest else { return }
                    if !addNewer(page), !ahead, offline {
                        travelUntil = nil
                        atLatest = true
                    }
                    return
                }
                span = min(span * 2, 365 * 86400)
            }
        }
    }

    /// Put newer rows (or ones missing in between) in their place.
    @discardableResult
    private func addNewer(_ add: [FeedRow]) -> Bool {
        let next = inserting(add, into: rows, at: \.createdAt)
        guard next.count != rows.count else { return false }
        show(next)
        paged = true
        return true
    }

    private func jumpToLatest() {
        atLatest = true
        olderState = .idle
        travelUntil = nil
        travelFetching = false
        paged = false
        paging.touched = true
        paging.newer?.cancel()
        paging.solid = nil
        rows = model.engine.feed(name: feed, limit: Self.pageSize, before: nil)
        scrollToken &+= 1
        fill()
    }

    /// Keep the current window in place until the first explicit time step.
    private func freezeTimeline() {
        travelUntil = UInt64(Date().timeIntervalSince1970)
        atLatest = false
        // the filling for "latest" that was running no longer applies
        if filling != nil { fill() }
    }

    /// Go back by the configured period from what is shown now.
    private func travelBack() {
        let now = UInt64(Date().timeIntervalSince1970)
        let base = travelUntil ?? now
        let step = UInt64(max(5, settings.timeTravelMinutes)) * 60
        let t = base > step ? base - step : 0
        travelUntil = t
        paged = false
        paging.touched = false
        paging.solid = nil
        paging.newer?.cancel()
        showTravel(t)
        travelFetching = true
        fill()
        // at the same time, so the list goes on to newer posts right away
        loadNewer(ahead: true)
    }

    /// Show the page that ends at `t` (inclusive), scrolled to its bottom.
    private func showTravel(_ t: UInt64) {
        let page = model.engine.feed(name: feed, limit: Self.pageSize, before: t + 1)
        if page.map(\.id) != rows.map(\.id) {
            rows = page
            scrollToken &+= 1
        }
        atLatest = false
        olderState = .idle
    }
}

struct FeedList: UIViewRepresentable {
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openSearch) private var openSearch
    @Environment(\.openNote) private var openNote
    @Environment(\.openSong) private var openSong
    let rows: [FeedRow]
    let settings: Settings
    let bubbles: Bool
    let newestFirst: Bool
    var header: AnyView? = nil
    var pinned: [FeedRow] = []
    var pinsOpen = false
    var onPins: () -> Void = {}
    let olderState: ChannelView.OlderState
    let followsLatest: Bool
    var scrollToken = 0
    var paging: Paging?
    /// a row set off from the others, in the middle of the screen until the user scrolls
    var marked: String?
    let onReply: (FeedRow) -> Void
    let onChooseRecipients: (FeedRow) -> Void
    let onReact: (FeedRow) -> Void
    let onTop: () -> Void
    let onBottom: () -> Void
    let onJumpLatest: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    /// item id of the header cell (always the first item when there is a header)
    static let headerId = "__header"
    /// the pinned posts between the header and the posts: a heading, the rows
    /// (they may be in the list too, so their ids differ), and what ends them
    static let pinsId = "__pins"
    static let pinPrefix = "__pin:"
    static let pinsEndPrefix = "__pinsEnd:"

    private var pinIds: [String] {
        guard header != nil, !pinned.isEmpty else { return [] }
        // the end says how many are hidden, or that they can be hidden again
        let end = pinned.count == 1 ? "" : pinsOpen ? "open" : String(pinned.count - 1)
        return [Self.pinsId] + pinned.prefix(pinsOpen ? pinned.count : 1).map { Self.pinPrefix + $0.id } + [Self.pinsEndPrefix + end]
    }

    func makeUIView(context: Context) -> UIView {
        let container = KeepBottomContainer()
        let top = newestFirst
        context.coordinator.newestFirst = top
        context.coordinator.header = header
        var cfg = UICollectionLayoutListConfiguration(appearance: .plain)
        cfg.showsSeparators = true
        cfg.backgroundColor = .systemBackground
        cfg.itemSeparatorHandler = { [weak co = context.coordinator] ip, c in
            guard let co, ip.item < co.ids.count else { return c }
            let id = co.ids[ip.item]
            var c = c
            // the heading belongs to the pinned post; a band ends the pinned ones
            if id == FeedList.pinsId || id.hasPrefix(FeedList.pinsEndPrefix) { c.bottomSeparatorVisibility = .hidden }
            return c
        }
        // the "older history" row sits where older posts are: top, or bottom when newest is first
        if top { cfg.footerMode = .supplementary } else { cfg.headerMode = .supplementary }
        let cv = RowsCollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.unpinnedList(using: cfg))
        // cards that load later (link preview, quote, drawing) change a row's height:
        // let the cell grow / shrink instead of overlapping the next row
        cv.selfSizingInvalidation = .enabledIncludingConstraints
        cv.keyboardDismissMode = .interactive
        KeyboardTapDismiss.install(on: cv)
        // newest at the bottom: keep the bottom in view when the keyboard comes up.
        // newest at the top: the top stays put by itself.
        container.scrollView = top ? nil : cv
        // the system "scroll to top" would page older history in again and again
        cv.scrollsToTop = false
        cv.delegate = context.coordinator
        cv.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(cv)
        NSLayoutConstraint.activate([
            cv.topAnchor.constraint(equalTo: container.topAnchor), cv.bottomAnchor.constraint(equalTo: container.bottomAnchor),
            cv.leadingAnchor.constraint(equalTo: container.leadingAnchor), cv.trailingAnchor.constraint(equalTo: container.trailingAnchor),
        ])
        let co = context.coordinator
        co.cv = cv
        cv.postsOfRow = { [weak co] in co?.posts(ofRow: $0) ?? [] }
        co.marked = marked
        if marked != nil {
            // pictures and cards that load later must not push the marked row away
            co.sizeWatch = cv.observe(\.contentSize, options: [.old, .new]) { [weak co] _, ch in
                guard ch.oldValue != ch.newValue else { return }
                DispatchQueue.main.async { co?.holdMarked() }
            }
        }
        let headerReg = UICollectionView.CellRegistration<RowCell, String> { [weak co] cell, _, _ in
            guard let co, let h = co.header else { return }
            cell.contentConfiguration = UIHostingConfiguration { h.environment(\.locale, Settings.shared.language.locale) }.margins(.all, 0)
            cell.backgroundConfiguration = .clear()
        }
        let reg = UICollectionView.CellRegistration<RowCell, String> { [weak co] cell, _, id in
            guard let co, let r = co.byId[id] else { return }
            cell.contentConfiguration = UIHostingConfiguration {
                FeedRowView(r: r, bubbles: co.bubbles, settings: co.settings ?? Settings.shared, onReply: { [weak co] in co?.onReply?(r) }, onChooseRecipients: { [weak co] in co?.onChooseRecipients?(r) }, onReact: { [weak co] in co?.onReact?(r) })
                    .environment(\.openProfile, co.openProfile)
                    .environment(\.openSearch, co.openSearch)
                    .environment(\.openNote, co.openNote)
                    .environment(\.openSong, co.openSong)
                    .environmentObject(AppModel.shared!)
                    .environmentObject(Settings.shared)
                    .environment(\.locale, Settings.shared.language.locale)
            }
            .margins(.vertical, 8)
            var background = UIBackgroundConfiguration.clear()
            if id == co.marked { background.backgroundColor = UIColor(Theme.accentBg) }
            cell.backgroundConfiguration = background
        }
        let pinsReg = UICollectionView.CellRegistration<RowCell, String> { [weak co] cell, _, id in
            cell.contentConfiguration = UIHostingConfiguration {
                Group {
                    if id == FeedList.pinsId {
                        PinsHeading()
                    } else {
                        PinsEnd(state: String(id.dropFirst(FeedList.pinsEndPrefix.count))) { [weak co] in co?.onPins?() }
                    }
                }
                .environment(\.locale, Settings.shared.language.locale)
            }
            .margins(.all, 0)
            cell.backgroundConfiguration = .clear()
        }
        let header = UICollectionView.SupplementaryRegistration<UICollectionViewListCell>(elementKind: top ? UICollectionView.elementKindSectionFooter : UICollectionView.elementKindSectionHeader) { [weak co] cell, _, _ in
            co?.historyCell = cell
            co?.showHistoryState()
            cell.backgroundConfiguration = .clear()
        }
        co.dataSource = UICollectionViewDiffableDataSource<Int, String>(collectionView: cv) { cv, ip, id in
            let special = id == FeedList.headerId ? headerReg : id == FeedList.pinsId || id.hasPrefix(FeedList.pinsEndPrefix) ? pinsReg : reg
            return cv.dequeueConfiguredReusableCell(using: special, for: ip, item: id)
        }
        co.dataSource?.supplementaryViewProvider = { cv, _, ip in cv.dequeueConfiguredReusableSupplementary(using: header, for: ip) }
        let jump = UIButton(configuration: {
            var c = UIButton.Configuration.filled()
            c.title = top ? L("↑ 最新へ") : L("↓ 最新へ"); c.baseBackgroundColor = .secondarySystemBackground; c.baseForegroundColor = .label; c.cornerStyle = .capsule
            return c
        }())
        jump.translatesAutoresizingMaskIntoConstraints = false
        jump.isHidden = true
        jump.addAction(UIAction { [weak co] _ in co?.jumpToLatest() }, for: .touchUpInside)
        container.addSubview(jump)
        NSLayoutConstraint.activate([
            jump.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -14),
            top ? jump.topAnchor.constraint(equalTo: container.topAnchor, constant: 12) : jump.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -12),
        ])
        co.jumpButton = jump
        return container
    }

    func updateUIView(_ view: UIView, context: Context) {
        let co = context.coordinator
        guard let cv = co.cv else { return }
        // (SwiftUI's own hiding does not reach the cells)
        view.accessibilityElementsHidden = context.environment.behindMedia
        co.settings = settings
        co.onReply = onReply; co.onChooseRecipients = onChooseRecipients; co.onReact = onReact; co.onTop = onTop; co.onBottom = onBottom; co.onJumpLatest = onJumpLatest; co.onPins = onPins
        co.openProfile = openProfile
        co.openSearch = openSearch
        co.openNote = openNote
        co.openSong = openSong
        co.followsLatest = followsLatest
        co.paging = paging
        paging?.visibleAuthors = { [weak co] in co?.visibleAuthors() ?? [] }
        paging?.readingRow = { [weak co] in co.flatMap { co in co.cv?.rowToHold(of: co.ids, kept: Set(co.byId.keys))?.id } }
        // UIHostingConfiguration creates separate roots, outside the app locale environment.
        let locale = settings.language.locale
        if co.olderState != olderState {
            co.olderState = olderState
            // only the history row: reloading the section would rebuild every row on
            // screen, in the middle of scrolling
            co.showHistoryState()
        }
        if co.locale != locale {
            co.locale = locale
            co.jumpButton?.configuration?.title = co.newestFirst ? L("↑ 最新へ") : L("↓ 最新へ")
            if let ds = co.dataSource, !co.ids.isEmpty {
                var snap = ds.snapshot()
                snap.reloadSections([0])
                ds.apply(snap, animatingDifferences: false)
            }
        }
        let pinIds = pinIds
        let byId = Dictionary(rows.map { ($0.id, $0) } + pinned.map { (Self.pinPrefix + $0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var seen = Set<String>()
        let chrono = rows.map(\.id).filter { seen.insert($0).inserted }
        let top = co.newestFirst
        // the header (profile) is redrawn whenever the parent passes a new one
        co.header = header
        if header != nil, co.ids.first == FeedList.headerId, let ds = co.dataSource {
            var snap = ds.snapshot()
            if snap.itemIdentifiers.contains(FeedList.headerId) {
                snap.reconfigureItems([FeedList.headerId])
                ds.apply(snap, animatingDifferences: false)
            }
        }
        let ids = (header == nil ? [] : [FeedList.headerId]) + pinIds + (top ? Array(chrono.reversed()) : chrono)
        let changed = ids.filter { id in co.byId[id].map { $0 != byId[id] } ?? false }
        let forceBottom = co.scrollToken != scrollToken
        co.scrollToken = scrollToken
        let relayout = co.fontStep != settings.fontStep || co.bubbles != bubbles
        if forceBottom && ids == co.ids && !relayout && changed.isEmpty {
            if !ids.isEmpty { if top { cv.safeScrollToItem(at: IndexPath(item: 0, section: 0), at: .top, animated: true) } else { cv.scrollToLastItem(animated: true) } }
            co.updateJump()
            return
        }
        guard ids != co.ids || relayout || !changed.isEmpty else { return }
        // "at the latest edge": the bottom, or the top when newest is first
        // a finger on the list wins: no jump to the latest edge while it scrolls
        let atBottom = !cv.userScrolling && (top
            ? cv.contentOffset.y + cv.adjustedContentInset.top <= 80
            : cv.contentOffset.y + cv.bounds.height >= cv.contentSize.height - 80)
        let first = co.ids.isEmpty || forceBottom
        co.bubbles = bubbles
        // only the pinned posts came, opened or closed: what is on screen stays
        let pinsOnly = !first && pinIds != co.pinIds && ids.dropFirst(1 + pinIds.count).elementsEqual(co.ids.dropFirst(1 + co.pinIds.count))
        let pinsToggled = co.pinsOpen != pinsOpen
        co.pinsOpen = pinsOpen
        let offsetY = cv.contentOffset.y
        let anchor: (id: String, y: CGFloat)? = {
            guard !first else { return nil }
            guard pinsOnly else { return cv.rowToHold(of: co.ids, kept: Set(ids)) }
            guard let ip = cv.indexPathsForVisibleItems.sorted().first(where: {
                // a pinned row may be the one that went: hold on to a post of the list
                $0.item < co.ids.count && (pinsToggled || !co.pinIds.contains(co.ids[$0.item]))
            }), let a = cv.layoutAttributesForItem(at: ip) else { return nil }
            return (co.ids[ip.item], a.frame.minY - offsetY)
        }()
        // older history arrived at the far end from the latest edge
        let prepended = top ? false : (!first && co.ids.first != ids.first && ids.contains(co.ids.first ?? ""))
        co.pinIds = pinIds
        co.byId = byId; co.ids = ids; co.fontStep = settings.fontStep
        var snap = NSDiffableDataSourceSnapshot<Int, String>()
        snap.appendSections([0]); snap.appendItems(ids)
        if relayout { snap.reconfigureItems(ids) } else if !changed.isEmpty { snap.reconfigureItems(changed) }
        // newer rows added below the travel point: stay, do not follow them down
        if !first || marked != nil, !followsLatest, !top { (view as? KeepBottomContainer)?.unpin() }
        let toMarked = co.holdsMarked || (first && !followsLatest && marked.map(ids.contains) == true)
        let toLatest = !ids.isEmpty && (first || (atBottom && followsLatest && !prepended && !pinsOnly))
        var held = false
        co.applying = true
        co.dataSource?.apply(snap, animatingDifferences: false) {
            defer { co.applying = false }
            if toMarked {
                co.placeMarked()
            } else if toLatest {
                if top {
                    // newest first: stay at the top
                    let firstIP = IndexPath(item: 0, section: 0)
                    cv.layoutIfNeeded(); cv.safeScrollToItem(at: firstIP, at: .top, animated: false)
                } else {
                    let last = IndexPath(item: ids.count - 1, section: 0)
                    cv.layoutIfNeeded(); cv.safeScrollToItem(at: last, at: .bottom, animated: false)
                    DispatchQueue.main.async { cv.layoutIfNeeded(); cv.safeScrollToItem(at: last, at: .bottom, animated: false) }
                }
            } else if let a = anchor, let i = ids.firstIndex(of: a.id) {
                if cv.userScrolling {
                    cv.layoutIfNeeded()
                    if !held, let attr = cv.layoutAttributesForItem(at: IndexPath(item: i, section: 0)) { cv.keepAnchor(movedBy: attr.frame.minY - (a.y + offsetY)) }
                } else {
                    cv.holdRow(i, at: a.y)
                }
            } else if pinsOnly, let i = ids.firstIndex(of: Self.pinsId) {
                // closed from further down: back to the pinned post
                cv.layoutIfNeeded(); cv.safeScrollToItem(at: IndexPath(item: i, section: 0), at: .top, animated: false)
            }
            co.updateJump()
        }
        // the completion can come a frame or two later: no frame may show the rows moved
        if !toMarked, !toLatest, !cv.userScrolling, let a = anchor, let i = ids.firstIndex(of: a.id) {
            cv.holdRow(i, at: a.y)
            held = true
        }
        if !changed.isEmpty { cv.layoutVisibleCellsAgain() }
    }

    final class Coordinator: NSObject, UICollectionViewDelegate {
        weak var cv: UICollectionView?
        weak var jumpButton: UIButton?
        var dataSource: UICollectionViewDiffableDataSource<Int, String>?
        var byId: [String: FeedRow] = [:]
        var ids: [String] = []
        var pinIds: [String] = []
        var pinsOpen = false
        var scrollToken = 0
        var locale: Locale?
        var fontStep = -1
        var bubbles = false
        var settings: Settings?
        var olderState: ChannelView.OlderState = .idle
        var followsLatest = true
        var applying = false
        /// newest posts at the top (the list is shown in reverse)
        var newestFirst = false
        var header: AnyView?
        var onReply: ((FeedRow) -> Void)?
        var onChooseRecipients: ((FeedRow) -> Void)?
        var onReact: ((FeedRow) -> Void)?
        var onTop: (() -> Void)?
        var onBottom: (() -> Void)?
        var onJumpLatest: (() -> Void)?
        var onPins: (() -> Void)?
        var openProfile = OpenProfileAction { _ in }
        var openSearch = OpenSearchAction { _ in }
        var openNote = OpenNoteAction { _, _ in }
        var openSong = OpenSongAction { _, _, _ in }

        func collectionView(_ cv: UICollectionView, didSelectItemAt ip: IndexPath) {
            cv.deselectItem(at: ip, animated: true)
            guard ip.item < ids.count, let r = byId[ids[ip.item]] else { return }
            // a reaction / repost opens what it points at; a note opens itself.
            // A Yo points at a profile (kind 0), so it opens the Yo event itself.
            let target = r.isYo ? r.id : ((r.kind == 6 || r.kind == 16 || r.kind == 7 || r.kind == 9735) ? r.target : r.id)
            if let t = target { openNote(t) }
        }

        /// The events a row shows (a row of notifications stands for several).
        func posts(ofRow i: Int) -> [String] {
            guard i < ids.count, let r = byId[ids[i]] else { return [] }
            return NotificationGroup.members[r.id].map { $0.map(\.id) } ?? [r.id]
        }

        /// Everyone whose name or picture is on screen as an author.
        func visibleAuthors() -> [String] {
            guard let cv, cv.window != nil else { return [] }
            return cv.indexPathsForVisibleItems.filter { $0.item < ids.count }.compactMap { byId[ids[$0.item]] }
                .filter { $0.zap?.anonymous != true } // a key used once has no profile to refresh
                .flatMap { [$0.pubkey] + ($0.reposted.map { [$0.pubkey] } ?? []) }
        }

        var marked: String?
        var sizeWatch: NSKeyValueObservation?

        /// Where the user's scrolling left the marked row, from the top of the visible
        /// part (nil: it went off the screen), and how high that part was then.
        private var markedPlace: (y: CGFloat, height: CGFloat)?

        private func visibleHeight(_ cv: UICollectionView) -> CGFloat {
            cv.bounds.height - cv.adjustedContentInset.top - cv.adjustedContentInset.bottom
        }

        /// The marked row stays where it is whatever loads around it: in the middle
        /// at first, then where the user scrolled it to, while it is on screen.
        var holdsMarked: Bool {
            guard let marked, let cv, let paging else { return false }
            return !followsLatest && !cv.userScrolling && ids.contains(marked) && (!paging.touched || markedPlace != nil)
        }

        func holdMarked() {
            if !applying, holdsMarked { placeMarked() }
        }

        /// Remember where the marked row is now.
        func noteMarked() {
            markedPlace = nil
            guard let marked, let cv, let i = ids.firstIndex(of: marked) else { return }
            let ip = IndexPath(item: i, section: 0)
            guard cv.indexPathsForVisibleItems.contains(ip), let row = cv.layoutAttributesForItem(at: ip)?.frame else { return }
            markedPlace = (row.minY - cv.contentOffset.y - cv.adjustedContentInset.top, visibleHeight(cv))
        }

        /// Rows get their real heights only once laid out: settles in a few rounds.
        func placeMarked() {
            guard let cv, let marked, let i = ids.firstIndex(of: marked) else { return }
            let ip = IndexPath(item: i, section: 0)
            let touched = paging?.touched == true
            // the keyboard came or went: the list has moved for that already
            if touched, let p = markedPlace, abs(p.height - visibleHeight(cv)) > 0.5 { noteMarked(); return }
            cv.layoutIfNeeded()
            if !cv.indexPathsForVisibleItems.contains(ip) { cv.safeScrollToItem(at: ip, at: .centeredVertically, animated: false) }
            for _ in 0..<4 {
                cv.layoutIfNeeded()
                guard i < cv.numberOfItems(inSection: 0), let row = cv.layoutAttributesForItem(at: ip)?.frame else { return }
                let inset = cv.adjustedContentInset
                // in the middle; a post taller than the screen starts at the top
                let place = touched ? markedPlace?.y : nil
                let wanted = row.minY - inset.top - (place ?? max(0, (visibleHeight(cv) - row.height) / 2))
                let end = cv.contentSize.height - cv.bounds.height + inset.bottom
                let y = max(-inset.top, min(wanted, end))
                guard abs(y - cv.contentOffset.y) > 0.5 else { return }
                cv.contentOffset.y = y
            }
        }

        func scrollViewDidEndDragging(_ sv: UIScrollView, willDecelerate: Bool) { if !willDecelerate { noteMarked() } }
        func scrollViewDidEndDecelerating(_ sv: UIScrollView) { noteMarked() }

        weak var paging: Paging?
        weak var historyCell: UICollectionViewListCell?
        func showHistoryState() {
            let state = olderState
            historyCell?.contentConfiguration = UIHostingConfiguration { HistoryHeader(state: state).environment(\.locale, Settings.shared.language.locale) }
        }

        func scrollViewDidScroll(_ sv: UIScrollView) {
            (sv.superview as? KeepBottomContainer)?.scrolled()
            if sv.userScrolling {
                paging?.touched = true
                if marked != nil { noteMarked() }
            }
            guard !applying, !ids.isEmpty else { return }
            let nearTop = sv.contentOffset.y + sv.adjustedContentInset.top < sv.bounds.height * 1.5
            let nearBottom = sv.contentOffset.y + sv.bounds.height > sv.contentSize.height - sv.bounds.height * 1.5
            // onTop loads older posts, onBottom newer ones (when not following the latest)
            let nearOlder = newestFirst ? nearBottom : nearTop
            let nearNewer = newestFirst ? nearTop : nearBottom
            if nearOlder { DispatchQueue.main.async { self.onTop?() } }
            // by hand only: right after a jump the list stays where it went
            if nearNewer, !followsLatest, sv.userScrolling { DispatchQueue.main.async { self.onBottom?() } }
            updateJump()
        }

        func updateJump() {
            guard let cv else { return }
            let far = newestFirst
                ? cv.contentOffset.y + cv.adjustedContentInset.top > cv.bounds.height * 2
                : cv.contentOffset.y + cv.bounds.height < cv.contentSize.height - cv.bounds.height * 2
            jumpButton?.isHidden = !(far || !followsLatest)
        }

        func jumpToLatest() {
            if followsLatest, let cv, !ids.isEmpty {
                if newestFirst { cv.safeScrollToItem(at: IndexPath(item: 0, section: 0), at: .top, animated: true) } else { cv.scrollToLastItem(animated: true) }
            } else { ids = []; onJumpLatest?() }
        }

        func collectionView(_ cv: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
            guard !cv.holdsReplyButton(at: point), let ip = indexPaths.first, ip.item < ids.count, let r = byId[ids[ip.item]] else { return nil }
            return UIContextMenuConfiguration(actionProvider: { _ in
                UIMenu(children: [
                    UIAction(title: L("返信"), image: UIImage(systemName: "arrowshape.turn.up.left")) { [weak self] _ in self?.onReply?(r) },
                    UIAction(title: L("宛先を選んで返信"), image: UIImage(systemName: "person.2")) { [weak self] _ in self?.onChooseRecipients?(r) },
                    UIAction(title: L("いいね"), image: UIImage(systemName: "heart")) { [weak self] _ in self?.onReact?(r) },
                    UIAction(title: L("コピー"), image: UIImage(systemName: "doc.on.doc")) { _ in UIPasteboard.general.string = r.content },
                ] + BroadcastPost.actions(r.id) + BookmarkPost.actions(r.id) + PinPost.actions(r.id) + (r.mine ? [
                    UIAction(title: L("この投稿を消す"), image: UIImage(systemName: "trash"), attributes: .destructive) { _ in DeletePost.confirm(r.id) },
                ] : [
                    UIAction(title: L("%@ さんをこの端末でミュート", r.shownAuthor), image: UIImage(systemName: "speaker.slash")) { _ in _ = try? AppModel.shared?.engine.setMutedLocal(pubkey: r.pubkey, mute: true) },
                    UIAction(title: L("通報"), image: UIImage(systemName: "exclamationmark.bubble"), attributes: .destructive) { _ in AppModel.shared?.reportTarget = ReportTarget(pubkey: r.pubkey, name: r.author, noteId: r.id) },
                ]))
            })
        }
    }
}

extension FeedRow {
    /// Replying to a repost replies to the reposted note.
    var asReplyTarget: FeedRow {
        guard kind == 6 || kind == 16, let o = reposted else { return self }
        var r = self
        r.id = o.id
        r.pubkey = o.pubkey
        r.author = o.author
        r.content = o.segments.map { s -> String in
            switch s {
            case .text(let t): return t
            case .link(let u), .image(let u), .video(let u): return u
            default: return ""
            }
        }.joined()
        r.kind = 1
        r.reposted = nil
        return r
    }
}

private struct PinsHeading: View {
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "pin.fill").accessibilityHidden(true)
            Text("ピン留め")
        }
        .font(.footnote.bold()).foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 4)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// Shows or hides the other pinned posts, and sets the pinned ones off from the posts.
private struct PinsEnd: View {
    /// "": a single one, "open": all are shown, else how many are hidden
    let state: String
    let toggle: () -> Void
    var body: some View {
        VStack(spacing: 0) {
            if !state.isEmpty {
                Button(action: toggle) {
                    Text(state == "open" ? L("閉じる") : L("ほか %@ 件を見る", state))
                        .font(.footnote.bold()).foregroundStyle(Theme.accent)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Color(.secondarySystemBackground).frame(height: 8).accessibilityHidden(true)
        }
    }
}

struct FeedRowView: View {
    let r: FeedRow
    let bubbles: Bool
    let settings: Settings
    let onReply: () -> Void
    let onChooseRecipients: () -> Void
    let onReact: () -> Void
    @Environment(\.openProfile) private var openProfile

    var body: some View {
        if bubbles, r.kind == 1 || r.kind == 1068 || r.reposted != nil {
            bubble
        } else if r.isYo {
            YoRowView(r: r, settings: settings)
        } else if r.kind == 9735, let only = NotificationGroup.members[r.id].map({ $0.count == 1 ? $0.first : nil }) ?? r {
            ZapNotificationView(r: only, settings: settings)
        } else if let g = NotificationGroup.members[r.id] {
            GroupedNotificationView(rows: g, settings: settings)
        } else if r.kind == 6 || r.kind == 16, let o = r.reposted {
            repost(o)
        } else if r.kind == 6 || r.kind == 16 {
            // original deleted (NIP-09) or not found yet: never shown from a copy
            HStack(spacing: 5) {
                Image(systemName: "arrow.2.squarepath").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.ok)
                Text(L("%@ がリポスト", r.author)).font(.system(size: 12, weight: .semibold)).foregroundStyle(.secondary).lineLimit(1)
                Text("・元の投稿は削除されたか、見つかりません").font(.system(size: 12)).foregroundStyle(.tertiary).lineLimit(1)
            }
            .padding(.leading, 26).padding(.vertical, 2)
        } else {
            single
        }
    }

    private var bubble: some View {
        let original = r.reposted
        let target = r.asReplyTarget
        let outgoing = original == nil ? r.mine : target.pubkey == AppModel.shared?.engine.myPubkey()
        return VStack(alignment: outgoing ? .trailing : .leading, spacing: 4) {
            if original != nil {
                Label(L("%@ がリポスト", r.author), systemImage: "arrow.2.squarepath")
                    .font(.caption).foregroundStyle(.secondary)
                    .onTapGesture { openProfile(r.pubkey) }
            }
            bubbleBody(r: r, original: original, target: target, outgoing: outgoing)
                .id(original?.id ?? r.id)
        }
    }

    private func bubbleBody(r: FeedRow, original: RepostedNote?, target: FeedRow, outgoing: Bool) -> some View {
        let segments = original?.segments ?? r.segments
        let author = target.author
        let pk = target.pubkey
        let id = target.id
        let client = original == nil ? r.client : original?.client
        let picture = original == nil ? r.picture : original?.picture
        let preview = original == nil ? r.targetContent : original?.replyToContent
        return VStack(alignment: outgoing ? .trailing : .leading, spacing: 4) {
            HStack(alignment: .bottom, spacing: 8) {
                if outgoing {
                    Spacer(minLength: 50)
                } else {
                    RemoteImage(url: picture, size: 30) {
                        Theme.color(for: pk).overlay(Text(String(author.prefix(1))).foregroundStyle(.white))
                    }
                    .clipShape(Circle()).contentShape(Circle()).onTapGesture { openProfile(pk) }
                }
                VStack(alignment: .leading, spacing: 3) {
                    if !outgoing {
                        Text(author).font(.system(size: 12, weight: .bold)).foregroundStyle(Theme.color(for: pk))
                            .lineLimit(1).onTapGesture { openProfile(pk) }
                            .songAction(pk, event: r.statusSong, line: r.status)
                    }
                    if let preview, !preview.isEmpty {
                        Text(preview).font(.system(size: settings.bodySize - 3)).lineLimit(3)
                            .foregroundStyle(outgoing ? Color.white.opacity(0.8) : .secondary)
                            .padding(.leading, 9)
                            .overlay(alignment: .leading) { Rectangle().fill(outgoing ? Color.white : Theme.accent).frame(width: 3) }
                    }
                    ContentWarningCover(id: id, reason: original.map(\.contentWarning) ?? r.contentWarning, onAccent: outgoing) {
                        RichContent(segments: segments, fontSize: settings.bodySize,
                                    foreground: outgoing ? .white : .primary, linkColor: outgoing ? .white : Theme.accent, foldID: id)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if original == nil, r.kind == 1068 { PollCard(id: r.id).frame(minWidth: 200) }
                }
                .padding(.horizontal, 12).padding(.vertical, 8)
                .background(RoundedRectangle(cornerRadius: 18).fill(outgoing ? Theme.mine : Theme.bubble))
                if !outgoing { Spacer(minLength: 40) }
            }
            HStack(spacing: 5) {
                ProtectedMark(shown: original?.protected ?? r.protected)
                Text(TimeFormat.string(original?.createdAt ?? r.createdAt, settings: settings)).monospacedDigit().fixedSize()
                if settings.showVia, let client { Text("via \(client)").lineLimit(1) }
                if let s = r.status { StatusLine(text: s, segments: r.statusSegments, song: r.statusSong, pubkey: pk, above: 3) }
            }.font(.caption2).foregroundStyle(.secondary).padding(.leading, outgoing ? 0 : 38)
            if settings.feedReactions {
                ReactionRow(reactions: r.reactions, noteId: id, author: pk, trailing: outgoing)
                    .padding(.leading, outgoing ? 0 : 38)
            }
            HStack(spacing: 24) {
                ReplyButton(reply: onReply, choose: onChooseRecipients)
                RepostButton(destination: .timeline, noteId: id, author: author, preview: target.content)
                ReactionButtons(noteId: id, author: pk)
                if !outgoing && (original?.zappable ?? r.zappable) { ZapButton(pubkey: pk, noteId: id, name: author) }
                ModerationMenu(pubkey: pk, name: author, noteId: id, text: target.content)
            }
            .buttonStyle(.borderless).font(.system(size: 14)).foregroundStyle(.secondary).padding(.leading, outgoing ? 0 : 38)
        }
    }

    /// Repost: a small "🔁 X がリポスト" line, then the original note as a normal post.
    private func repost(_ o: RepostedNote) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: "arrow.2.squarepath").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.ok)
                Text(L("%@ がリポスト", r.author)).font(.system(size: 12, weight: .semibold)).foregroundStyle(.secondary).lineLimit(1)
                Spacer(minLength: 4)
                Text(TimeFormat.string(r.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.tertiary)
            }
            .padding(.leading, 26)
            .contentShape(Rectangle())
            .onTapGesture { openProfile(r.pubkey) }
            repostBody(o)
                .id(o.id)
        }
        .padding(.horizontal, 4)
    }

    private func repostBody(_ o: RepostedNote) -> some View {
        HStack(alignment: .top, spacing: 10) {
            RemoteImage(url: o.picture, size: 40) {
                Theme.color(for: o.pubkey).overlay(Text(String(o.author.prefix(1))).font(.system(size: 16, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            .contentShape(Circle())
            .onTapGesture { openProfile(o.pubkey) }
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(o.author).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                        .songAction(o.pubkey, event: r.statusSong, line: r.status)
                    // the line above opens the profile of who reposted
                    if let s = r.status { StatusLine(text: s, segments: r.statusSegments, song: r.statusSong, pubkey: o.pubkey, nameSize: settings.bodySize - 1, above: 3) }
                    Spacer(minLength: 4)
                    ProtectedMark(shown: o.protected)
                    Text(TimeFormat.string(o.createdAt, settings: settings)).font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                }
                if settings.showVia, let c = o.client {
                    Text("via \(c)").font(.system(size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                }
                if let t = o.replyToContent, !t.isEmpty {
                    Text(t).font(.system(size: settings.bodySize - 2)).foregroundStyle(.secondary).lineLimit(3)
                        .padding(8).frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 10).fill(Color(.secondarySystemBackground)))
                }
                ContentWarningCover(id: o.id, reason: o.contentWarning) {
                    RichContent(segments: o.segments, fontSize: settings.bodySize, foreground: .primary, linkColor: Theme.accent, foldID: o.id)
                }
                if settings.feedReactions { ReactionRow(reactions: r.reactions, noteId: o.id, author: o.pubkey) }
                HStack(spacing: 28) {
                    ReplyButton(reply: onReply, choose: onChooseRecipients)
                    RepostButton(destination: .timeline, noteId: o.id, author: o.author, preview: plain(o.segments))
                    ReactionButtons(noteId: o.id, author: o.pubkey)
                    if o.zappable && o.pubkey != AppModel.shared?.engine.myPubkey() { ZapButton(pubkey: o.pubkey, noteId: o.id, name: o.author) }
                    ModerationMenu(pubkey: o.pubkey, name: o.author, noteId: o.id, text: plain(o.segments))
                }
                .buttonStyle(.borderless).font(.system(size: 14)).foregroundStyle(.secondary).padding(.top, 2)
            }
        }
    }

    private var single: some View {
        HStack(alignment: .top, spacing: 10) {
            RemoteImage(url: r.picture, size: 40) {
                Theme.color(for: r.pubkey).overlay(Text(String(r.author.prefix(1))).font(.system(size: 16, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            .contentShape(Circle())
            .onTapGesture { openProfile(r.pubkey) }
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    if r.kind == 7, let u = r.emojiUrl {
                        RemoteImage(url: u, size: 18) { Text(r.content).font(.caption2) }
                    } else if r.kind == 7, !(r.content == "+" || r.content.isEmpty) {
                        // a reaction's own emoji is content, not an icon
                        Text(String(r.content.prefix(2))).font(.system(size: 13))
                    } else if let sym = badgeSymbol {
                        Image(systemName: sym.0).font(.system(size: 12, weight: .semibold)).foregroundStyle(sym.1)
                    }
                    Text(r.author).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                        .songAction(r.pubkey, event: r.statusSong, line: r.status)
                    if let s = r.status { StatusLine(text: s, segments: r.statusSegments, song: r.statusSong, pubkey: r.pubkey, nameSize: settings.bodySize - 1) }
                    Spacer(minLength: 4)
                    ProtectedMark(shown: r.protected)
                    Text(TimeFormat.string(r.createdAt, settings: settings)).font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                }
                if settings.showVia, let c = r.client {
                    Text("via \(c)").font(.system(size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                }
                if let action { Text(action).font(.system(size: settings.bodySize - 2)).foregroundStyle(.secondary) }
                if !r.segments.isEmpty {
                    ContentWarningCover(id: r.id, reason: r.kind == 1 || r.kind == 42 ? r.contentWarning : nil) {
                        RichContent(segments: r.segments, fontSize: settings.bodySize, foreground: .primary, linkColor: Theme.accent, foldID: r.id)
                    }
                }
                if r.kind == 1068 { PollCard(id: r.id) }
                if let t = r.targetContent, !t.isEmpty {
                    Text(t).font(.system(size: settings.bodySize - 2)).foregroundStyle(.secondary).lineLimit(r.kind == 6 ? 8 : 3)
                        .padding(8).frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 10).fill(Color(.secondarySystemBackground)))
                }
                if r.kind == 1 || r.kind == 1068 {
                    if settings.feedReactions { ReactionRow(reactions: r.reactions, noteId: r.id, author: r.pubkey) }
                    HStack(spacing: 28) {
                        ReplyButton(reply: onReply, choose: onChooseRecipients)
                        RepostButton(destination: .timeline, noteId: r.id, author: r.author, preview: r.content)
                        ReactionButtons(noteId: r.id, author: r.pubkey)
                        if !r.mine && r.zappable { ZapButton(pubkey: r.pubkey, noteId: r.id, name: r.author) }
                        ModerationMenu(pubkey: r.pubkey, name: r.author, noteId: r.id, text: r.content)
                    }
                    .buttonStyle(.borderless).font(.system(size: 14)).foregroundStyle(.secondary).padding(.top, 2)
                }
            }
        }
        .padding(.horizontal, 4)
    }

    private func plain(_ segs: [Segment]) -> String {
        segs.map { s -> String in
            switch s {
            case .text(let t): return t
            case .link(let u), .image(let u), .video(let u): return u
            default: return ""
            }
        }.joined()
    }

    /// Line icons in the same style as the reply / like buttons.
    private var badgeSymbol: (String, Color)? {
        if r.watched { return ("bell.fill", Theme.accent) }
        switch r.kind {
        case 6: return ("arrow.2.squarepath", Theme.ok)
        case 7: return ("heart.fill", .pink)
        case 42: return ("bubble.left.fill", Theme.accent)
        default: return nil
        }
    }

    private var action: String? {
        if r.watched { return L("%@さんが投稿しました", r.author) }
        switch r.kind {
        case 6: return L("リポスト")
        case 7: return L("リアクション")
        case 42: return L("チャンネルで")
        default: return r.target != nil ? L("返信") : nil
        }
    }
}

/// Damus-style grouping: consecutive reactions / reposts / zaps on the same
/// note become one row ("A と B があなたの投稿にリアクションしました").
enum NotificationGroup {
    /// group key (first row id) -> rows in the group, newest last
    @MainActor static var members: [String: [FeedRow]] = [:]

    private static func groupable(_ r: FeedRow) -> Bool { [6, 7, 9735].contains(r.kind) && r.target != nil && !r.isYo }

    /// Returns one row per group. Reactions / reposts / zaps to the same note are
    /// merged within a run of such notifications (a reply or mention ends the run),
    /// like Damus. The group row takes the position of its newest event and is
    /// keyed by its first id so the cell stays stable as the group grows.
    @MainActor static func group(_ rows: [FeedRow]) -> [FeedRow] {
        var out: [FeedRow] = []
        var groups: [String: [FeedRow]] = [:]
        var run: [String: [FeedRow]] = [:]      // "kind:target" -> rows in this run
        var order: [String] = []                 // keys in order of their newest row
        func flush() {
            for k in order {
                let g = run[k]!
                var head = g.last!
                head.id = g.first!.id
                // the row must differ whenever any member changes, so the cell is reconfigured
                let sig = g.map { "\($0.author)|\($0.picture ?? "")|\($0.emojiUrl ?? "")" }.joined().hashValue
                head.content = "\(head.content)\u{1F}\(g.count)\u{1F}\(sig)"
                groups[head.id] = g
                out.append(head)
            }
            run = [:]
            order = []
        }
        for r in rows {
            if groupable(r) {
                let k = "\(r.kind):\(r.target!)"
                run[k, default: []].append(r)
                order.removeAll { $0 == k }
                order.append(k)
            } else {
                flush()
                out.append(r)
            }
        }
        flush()
        members = groups
        return out
    }
}

struct GroupedNotificationView: View {
    let rows: [FeedRow]
    let settings: Settings
    @Environment(\.openProfile) private var openProfile

    var body: some View {
        let people = uniquePeople
        let last = rows.last!
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: last.kind == 6 ? "arrow.2.squarepath" : (last.kind == 9735 ? "bolt.fill" : "heart.fill"))
                .font(.system(size: 20)).foregroundStyle(last.kind == 9735 ? Theme.zap : (last.kind == 6 ? Theme.ok : Color.pink))
                .frame(width: 40)
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: -6) {
                    ForEach(people.prefix(8), id: \.pubkey) { p in
                        ZapperIcon(pubkey: p.pubkey, name: p.author, picture: p.picture, anonymous: p.zap?.anonymous == true, size: 30)
                        .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 2))
                        .onTapGesture { if p.zap?.anonymous != true { openProfile(p.pubkey) } }
                    }
                    if people.count > 8 {
                        Text("+\(people.count - 8)").font(.caption2.bold()).padding(.leading, 10).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(TimeFormat.string(last.createdAt, settings: settings)).font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                }
                Text(sentence(people, last)).font(.system(size: settings.bodySize - 1))
                if let total = ZapText.total(rows.compactMap(\.zap)) {
                    Text(L("合計 %@", total)).font(.system(size: settings.bodySize - 1, weight: .semibold).monospacedDigit()).foregroundStyle(Theme.zap)
                }
                if !reactionCounts.isEmpty {
                    HStack(spacing: 8) {
                        ForEach(reactionCounts, id: \.0) { c in
                            HStack(spacing: 2) {
                                if let u = c.1 {
                                    RemoteImage(url: u, size: settings.bodySize + 4) { Text(c.0).font(.caption2) }
                                } else {
                                    Text(c.0).font(.system(size: settings.bodySize))
                                }
                                if c.2 > 1 { Text("×\(c.2)").font(.system(size: settings.bodySize - 3)).foregroundStyle(.secondary) }
                            }
                        }
                    }
                }
                if let t = rows.compactMap(\.targetContent).last, !t.isEmpty {
                    Text(t).font(.system(size: settings.bodySize - 2)).foregroundStyle(.secondary).lineLimit(3)
                }
            }
        }
        .padding(.horizontal, 4)
    }

    private var uniquePeople: [FeedRow] {
        var seen = Set<String>()
        return rows.reversed().filter { seen.insert($0.pubkey).inserted }
    }

    /// (display text, custom emoji url, count) per distinct reaction
    private var reactionCounts: [(String, String?, Int)] {
        guard rows.last?.kind == 7 else { return [] }
        var counts: [(String, String?, Int)] = []
        for r in rows {
            let e = r.content == "+" || r.content.isEmpty ? "❤️" : r.content
            if let i = counts.firstIndex(where: { $0.0 == e }) { counts[i].2 += 1 } else { counts.append((e, r.emojiUrl, 1)) }
        }
        return counts
    }

    private func sentence(_ people: [FeedRow], _ last: FeedRow) -> String {
        let names = people.map(\.shownAuthor)
        let who: String
        switch names.count {
        case 1: who = names[0]
        case 2: who = L("%@ と %@", names[0], names[1])
        default: who = L("%@、%@ ほか %@ 人", names[0], names[1], names.count - 2)
        }
        switch last.kind {
        case 6: return L("%@があなたの投稿をリポストしました", who)
        case 9735: return L("%@があなたの投稿に Zap しました", who)
        default: return L("%@があなたの投稿にリアクションしました", who)
        }
    }
}

/// The big composer: the "+ button" posting style, and replies whose people are chosen.
struct ComposeSheet: View {
    struct Reply {
        let pubkey: String
        let author: String
        let content: String
    }
    @ObservedObject var tray: AttachmentTray
    @Binding var text: String
    /// the post answered; nil: a new post
    let reply: Reply?
    @ObservedObject var choice: ReplyChoice
    @Binding var protected: Bool
    var error: String?
    /// people to suggest for mentions, after the one answered
    var speakers: [String] = []
    /// nil: this is always a reply
    let onCancelReply: (() -> Void)?
    /// with the NIP-36 reason when sent with a content warning
    let onSend: (String?) -> Void
    @State private var cursor = TextCursor()
    @State private var askingWarning = false
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var focused = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let r = reply {
                HStack {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                    Text("\(r.author): \(r.content)").font(.footnote).foregroundStyle(.secondary).lineLimit(2)
                    Spacer()
                    if let onCancelReply {
                        Button(action: onCancelReply) { Image(systemName: "xmark.circle.fill") }.foregroundStyle(.secondary)
                    }
                }
                .frame(height: 34)
                RecipientPicker(choice: choice, text: text)
            }
            PostTextField(placeholder: reply == nil ? L("いまどうしてる？") : L("返信を書く"), text: $text, focused: $focused, tray: tray, fontSize: settings.bodySize + 1, lines: 5...20, cursor: cursor)
            MentionSuggestions(text: $text, context: (reply.map { [$0.pubkey] } ?? []) + speakers)
            AttachmentStrip(tray: tray)
            if let error { Text(error).font(.caption).foregroundStyle(.red) }
            Spacer(minLength: 0)
            ProtectedChip(isOn: $protected)
            HStack {
                AttachButton(tray: tray)
                EmojiPaletteButton(text: $text)
                NowPlayingButton(cursor: cursor, tray: tray)
                Spacer()
                SigningBanner()
            }
        }
        .padding(16)
        .disabled(tray.sending)
        .interactiveDismissDisabled(tray.sending)
        .navigationTitle(reply == nil ? L("投稿") : L("返信"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("閉じる") { dismiss() }.disabled(tray.sending) }
            ToolbarItem(placement: .confirmationAction) {
                Menu {
                    Button { askingWarning = true } label: { Label("注意書きをつけて送る", systemImage: "exclamationmark.triangle") }
                    ProtectedToggle(isOn: $protected)
                } label: {
                    Text("投稿").bold()
                } primaryAction: {
                    onSend(nil)
                }
                .disabled((text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && tray.items.isEmpty) || tray.uploading || tray.hasFailed || (reply != nil && choice.people == nil))
                .accessibilityHint("長押しで注意書きをつけて送る")
                .accessibilityAction(named: Text("注意書きをつけて送る")) { askingWarning = true }
                .accessibilityAction(named: Text("転載を防ぐ")) { protected.toggle() }
            }
        }
        .sheet(isPresented: $askingWarning) {
            ContentWarningSheet { reason in askingWarning = false; onSend(reason) }
                .presentationDetents([.medium])
        }
        .onAppear { focused = true }
        // the text stays as a draft, the search for a song's links does not
        .onDisappear { tray.forgetLinks() }
    }
}

/// A Yo (nostr-yo) in notifications: the bundled Yo image (the event's URL is
/// never fetched, per the SPEC) and a "Yo back" button to the verified author.
struct YoRowView: View {
    let r: FeedRow
    let settings: Settings
    @Environment(\.openProfile) private var openProfile

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image("yo").resizable().interpolation(.high).frame(width: 40, height: 40)
            RemoteImage(url: r.picture, size: 32) {
                Theme.color(for: r.pubkey).overlay(Text(String(r.author.prefix(1))).font(.system(size: 13, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            .onTapGesture { openProfile(r.pubkey) }
            VStack(alignment: .leading, spacing: 2) {
                Text(L("%@ から Yo!", r.author)).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                Text(TimeFormat.string(r.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            YoButton(pubkey: r.pubkey, label: L("Yo! を返す"))
        }
        .padding(.horizontal, 4)
    }
}

/// Sends a Yo to `pubkey` (only on tap; signed by the user's key or signer app).
struct YoButton: View {
    enum State { case idle, sending, sent, failed(String) }
    let pubkey: String
    var label = "Yo!"
    @EnvironmentObject var model: AppModel
    @SwiftUI.State private var state: State = .idle

    var body: some View {
        button.task {
            // UI test hook: -testYoBack YES taps the first Yo button once
            if UserDefaults.standard.bool(forKey: "testYoBack") {
                UserDefaults.standard.set(false, forKey: "testYoBack")
                try? await Task.sleep(for: .seconds(2))
                send()
            }
        }
    }

    private var button: some View {
        Button(action: send) {
            HStack(spacing: 4) {
                switch state {
                case .sending: ProgressView().controlSize(.mini)
                case .sent: Image(systemName: "checkmark")
                case .failed: Image(systemName: "exclamationmark.triangle")
                case .idle: EmptyView()
                }
                Text(label).font(.footnote.bold())
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .background(Capsule().fill(Theme.accent))
            .foregroundStyle(.white)
        }
        .buttonStyle(.borderless)
        .disabled(model.npub == nil || model.engine.signerKind() == "readonly" || { if case .sending = state { return true }; return false }())
        .help({ if case let .failed(e) = state { return e }; return "" }())
    }

    private func send() {
        state = .sending
        let engine = model.engine
        let pk = pubkey
        Task {
            do {
                _ = try await Task.detached { try engine.sendYo(pubkey: pk) }.value
                state = .sent
            } catch {
                state = .failed(error.message)
            }
        }
    }
}
