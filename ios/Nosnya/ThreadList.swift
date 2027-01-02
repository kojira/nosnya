import SwiftUI
import UIKit

/// The conversation around an opened post: the posts above it, the post itself
/// (`main`), a heading and the replies. The opened post is at the top when the
/// screen opens, and what is on screen stays put when posts arrive above it.
struct ThreadList<Main: View, Key: Equatable>: UIViewRepresentable {
    let above: [ConversationPost]
    let replies: [ConversationPost]
    /// there are more posts above / replies than are shown
    let moreAbove: Bool
    let moreReplies: Bool
    /// id of the opened post
    let mainId: String
    /// `main` is drawn again when this changes
    let mainKey: Key
    let main: Main
    let fontStep: Int
    let locale: Locale
    let onChooseRecipients: (FeedRow) -> Void
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openSearch) private var openSearch
    @Environment(\.openNote) private var openNote
    @Environment(\.openSong) private var openSong

    func makeCoordinator() -> ThreadListCoordinator { ThreadListCoordinator() }

    func makeUIView(context: Context) -> ThreadCollectionView {
        var cfg = UICollectionLayoutListConfiguration(appearance: .plain)
        cfg.showsSeparators = false
        cfg.backgroundColor = .systemBackground
        let cv = ThreadCollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: cfg))
        cv.selfSizingInvalidation = .enabledIncludingConstraints
        cv.keyboardDismissMode = .interactive
        cv.allowsSelection = false
        KeyboardTapDismiss.install(on: cv)
        cv.delegate = context.coordinator
        context.coordinator.attach(cv)
        return cv
    }

    func updateUIView(_ cv: ThreadCollectionView, context: Context) {
        let co = context.coordinator
        let main = main, locale = locale, openProfile = openProfile, openSearch = openSearch, openNote = openNote, openSong = openSong
        co.wrap = { view in
            AnyView(view
                .environment(\.openProfile, openProfile)
                .environment(\.openSearch, openSearch)
                .environment(\.openNote, openNote)
                .environment(\.openSong, openSong)
                .environment(\.locale, locale)
                .environmentObject(AppModel.shared!)
                .environmentObject(Settings.shared))
        }
        co.main = AnyView(main)
        co.mainPost = mainId
        co.onChooseRecipients = onChooseRecipients
        let style = "\(fontStep) \(locale.identifier)"
        let mainChanged = (co.mainKey as? Key) != mainKey
        co.mainKey = mainKey
        co.show(above: above, replies: replies, moreAbove: moreAbove, moreReplies: moreReplies, mainChanged: mainChanged, style: style)
    }
}

final class ThreadCollectionView: RowsCollectionView {
    var laidOut: (() -> Void)?
    /// the offset is being changed by layout, not by a person
    private(set) var layingOut = false

    override func layoutSubviews() {
        let outer = layingOut
        layingOut = true
        super.layoutSubviews()
        if !outer { laidOut?() }
        layingOut = outer
    }
}

final class ThreadListCoordinator: NSObject, UICollectionViewDelegate {
    private static let mainId = "__main"
    private static let headingId = "__replies"
    private static let moreAboveId = "__moreAbove"
    private static let moreRepliesId = "__moreReplies"
    /// how much of the post above shows over the opened one
    private static let peek: CGFloat = 44

    var wrap: (AnyView) -> AnyView = { $0 }
    var main = AnyView(EmptyView())
    var mainKey: Any?
    var mainPost = ""
    var onChooseRecipients: ((FeedRow) -> Void)?
    private weak var cv: ThreadCollectionView?
    private var dataSource: UICollectionViewDiffableDataSource<Int, String>?
    private var ids: [String] = []
    private var rows: [String: ThreadRow] = [:]
    private var replyCount = 0
    private var style = ""
    /// the opened post is held at the top until the list is scrolled
    private var holding = true
    private var applying = false

    func attach(_ cv: ThreadCollectionView) {
        self.cv = cv
        cv.postsOfRow = { [weak self] i in
            guard let self, i < ids.count else { return [] }
            return ids[i] == Self.mainId ? [mainPost] : rows[ids[i]] == nil ? [] : [ids[i]]
        }
        let reg = UICollectionView.CellRegistration<RowCell, String> { [weak self] cell, _, id in
            guard let self else { return }
            let view: AnyView
            if id == Self.mainId {
                view = main
            } else if id == Self.headingId {
                view = AnyView(ThreadHeading(count: replyCount))
            } else if id == Self.moreAboveId || id == Self.moreRepliesId {
                view = AnyView(ThreadCut())
            } else if let row = rows[id] {
                view = AnyView(row)
            } else {
                return
            }
            let wrapped = wrap(view)
            cell.contentConfiguration = UIHostingConfiguration { wrapped }.margins(.all, 0).minSize(width: 0, height: 0)
            cell.backgroundConfiguration = .clear()
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: cv) { cv, ip, id in
            cv.dequeueConfiguredReusableCell(using: reg, for: ip, item: id)
        }
        cv.laidOut = { [weak self] in self?.laidOut() }
    }

    func show(above: [ConversationPost], replies: [ConversationPost], moreAbove: Bool, moreReplies: Bool, mainChanged: Bool, style: String) {
        guard let cv, let dataSource else { return }
        var next: [String: ThreadRow] = [:]
        let choose: (FeedRow) -> Void = { [weak self] in self?.onChooseRecipients?($0) }
        for (i, p) in above.enumerated() { next[p.id] = ThreadRow(post: p, place: .above(first: i == 0), onChooseRecipients: choose) }
        for p in replies { next[p.id] = ThreadRow(post: p, place: .reply, onChooseRecipients: choose) }
        let nextIds = (moreAbove ? [Self.moreAboveId] : []) + above.map(\.id) + [Self.mainId]
            + (replies.isEmpty ? [] : [Self.headingId] + replies.map(\.id)) + (moreReplies ? [Self.moreRepliesId] : [])
        let restyled = style != self.style
        let changed = nextIds.filter { id in
            guard ids.contains(id) else { return false }
            if restyled { return true }
            switch id {
            case Self.mainId: return mainChanged
            case Self.headingId: return replyCount != replies.count
            case Self.moreAboveId, Self.moreRepliesId: return false
            default: return rows[id] != next[id]
            }
        }
        guard nextIds != ids || !changed.isEmpty else { return }
        let anchor = holding ? nil : cv.rowToHold(of: ids, kept: Set(nextIds))
        ids = nextIds
        rows = next
        replyCount = replies.count
        self.style = style
        var snap = NSDiffableDataSourceSnapshot<Int, String>()
        snap.appendSections([0])
        snap.appendItems(nextIds)
        snap.reconfigureItems(changed)
        applying = true
        dataSource.apply(snap, animatingDifferences: false)
        if let anchor, let i = ids.firstIndex(of: anchor.id) { cv.holdRow(i, at: anchor.y) } else { cv.layoutIfNeeded() }
        applying = false
        if !changed.isEmpty { cv.layoutVisibleCellsAgain() }
    }

    private func laidOut() {
        guard let cv, cv.bounds.height > 0, let i = ids.firstIndex(of: Self.mainId), i < cv.numberOfItems(inSection: 0),
              let a = cv.layoutAttributesForItem(at: IndexPath(item: i, section: 0)) else { return }
        // room below a short conversation, so the opened post can be at the top
        let top = i > 0 ? Self.peek : 0
        let safe = cv.adjustedContentInset.bottom - cv.contentInset.bottom
        let visible = cv.bounds.height - cv.adjustedContentInset.top - safe
        let room = max(0, visible - top - (cv.contentSize.height - a.frame.minY))
        if abs(cv.contentInset.bottom - room) > 0.5 {
            cv.contentInset.bottom = room
            cv.verticalScrollIndicatorInsets.bottom = 0
        }
        guard holding else { return }
        let y = a.frame.minY - top - cv.adjustedContentInset.top
        if abs(cv.contentOffset.y - y) > 0.5 { cv.contentOffset.y = y }
    }

    func scrollViewDidScroll(_ sv: UIScrollView) {
        // by a finger, the status bar or VoiceOver
        guard holding, !applying, let cv, !cv.layingOut else { return }
        if sv.userScrolling || UIAccessibility.isVoiceOverRunning { holding = false }
    }

    func collectionView(_ cv: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
        guard let i = indexPaths.first?.item, i < ids.count, let r = rows[ids[i]]?.post.row else { return nil }
        return UIContextMenuConfiguration(actionProvider: { _ in
            UIMenu(children: [
                UIAction(title: L("宛先を選んで返信"), image: UIImage(systemName: "person.2")) { [weak self] _ in self?.onChooseRecipients?(r) },
            ])
        })
    }

    func scrollViewShouldScrollToTop(_ sv: UIScrollView) -> Bool {
        holding = false
        return true
    }
}

private struct ThreadHeading: View {
    let count: Int
    var body: some View {
        Text(L("返信 %@", count)).font(.footnote.bold()).foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16).padding(.top, 10)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Where a conversation longer than the limits is cut off.
private struct ThreadCut: View {
    var body: some View {
        Text("これより先は省略しています").font(.footnote).foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 16).padding(.vertical, 12)
    }
}

/// A post above the opened one, or a reply below it.
struct ThreadRow: View, Equatable {
    enum Place: Equatable { case above(first: Bool), reply }
    let post: ConversationPost
    let place: Place
    let onChooseRecipients: (FeedRow) -> Void
    @EnvironmentObject private var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote

    static func == (a: Self, b: Self) -> Bool { a.post == b.post && a.place == b.place }

    /// replies are set in up to this many levels
    private static let levels = 3
    private static let step: CGFloat = 14
    private var level: Int { min(max(Int(post.depth), 1), Self.levels) - 1 }
    private var isReply: Bool { place == .reply }

    var body: some View {
        if isReply {
            VStack(spacing: 0) {
                content
                Divider().padding(.leading, 60)
            }
            .padding(.leading, CGFloat(level) * Self.step)
            .overlay(alignment: .leading) {
                if level > 0 {
                    Rectangle().fill(Color(.separator)).frame(width: 2).padding(.leading, CGFloat(level) * Self.step + 6)
                        .accessibilityHidden(true)
                }
            }
        } else {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                // joins the pictures, down to the opened post
                .background(alignment: .topLeading) {
                    Rectangle().fill(Color(.separator)).frame(width: 2).frame(maxHeight: .infinity)
                        .padding(.leading, 33).padding(.top, place == .above(first: true) ? 28 : 0)
                        .accessibilityHidden(true)
                }
        }
    }

    @ViewBuilder private var content: some View {
        if let r = post.row {
            Button { openNote(r.id) } label: { compact(r) }.buttonStyle(.plain)
                .songAction(r.pubkey, event: r.statusSong, line: r.status)
                .accessibilityAction(named: Text("宛先を選んで返信")) { onChooseRecipients(r) }
        } else if post.state == .muted {
            // between posts that are shown: says that one is missing, not whose or what
            Label("ミュートしています", systemImage: "eye.slash")
                .font(.footnote).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                .padding(.leading, isReply ? 16 : 62).padding(.trailing, 16)
        } else {
            HStack(spacing: 8) {
                if post.state == .loading {
                    ProgressView().controlSize(.small).accessibilityLabel(Text("読み込み中"))
                } else {
                    Text("投稿が見つかりません").font(.footnote).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.leading, 62).padding(.trailing, 16)
        }
    }

    private func compact(_ r: FeedRow) -> some View {
        HStack(alignment: .top, spacing: 10) {
            RemoteImage(url: r.picture, size: 36) {
                Theme.color(for: r.pubkey).overlay(Text(String(r.author.prefix(1))).font(.system(size: 14, weight: .bold)).foregroundStyle(.white))
            }
            .background(Color(.systemBackground))
            .clipShape(Circle())
            .onTapGesture { openProfile(r.pubkey) }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(r.author).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                    if let s = r.status { StatusLine(text: s, segments: r.statusSegments, song: r.statusSong, pubkey: r.pubkey, nameSize: settings.bodySize - 1, below: 1, spoken: false) }
                    Spacer()
                    ProtectedMark(shown: r.protected)
                    Text(TimeFormat.string(r.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        .lineLimit(1).fixedSize()
                }
                if isReply, post.depth > Self.levels, let to = post.parentAuthor {
                    Text(verbatim: "@" + to).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        .accessibilityLabel(Text(L("%@さんに返信", to)))
                }
                ContentWarningCover(id: r.id, reason: r.contentWarning) {
                    RichContent(segments: r.segments, fontSize: settings.bodySize - 1, foreground: .primary, linkColor: Theme.accent, depth: 1, foldID: r.id)
                }
                ReactionRow(reactions: r.reactions, noteId: r.id, author: r.pubkey)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .contentShape(Rectangle())
    }
}
