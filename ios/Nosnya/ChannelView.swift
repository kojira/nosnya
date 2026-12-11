import SwiftUI
import UIKit

struct ChannelView: View {
    let channelId: String
    let name: String
    var picture: String? = nil
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var messages: [Message42] = []
    @State private var text = ""
    @State private var sentTo: [String] = []
    @State private var error: String?
    @State private var replyTo: Message42?
    @StateObject private var tray = AttachmentTray()
    @State private var joined = false
    @State private var myCategory: String?
    @State private var categoryShown: String?
    @State private var nsfw = false
    @State private var scrollToken = 0
    /// after posting: scroll to our message when it shows up
    @State private var awaitingMine = false
    /// true while the window ends at the newest message (new messages are appended)
    @State private var atLatest = true
    @State private var olderState: OlderState = .idle
    @State private var version = ""

    enum OlderState { case idle, fetching, none }

    /// Messages kept on screen at most; older/newer pages are dropped from the other end.
    static let window = 600
    static let pageSize: UInt32 = 100

    var body: some View {
        VStack(spacing: 0) {
            MessageList(
                messages: messages, settings: settings, olderState: olderState, followsLatest: atLatest,
                onReply: { replyTo = $0 },
                onReact: { m in
                    let c = settings.defaultReaction
                    _ = try? model.engine.reactWith(noteId: m.id, author: m.pubkey, content: c.content, emojiUrl: c.url)
                },
                onPickReaction: { m in model.reactionTarget = ReactionTarget(noteId: m.id, author: m.pubkey) },
                scrollToken: scrollToken,
                onTop: loadOlder,
                onBottom: loadNewer,
                onJumpLatest: jumpToLatest
            )
            // adult channels: images stay blurred until tapped
            .environment(\.blurImages, nsfw)
            composer
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 8) {
                    RemoteImage(url: picture, size: 28) {
                        Theme.color(for: channelId).opacity(0.22)
                            .overlay(Text(String(name.prefix(1))).font(.system(size: 13, weight: .bold)).foregroundStyle(Theme.color(for: channelId)))
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    Text(name).font(.headline).lineLimit(1)
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if model.npub != nil && model.engine.signerKind() != "readonly" {
                        Button { toggleJoin() } label: {
                            Label(joined ? "チャンネルから抜ける" : "このチャンネルに参加する", systemImage: joined ? "minus.circle" : "plus.circle")
                        }
                        Menu {
                            ForEach(model.engine.categoriesList(), id: \.self) { c in
                                Button { setCategory(c) } label: {
                                    if myCategory == c { Label(c, systemImage: "checkmark") } else { Text(c) }
                                }
                            }
                            if myCategory != nil {
                                Divider()
                                Button("自分のカテゴリを外す", role: .destructive) { setCategory(nil) }
                            }
                        } label: { Label("カテゴリを付ける" + (myCategory.map { "（\($0)）" } ?? ""), systemImage: "tag") }
                        Button(role: .destructive) { reportAdult() } label: { Label("成人向けとして報告", systemImage: "exclamationmark.triangle") }
                        Button(role: .destructive) { reportIllegal() } label: { Label("違法なものとして通報", systemImage: "flag") }
                    }
                    if let c = categoryShown { Text("カテゴリ：\(c)") }
                } label: {
                    Image(systemName: joined ? "checkmark.circle.fill" : "ellipsis.circle")
                }
            }
            ToolbarItem(placement: .topBarTrailing) { SignalButton() }
        }
        .toolbar(.hidden, for: .tabBar)
        .onAppear {
            MemLog.shared.mark("channel:\(name)")
            refreshMeta()
            model.engine.openChannel(channelId: channelId)
            reload()
        }
        .onDisappear { model.engine.closeChannel(channelId: channelId) }

        .onChange(of: model.tick) { _, _ in reload() }
    }

    private var composer: some View {
        VStack(spacing: 6) {
            SigningBanner()
            AttachmentStrip(tray: tray)
            if let r = replyTo {
                HStack {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                    Text("\(r.author): \(r.content)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    Spacer()
                    Button { replyTo = nil } label: { Image(systemName: "xmark.circle.fill") }.foregroundStyle(.secondary)
                }
                .frame(height: 22).padding(.horizontal, 14)
            }
            // people who spoke here recently come first
            MentionSuggestions(text: $text, context: (replyTo.map { [$0.pubkey] } ?? []) + messages.suffix(80).reversed().map(\.pubkey))
            HStack(alignment: .bottom, spacing: 8) {
                AttachButton(tray: tray)
                EmojiPaletteButton(text: $text)
                TextField(model.npub == nil ? "投稿するには「自分」で鍵を設定" : "\(name) へメッセージ", text: $text, axis: .vertical)
                    .lineLimit(1...5)
                    .font(.system(size: settings.bodySize))
                    .padding(.horizontal, 14).padding(.vertical, 9)
                    .background(Capsule().fill(Color(.tertiarySystemFill)))
                    .disabled(model.npub == nil)
                Button(action: send) {
                    Image(systemName: "arrow.up").font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 38, height: 38).background(Circle().fill(Theme.accent))
                }
                .disabled((text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && tray.urls.isEmpty) || tray.uploading || model.npub == nil)
            }
            .padding(.horizontal, 10)
            if let e = error { Text(e).font(.caption).foregroundStyle(.red) }
        }
        .padding(.top, 6).padding(.bottom, 8)
        .background(.bar)
    }

    private func refreshMeta() {
        let row = model.engine.searchChannels(query: name, limit: 50).first { $0.id == channelId }
        joined = model.engine.joinedChannels().contains { $0.id == channelId }
        myCategory = model.engine.myChannelCategory(channelId: channelId)
        categoryShown = row?.category
        nsfw = row?.nsfw ?? false
    }

    private func toggleJoin() {
        do { _ = try model.engine.setJoined(channelId: channelId, join: !joined); joined.toggle() } catch { self.error = error.message }
    }

    private func setCategory(_ c: String?) {
        do { _ = try model.engine.setChannelCategory(channelId: channelId, category: c); myCategory = c } catch { self.error = error.message }
    }

    private func reportAdult() {
        do { _ = try model.engine.reportChannelAdult(channelId: channelId); error = "成人向けとして報告しました" } catch { self.error = error.message }
    }

    private func reportIllegal() {
        do { _ = try model.engine.reportChannelIllegal(channelId: channelId); error = "通報しました（NIP-56）。キュレーターが確認します" } catch { self.error = error.message }
    }

    private func send() {
        guard !tray.uploading else { return }
        let body = tray.compose(text)
        guard !body.isEmpty else { return }
        do {
            sentTo = try model.engine.postMessage(channelId: channelId, content: body, replyTo: replyTo?.id)
            text = ""
            tray.clear()
            replyTo = nil
            // like the timeline: back to the latest, then follow our message in
            jumpToLatest()
            awaitingMine = true
            error = (sentTo.isEmpty && model.engine.signerKind() == "local" && model.engine.connectedRelays() == 0) ? "接続中のリレーがありません。つながったら自動で送ります" : nil
        } catch {
            self.error = error.message
        }
    }

    private func reload() {
        // cheap check first; only copy messages across the FFI when something changed
        let v = model.engine.channelVersion(channelId: channelId, limit: Self.pageSize)
        guard v != version else { return }
        version = v
        if messages.isEmpty {
            messages = model.engine.messages(channelId: channelId, limit: Self.pageSize, before: nil)
            return
        }
        if atLatest {
            // append what is new after the last message we show; refresh names/pictures
            let last = messages.last?.createdAt ?? 0
            var seen = Set(messages.map(\.id))
            let add = model.engine.messagesAfter(channelId: channelId, after: last > 0 ? last - 1 : 0, limit: 500)
                .filter { seen.insert($0.id).inserted }
            var next = messages + add
            if next.count > Self.window { next.removeFirst(next.count - Self.window) ; olderState = .idle }
            messages = refreshed(next)
            if awaitingMine, add.contains(where: { $0.mine }) {
                awaitingMine = false
                scrollToken &+= 1
            }
        } else {
            messages = refreshed(messages)
        }
        // messages deleted by their authors (NIP-09) leave the list at once
        let gone = Set(model.engine.deletedAmong(ids: messages.map(\.id)))
        if !gone.isEmpty { messages.removeAll { gone.contains($0.id) } }
        if olderState == .fetching { olderState = .idle; loadOlder() }
    }

    /// Re-read the visible range so names/pictures that arrived later are applied.
    private func refreshed(_ list: [Message42]) -> [Message42] {
        guard let first = list.first else { return list }
        let fresh = model.engine.messagesAfter(channelId: channelId, after: first.createdAt > 0 ? first.createdAt - 1 : 0, limit: UInt32(list.count + 50))
        let byId = Dictionary(fresh.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return list.map { byId[$0.id] ?? $0 }
    }

    /// Prepend an older page from nostrdb; if nostrdb has nothing older, ask relays.
    private func loadOlder() {
        guard olderState != .none, let first = messages.first else { return }
        let older = model.engine.messages(channelId: channelId, limit: Self.pageSize, before: first.createdAt)
        // same-second messages: before is exclusive, so pick up the rest of that second
        let sameSecond = model.engine.messagesAfter(channelId: channelId, after: first.createdAt - 1, limit: 200)
            .filter { $0.createdAt == first.createdAt }
        var seen = Set(messages.map(\.id))
        let add = (older + sameSecond).filter { seen.insert($0.id).inserted }
        if add.isEmpty {
            if olderState == .idle {
                olderState = model.engine.loadOlderMessages(channelId: channelId, before: first.createdAt) ? .fetching : .none
                if olderState == .fetching {
                    // relays answered with nothing new: stop after a timeout
                    DispatchQueue.main.asyncAfter(deadline: .now() + 11) {
                        if olderState == .fetching, model.engine.messages(channelId: channelId, limit: 1, before: messages.first?.createdAt ?? 0).isEmpty {
                            olderState = model.engine.loadOlderMessages(channelId: channelId, before: messages.first?.createdAt ?? 0) ? .idle : .none
                        }
                    }
                }
            }
            return
        }
        var next = add.sorted { $0.createdAt < $1.createdAt } + messages
        if next.count > Self.window {
            next.removeLast(next.count - Self.window)
            atLatest = false
        }
        messages = next
    }

    /// Append a newer page when the window does not reach the latest message.
    private func loadNewer() {
        guard !atLatest, let last = messages.last else { return }
        let newer = model.engine.messagesAfter(channelId: channelId, after: last.createdAt, limit: Self.pageSize)
        let same = model.engine.messagesAfter(channelId: channelId, after: last.createdAt - 1, limit: 200)
            .filter { $0.createdAt == last.createdAt }
        var seen = Set(messages.map(\.id))
        let add = (same + newer).filter { seen.insert($0.id).inserted }
        if add.isEmpty || newer.count < Int(Self.pageSize) { atLatest = true }
        var next = messages + add
        if next.count > Self.window {
            next.removeFirst(next.count - Self.window)
            if olderState == .none { olderState = .idle }
        }
        messages = next
    }

    private func jumpToLatest() {
        atLatest = true
        olderState = .idle
        messages = model.engine.messages(channelId: channelId, limit: Self.pageSize, before: nil)
        scrollToken &+= 1
    }
}

/// "◎ jp-cluster  空いている 3 台に送信（r・x・n）" (design v0.5)
struct ClusterChip: View {
    @EnvironmentObject var model: AppModel
    @State private var info: ClusterInfo?

    var body: some View {
        Group {
            if let info { chip(info) }
        }
        .onAppear { info = model.engine.clusterInfo() }
        .onChange(of: model.tick) { _, _ in
            let n = model.engine.clusterInfo()
            if n != info { info = n }
        }
    }

    @ViewBuilder private func chip(_ info: ClusterInfo) -> some View {
        let active = info.relays.filter { $0.role == "active" || $0.role == "fallback" }
        let hosts = active.map { URL(string: $0.url)?.host?.split(separator: ".").first.map(String.init) ?? $0.url }
        HStack(spacing: 6) {
            Text(info.usingCluster ? "◎ \(info.name)" : "○ 既定のリレー")
                .font(.system(size: 12, weight: .bold))
                .padding(.horizontal, 9).padding(.vertical, 3)
                .background(Capsule().fill(info.usingCluster ? Theme.accentBg : Color(.tertiarySystemFill)))
                .foregroundStyle(info.usingCluster ? Theme.accent : .secondary)
            Text("\(info.usingCluster ? "空いている " : "")\(active.count) 台に送信（\(hosts.joined(separator: "・"))）")
                .font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
            Spacer()
        }
        .padding(.horizontal, 14)
    }
}

/// UICollectionView-backed list: only visible cells exist; diffable updates.
/// Keeps the visible message in place when older messages are prepended.
struct MessageList: UIViewRepresentable {
    @Environment(\.openProfile) private var openProfile
    @Environment(\.blurImages) private var blurImages
    @Environment(\.openNote) private var openNote
    let messages: [Message42]
    let settings: Settings
    let olderState: ChannelView.OlderState
    let followsLatest: Bool
    let onReply: (Message42) -> Void
    let onReact: (Message42) -> Void
    var onPickReaction: (Message42) -> Void = { _ in }
    /// bump to force a scroll to the bottom (after posting / jump to latest)
    var scrollToken = 0
    let onTop: () -> Void
    let onBottom: () -> Void
    let onJumpLatest: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let container = KeepBottomContainer()
        var cfg = UICollectionLayoutListConfiguration(appearance: .plain)
        cfg.showsSeparators = false
        cfg.backgroundColor = .systemBackground
        cfg.headerMode = .supplementary
        let co0 = context.coordinator
        // swipe right: reply, swipe left: pick a reaction (also in the long-press menu)
        cfg.leadingSwipeActionsConfigurationProvider = { [weak co0] ip in
            guard let co0, ip.item < co0.ids.count, let row = co0.rows[co0.ids[ip.item]] else { return nil }
            let a = UIContextualAction(style: .normal, title: "返信") { _, _, done in co0.onReply?(row.message); done(true) }
            a.image = UIImage(systemName: "arrowshape.turn.up.left")
            a.backgroundColor = UIColor(Theme.accent)
            let c = UISwipeActionsConfiguration(actions: [a])
            c.performsFirstActionWithFullSwipe = true
            return c
        }
        cfg.trailingSwipeActionsConfigurationProvider = { [weak co0] ip in
            guard let co0, ip.item < co0.ids.count, let row = co0.rows[co0.ids[ip.item]] else { return nil }
            let pick = UIContextualAction(style: .normal, title: "絵文字") { _, _, done in co0.onPickReaction?(row.message); done(true) }
            pick.image = UIImage(systemName: "face.smiling")
            pick.backgroundColor = .systemOrange
            let fav = UIContextualAction(style: .normal, title: Settings.shared.defaultReaction.label) { _, _, done in co0.onReact?(row.message); done(true) }
            fav.image = UIImage(systemName: "heart")
            fav.backgroundColor = .systemPink
            let c = UISwipeActionsConfiguration(actions: [fav, pick])
            c.performsFirstActionWithFullSwipe = false
            return c
        }
        let layout = UICollectionViewCompositionalLayout.list(using: cfg)
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        // late cards (link preview, quote) resize their row instead of overlapping
        cv.selfSizingInvalidation = .enabledIncludingConstraints
        cv.keyboardDismissMode = .interactive
        container.scrollView = cv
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
        let reg = UICollectionView.CellRegistration<UICollectionViewListCell, String> { [weak co] cell, _, id in
            guard let co, let c = co.rows[id] else { return }
            cell.contentConfiguration = UIHostingConfiguration {
                MessageRow(m: c.message, showHeader: c.showHeader, settings: co.settings ?? Settings.shared, onReply: { [weak co] in co?.onReply?(c.message) })
                    .environment(\.blurImages, co.blurImages)
                    .environment(\.openProfile, co.openProfile)
                    .environment(\.openNote, co.openNote)
                    .environmentObject(AppModel.shared!)
                    .environmentObject(Settings.shared)
            }
            .margins(.vertical, (co.settings?.chatBubbles ?? false) ? (c.showHeader ? 5 : 1) : (c.showHeader ? 8 : 2))
            cell.backgroundConfiguration = .clear()
        }
        let header = UICollectionView.SupplementaryRegistration<UICollectionViewListCell>(elementKind: UICollectionView.elementKindSectionHeader) { [weak co] cell, _, _ in
            let state = co?.olderState ?? .idle
            cell.contentConfiguration = UIHostingConfiguration { HistoryHeader(state: state) }
            cell.backgroundConfiguration = .clear()
        }
        co.dataSource = UICollectionViewDiffableDataSource<Int, String>(collectionView: cv) { cv, ip, id in
            cv.dequeueConfiguredReusableCell(using: reg, for: ip, item: id)
        }
        co.dataSource?.supplementaryViewProvider = { cv, kind, ip in
            cv.dequeueConfiguredReusableSupplementary(using: header, for: ip)
        }
        // "↓ 最新へ" button
        let jump = UIButton(configuration: {
            var c = UIButton.Configuration.filled()
            c.title = "↓ 最新へ"
            c.baseBackgroundColor = .secondarySystemBackground
            c.baseForegroundColor = .label
            c.cornerStyle = .capsule
            return c
        }())
        jump.translatesAutoresizingMaskIntoConstraints = false
        jump.isHidden = true
        jump.addAction(UIAction { [weak co] _ in co?.jumpToLatest() }, for: .touchUpInside)
        container.addSubview(jump)
        NSLayoutConstraint.activate([
            jump.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -14),
            jump.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -12),
        ])
        co.jumpButton = jump
        if UserDefaults.standard.bool(forKey: "autoScrollBench") {
            // measurement hook: scroll to the top repeatedly (pages older history in)
            DispatchQueue.main.asyncAfter(deadline: .now() + 8) {
                var n = 0
                Timer.scheduledTimer(withTimeInterval: 0.3, repeats: true) { t in
                    cv.setContentOffset(CGPoint(x: 0, y: -cv.adjustedContentInset.top), animated: false)
                    co.scrollViewDidScroll(cv)
                    n += 1
                    if n > 200 { t.invalidate() }
                }
            }
        }
        return container
    }

    func updateUIView(_ view: UIView, context: Context) {
        let co = context.coordinator
        guard let cv = co.cv else { return }
        co.settings = settings
        co.onReply = onReply
        co.onReact = onReact
        co.onPickReaction = onPickReaction
        co.onTop = onTop
        co.onBottom = onBottom
        co.onJumpLatest = onJumpLatest
        co.openProfile = openProfile
        co.openNote = openNote
        co.blurImages = blurImages
        co.followsLatest = followsLatest
        if co.olderState != olderState {
            co.olderState = olderState
            if let ds = co.dataSource, !co.ids.isEmpty {
                var snap = ds.snapshot()
                snap.reloadSections([0])
                ds.apply(snap, animatingDifferences: false)
            }
        }
        var rows: [String: Coordinator.Row] = [:]
        var prev: Message42?
        for m in messages {
            let grouped = prev.map { $0.pubkey == m.pubkey && m.createdAt >= $0.createdAt && m.createdAt - $0.createdAt < 300 && m.replyTo == nil } ?? false
            rows[m.id] = .init(message: m, showHeader: !grouped)
            prev = m
        }
        let ids = messages.map(\.id)
        let changedRows = ids.filter { id in co.rows[id].map { $0.message != rows[id]!.message || $0.showHeader != rows[id]!.showHeader } ?? false }
        let forceBottom = co.scrollToken != scrollToken
        co.scrollToken = scrollToken
        if forceBottom && ids == co.ids && co.fontStep == settings.fontStep * 2 + (settings.chatBubbles ? 1 : 0) && changedRows.isEmpty {
            if !ids.isEmpty { cv.scrollToLastItem(animated: true) }
            co.updateJump()
            return
        }
        let style = settings.fontStep * 2 + (settings.chatBubbles ? 1 : 0)
        guard ids != co.ids || co.fontStep != style || !changedRows.isEmpty else { return }
        let atBottom = cv.contentOffset.y + cv.bounds.height >= cv.contentSize.height - 80
        let first = co.ids.isEmpty || forceBottom
        let changedLayout = co.fontStep != style
        // anchor: keep the first visible message at the same screen position
        let anchor: (id: String, offset: CGFloat)? = {
            guard !first, let ip = cv.indexPathsForVisibleItems.min(), ip.item < co.ids.count,
                  let attr = cv.layoutAttributesForItem(at: ip) else { return nil }
            return (co.ids[ip.item], attr.frame.minY - cv.contentOffset.y)
        }()
        let prepended = !first && co.ids.first != ids.first && ids.contains(co.ids.first ?? "")
        co.rows = rows
        co.ids = ids
        co.fontStep = style
        var snap = NSDiffableDataSourceSnapshot<Int, String>()
        snap.appendSections([0])
        snap.appendItems(ids)
        if changedLayout { snap.reconfigureItems(ids) } else if !changedRows.isEmpty { snap.reconfigureItems(changedRows) }
        co.applying = true
        co.dataSource?.apply(snap, animatingDifferences: false) {
            defer { co.applying = false }
            if !ids.isEmpty, first || (atBottom && followsLatest && !prepended) {
                let last = IndexPath(item: ids.count - 1, section: 0)
                cv.layoutIfNeeded()
                cv.safeScrollToItem(at: last, at: .bottom, animated: false)
                DispatchQueue.main.async {
                    cv.layoutIfNeeded()
                    cv.safeScrollToItem(at: last, at: .bottom, animated: false)
                }
            } else if let a = anchor, let i = ids.firstIndex(of: a.id) {
                cv.layoutIfNeeded()
                if let attr = cv.layoutAttributesForItem(at: IndexPath(item: i, section: 0)) {
                    cv.contentOffset.y = attr.frame.minY - a.offset
                }
            }
            co.updateJump()
        }
    }

    final class Coordinator: NSObject, UICollectionViewDelegate {
        struct Row { let message: Message42; let showHeader: Bool }
        weak var cv: UICollectionView?
        weak var jumpButton: UIButton?
        var dataSource: UICollectionViewDiffableDataSource<Int, String>?
        var rows: [String: Row] = [:]
        var ids: [String] = []
        var fontStep = -1
        var scrollToken = 0
        var settings: Settings?
        var olderState: ChannelView.OlderState = .idle
        var followsLatest = true
        var applying = false
        var onReply: ((Message42) -> Void)?
        var onReact: ((Message42) -> Void)?
        var onPickReaction: ((Message42) -> Void)?
        var onTop: (() -> Void)?
        var onBottom: (() -> Void)?
        var onJumpLatest: (() -> Void)?
        var openProfile = OpenProfileAction { _ in }
        var openNote = OpenNoteAction { _ in }
        var blurImages = false

        func scrollViewDidScroll(_ sv: UIScrollView) {
            (sv.superview as? KeepBottomContainer)?.scrolled()
            guard !applying, !ids.isEmpty else { return }
            let y = sv.contentOffset.y + sv.adjustedContentInset.top
            if y < sv.bounds.height * 1.5 { DispatchQueue.main.async { self.onTop?() } }
            if sv.contentOffset.y + sv.bounds.height > sv.contentSize.height - sv.bounds.height * 1.5, !followsLatest {
                DispatchQueue.main.async { self.onBottom?() }
            }
            updateJump()
        }

        func updateJump() {
            guard let cv else { return }
            let far = cv.contentOffset.y + cv.bounds.height < cv.contentSize.height - cv.bounds.height * 2
            jumpButton?.isHidden = !(far || !followsLatest)
        }

        func jumpToLatest() {
            if followsLatest, let cv, !ids.isEmpty {
                cv.scrollToLastItem(animated: true)
            } else {
                ids = []          // treat the next update as a fresh load (scrolls to bottom)
                onJumpLatest?()
            }
        }

        func collectionView(_ cv: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
            guard let ip = indexPaths.first, ip.item < ids.count, let row = rows[ids[ip.item]] else { return nil }
            return UIContextMenuConfiguration(actionProvider: { _ in
                UIMenu(children: [
                    UIAction(title: "返信", image: UIImage(systemName: "arrowshape.turn.up.left")) { [weak self] _ in self?.onReply?(row.message) },
                    UIAction(title: "\(Settings.shared.defaultReaction.label) でリアクション", image: UIImage(systemName: "heart")) { [weak self] _ in self?.onReact?(row.message) },
                    UIAction(title: "絵文字を選んでリアクション", image: UIImage(systemName: "face.smiling")) { [weak self] _ in self?.onPickReaction?(row.message) },
                    UIAction(title: "コピー", image: UIImage(systemName: "doc.on.doc")) { _ in UIPasteboard.general.string = row.message.content },
                ] + (row.message.mine ? [
                    UIAction(title: "このメッセージを消す", image: UIImage(systemName: "trash"), attributes: .destructive) { _ in DeletePost.confirm(row.message.id) },
                ] : [
                    UIAction(title: "\(row.message.author) さんをこの端末でミュート", image: UIImage(systemName: "speaker.slash")) { _ in _ = try? AppModel.shared?.engine.setMutedLocal(pubkey: row.message.pubkey, mute: true) },
                    UIAction(title: "通報", image: UIImage(systemName: "exclamationmark.bubble"), attributes: .destructive) { _ in AppModel.shared?.reportTarget = ReportTarget(pubkey: row.message.pubkey, name: row.message.author, noteId: row.message.id) },
                ]))
            })
        }
    }
}

struct HistoryHeader: View {
    let state: ChannelView.OlderState
    var body: some View {
        HStack {
            Spacer()
            switch state {
            case .none: Text("ここがチャンネルの始まりです").font(.footnote).foregroundStyle(.secondary)
            case .fetching: HStack(spacing: 6) { ProgressView(); Text("リレーから過去の発言を取得中").font(.footnote).foregroundStyle(.secondary) }
            case .idle: Color.clear.frame(height: 20)
            }
            Spacer()
        }
        .padding(.vertical, 10)
    }
}

struct MessageRow: View {
    let m: Message42
    let showHeader: Bool
    let settings: Settings
    var onReply: () -> Void = {}
    @Environment(\.openProfile) private var openProfile

    var body: some View {
        if settings.chatBubbles {
            VStack(alignment: m.mine ? .trailing : .leading, spacing: 3) { bubble }
        } else {
            post
        }
    }

    /// Same look as a timeline post: icon, name, time, text, reactions, actions.
    @ViewBuilder private var post: some View {
        HStack(alignment: .top, spacing: 10) {
            if showHeader {
                RemoteImage(url: m.picture, size: 40) {
                    Theme.color(for: m.pubkey).overlay(Text(String(m.author.prefix(1))).font(.system(size: 16, weight: .bold)).foregroundStyle(.white))
                }
                .clipShape(Circle())
                .contentShape(Circle())
                .onTapGesture { openProfile(m.pubkey) }
            } else {
                Color.clear.frame(width: 40, height: 1)
            }
            VStack(alignment: .leading, spacing: 4) {
                if showHeader {
                    HStack(spacing: 6) {
                        Text(m.author).font(.system(size: settings.bodySize - 1, weight: .bold)).foregroundStyle(Theme.color(for: m.pubkey)).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(TimeFormat.string(m.createdAt, settings: settings)).font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                    }
                    if settings.showVia, let c = m.client {
                        Text("via \(c)").font(.system(size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                    }
                }
                if let r = m.replyPreview {
                    HStack(spacing: 6) {
                        Rectangle().fill(Theme.accent).frame(width: 3)
                        Text(r).font(.system(size: settings.bodySize - 3)).lineLimit(2).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 2)
                }
                RichContent(segments: m.segments, fontSize: settings.bodySize, foreground: .primary, linkColor: Theme.accent)
                if !m.reactions.isEmpty {
                    ReactionBar(reactions: m.reactions, alignTrailing: false, noteId: m.id, author: m.pubkey)
                }
                HStack(spacing: 28) {
                    Button(action: onReply) { Image(systemName: "arrowshape.turn.up.left") }
                    RepostButton(noteId: m.id, author: m.author, preview: m.content)
                    ReactionButtons(noteId: m.id, author: m.pubkey, reacted: m.reactions.contains { $0.mine })
                    if !m.mine && m.zappable { ZapButton(pubkey: m.pubkey, noteId: m.id, name: m.author) }
                    ModerationMenu(pubkey: m.pubkey, name: m.author, noteId: m.id, text: m.content)
                    if !showHeader {
                        Spacer()
                        Text(TimeFormat.string(m.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.tertiary)
                    }
                }
                .buttonStyle(.borderless).font(.system(size: 14)).foregroundStyle(.secondary).padding(.top, 1)
            }
        }
        .padding(.horizontal, 4)
    }

    @ViewBuilder private var bubble: some View {
        HStack(alignment: .bottom, spacing: 8) {
            if m.mine { Spacer(minLength: 50) }
            if !m.mine {
                if showHeader {
                    RemoteImage(url: m.picture, size: 30) {
                        Theme.color(for: m.pubkey)
                            .overlay(Text(String(m.author.prefix(1))).font(.system(size: 13, weight: .bold)).foregroundStyle(.white))
                    }
                    .clipShape(Circle())
                    .contentShape(Circle())
                    .onTapGesture { openProfile(m.pubkey) }
                } else {
                    Color.clear.frame(width: 30, height: 1)
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                if showHeader && !m.mine {
                    HStack(spacing: 6) {
                        Text(m.author).font(.system(size: 12, weight: .bold)).foregroundStyle(Theme.color(for: m.pubkey)).lineLimit(1)
                        Text(TimeFormat.string(m.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
                        if settings.showVia, let c = m.client {
                            Text("via \(c)").font(.system(size: 10)).foregroundStyle(.tertiary).lineLimit(1)
                        }
                    }
                }
                if let r = m.replyPreview {
                    HStack(spacing: 6) {
                        Rectangle().fill(m.mine ? Color.white.opacity(0.7) : Theme.accent).frame(width: 3)
                        Text(r).font(.system(size: settings.bodySize - 3)).lineLimit(2)
                            .foregroundStyle(m.mine ? Color.white.opacity(0.8) : .secondary)
                    }
                    .padding(.vertical, 2)
                }
                RichContent(segments: m.segments, fontSize: settings.bodySize,
                            foreground: m.mine ? .white : .primary,
                            linkColor: m.mine ? .white : Theme.accent)
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 18).fill(m.mine ? Theme.mine : Theme.bubble))
            if !m.mine { Spacer(minLength: 40) }
        }
        if m.mine && showHeader {
            HStack(spacing: 4) {
                Text(TimeFormat.string(m.createdAt, settings: settings)).monospacedDigit()
                if settings.showVia, let c = m.client { Text("via \(c)") }
            }
            .font(.system(size: 10)).foregroundStyle(.tertiary)
        }
        if !m.reactions.isEmpty {
            ReactionBar(reactions: m.reactions, alignTrailing: m.mine, noteId: m.id, author: m.pubkey)
                .padding(.leading, m.mine ? 0 : 38)
        }
    }
}

struct ReactionBar: View {
    let reactions: [ReactionCount]
    let alignTrailing: Bool
    var noteId: String? = nil
    var author: String? = nil
    @EnvironmentObject private var model: AppModel

    var body: some View {
        HStack(spacing: 4) {
            if alignTrailing { Spacer() }
            ForEach(reactions.prefix(8), id: \.content) { r in
                HStack(spacing: 3) {
                    if let url = r.url {
                        RemoteImage(url: url, size: 16) { Text(r.content).font(.system(size: 11)) }
                    } else {
                        Text(r.content == "+" ? "❤️" : (r.content == "-" ? "👎" : r.content)).font(.system(size: 12)).lineLimit(1)
                    }
                    Text("\(r.count)").font(.system(size: 11).monospacedDigit()).foregroundStyle(r.mine ? Theme.accent : .secondary)
                }
                .padding(.horizontal, 7).padding(.vertical, 2)
                .background(Capsule().fill(r.mine ? Theme.accentBg : Color(.secondarySystemBackground)))
                .overlay(Capsule().stroke(r.mine ? Theme.accent : Color(.separator), lineWidth: 0.5))
                .contentShape(Capsule())
                // tap a chip to add the same reaction
                .onTapGesture {
                    guard let noteId, let author, !r.mine else { return }
                    _ = try? model.engine.reactWith(noteId: noteId, author: author, content: r.content, emojiUrl: r.url)
                }
            }
            if let noteId, let author {
                Button { model.reactionTarget = ReactionTarget(noteId: noteId, author: author) } label: {
                    Image(systemName: "face.smiling").font(.system(size: 12)).foregroundStyle(.secondary)
                        .padding(.horizontal, 7).padding(.vertical, 3)
                        .background(Capsule().fill(Color(.secondarySystemBackground)))
                }
                .buttonStyle(.plain)
            }
            if !alignTrailing { Spacer() }
        }
    }
}

