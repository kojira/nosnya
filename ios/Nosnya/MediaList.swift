import SwiftUI

/// The pictures and videos of a feed, kept while the app runs: coming back shows
/// them at once, where they were left. Paging and order are the core's (`MediaFeed`).
@MainActor
final class MediaListModel: ObservableObject {
    enum Status: Equatable {
        case idle, loading
        /// looked far enough for one time
        case paused
        case end, noAnswer, offline
    }

    /// a page: a few screens of squares
    private static let page: UInt32 = 30

    let feed: MediaFeed
    @Published private(set) var posts: [MediaPost] = []
    @Published private(set) var newer: UInt32 = 0
    @Published private(set) var status = Status.idle
    /// bumped to scroll to the top
    @Published private(set) var toTop = 0
    /// the first post on screen and how far it was below the top, when the list was left
    var place: (id: String, y: CGFloat)?
    private var shown: UInt64?
    private var refreshing = false
    private var refreshAgain = false
    private var visible = false
    private var engine: Engine

    init(engine: Engine, name: String) {
        self.engine = engine
        feed = engine.mediaFeed(name: name)
    }

    func appear() {
        visible = true
        feed.reopen()
        let feed = feed, first = posts.isEmpty
        Task {
            // what the device has first, then the relays
            if first { await History.away { feed.stored(want: Self.page * 2) } }
            await publish()
            await catchUp()
            if first || status == .idle { loadMore() }
        }
    }

    func disappear() {
        visible = false
        feed.leave()
    }

    /// The app was away, or other relays are in use.
    func catchUp() async {
        let feed = feed
        _ = await History.away { feed.catchUp() }
        await publish()
        // not the end any more: other relays, or answers that no longer count
        if status == .end, await !History.away({ feed.ended() }) { status = .idle; loadMore() }
    }

    func coreChanged() {
        guard visible else { return }
        guard !refreshing else { refreshAgain = true; return }
        refreshing = true
        let feed = feed
        Task {
            repeat {
                refreshAgain = false
                _ = await History.away { feed.refresh() }
                await publish()
            } while refreshAgain
            refreshing = false
            // connected again
            if status == .offline, engine.connectedRelays() > 0 { loadMore() }
        }
    }

    func loadMore() {
        guard visible, status != .loading, status != .end else { return }
        status = .loading
        let feed = feed
        Task {
            let result = await History.away { feed.load(want: Self.page) }
            await publish()
            switch result {
            case .more: status = .idle
            case .paused: status = visible ? .paused : .idle
            case .end: status = .end
            case .noAnswer: status = .noAnswer
            case .offline: status = .offline
            }
        }
    }

    func showNewer() {
        let feed = feed
        Task {
            let kept = await History.away { feed.showNewer() }
            if !kept { await History.away { feed.stored(want: Self.page * 2) } }
            await publish()
            toTop += 1
            if !kept { if status != .loading { status = .idle }; loadMore() }
        }
    }

    func goToTop() {
        if newer > 0 { showNewer() } else { toTop += 1 }
    }

    /// The last post on screen (nil: the screen is not full).
    func looking(at last: String?) {
        let feed = feed
        Task { if await History.away({ feed.lookingAt(last: last) }) { await publish() } }
    }

    private func publish() async {
        let feed = feed
        let changes = feed.changes()
        guard changes != shown else { return }
        let (posts, newer) = await History.away { (feed.posts(), feed.newer()) }
        // a later one was faster
        if let shown, shown > changes { return }
        shown = changes
        if posts != self.posts { self.posts = posts }
        if newer != self.newer { self.newer = newer }
    }
}

/// The lists opened last.
@MainActor
enum MediaLists {
    private static let most = 4
    private static var account: String?
    private static var open: [(name: String, list: MediaListModel)] = []

    static func list(_ name: String, _ model: AppModel) -> MediaListModel {
        if account != model.npub { account = model.npub; open = [] }
        let i = open.firstIndex { $0.name == name }
        let entry = i.map { open.remove(at: $0) } ?? (name: name, list: MediaListModel(engine: model.engine, name: name))
        open.append(entry)
        if open.count > most { open.removeFirst() }
        return entry.list
    }
}

/// Only the pictures and videos of a feed, in squares. Tap opens them full screen.
struct MediaListView: View {
    let feed: String
    /// the tab this is the root of (see `FeedView`)
    var tabTag = -1
    /// shown above, scrolling with the squares (profile)
    var header: AnyView?
    /// where the lower edge of the header was on the screen, to start there
    var headerEdge: CGFloat?
    @ObservedObject var list: MediaListModel
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var settings: Settings
    @ObservedObject private var revealed = RevealedWarnings.shared
    @Environment(\.openNote) private var openNote
    @State private var subscriber = UUID()
    @State private var opened: MediaPost?
    /// opened once the full screen is gone
    @State private var wanted: String?

    var body: some View {
        MediaSquares(list: list, posts: list.posts, status: list.status, toTop: list.toTop, header: header, headerEdge: headerEdge,
                     covered: settings.showContentWarnings ? nil : revealed.ids, locale: settings.language.locale,
                     onOpen: { post in
                         if post.contentWarning != nil, !settings.showContentWarnings, !revealed.ids.contains(post.id) { revealed.reveal(post.id); return }
                         // room for the large picture: squares off screen come back from disk
                         Task { await ImageLoader.shared.purge() }
                         opened = post
                     },
                     onPost: { openNote($0.id) })
            .overlay(alignment: .top) {
                if list.newer > 0 {
                    Button { list.showNewer() } label: {
                        Label("新しいメディア", systemImage: "arrow.up").font(.footnote.bold())
                            .padding(.horizontal, 14).padding(.vertical, 9)
                            .background(Capsule().fill(Theme.accent)).foregroundStyle(.white)
                    }
                    .padding(.top, 10)
                }
            }
            .fullScreenCover(item: $opened, onDismiss: { if let id = wanted { wanted = nil; openNote(id) } }) { post in
                ImageGallery(media: post.files.map { MediaItem(url: $0.url, video: $0.video) }, start: 0) { wanted = post.id }
            }
            .onAppear {
                MemLog.shared.mark("media:\(feed.hasPrefix("user:") ? "profile" : feed)")
                FeedSubscriptions.open(feed, by: subscriber, model.engine)
                list.appear()
            }
            .onDisappear {
                list.disappear()
                FeedSubscriptions.close(feed, by: subscriber, model.engine)
            }
            .onCoreChange { list.coreChanged() }
            .onReceive(model.relaysReplaced) { _ in Task { await list.catchUp() } }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in Task { await list.catchUp() } }
            .onReceive(model.tabReselected) { if $0 == tabTag { list.goToTop() } }
    }
}

extension MediaPost: Identifiable {}

private struct BehindMediaKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    /// these posts are kept where they are while the media is shown instead
    var behindMedia: Bool {
        get { self[BehindMediaKey.self] }
        set { self[BehindMediaKey.self] = newValue }
    }
}

extension View {
    func behindMedia(_ behind: Bool) -> some View {
        opacity(behind ? 0 : 1).allowsHitTesting(!behind).accessibilityHidden(behind).environment(\.behindMedia, behind)
    }
}

/// A timeline as posts or as media only, each feed as it was left.
struct TimelineFeed: View {
    let feed: String
    let media: Bool
    @EnvironmentObject private var model: AppModel
    /// the posts stay where they are behind the media once they were shown
    @State private var postsShown = false

    var body: some View {
        ZStack {
            if postsShown || !media {
                FeedView(feed: feed, composer: true, tabTag: media ? -1 : 1)
                    .behindMedia(media)
                    .onAppear { postsShown = true }
            }
            if media {
                let list = MediaLists.list(feed, model)
                MediaListView(feed: feed, tabTag: 1, list: list).id(ObjectIdentifier(list))
            }
        }
    }
}

/// Switches a timeline between its posts and its media.
struct MediaOnlyButton: View {
    @Binding var on: Bool
    var body: some View {
        Button { on.toggle() } label: {
            Image(systemName: on ? "photo.fill.on.rectangle.fill" : "photo.on.rectangle")
                .foregroundStyle(on ? Color.white : Theme.accent)
                .font(.system(size: 15)).frame(width: 34, height: 30)
                .background(RoundedRectangle(cornerRadius: 8).fill(on ? Theme.accent : .clear))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("写真と動画だけ")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// Posts or media of a profile. Reports where it is on the screen when switched.
struct ProfileMediaPicker: View {
    @Binding var media: Bool
    let onSwitch: (CGFloat) -> Void
    @State private var edge: CGFloat = 0
    var body: some View {
        Picker("", selection: Binding(get: { media }, set: { onSwitch(edge); media = $0 })) {
            Image(systemName: "list.bullet").accessibilityLabel("投稿の一覧").tag(false)
            Image(systemName: "photo.on.rectangle").accessibilityLabel("メディア").tag(true)
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, 16).padding(.vertical, 8)
        .background(GeometryReader { g in
            Color.clear
                .onAppear { edge = g.frame(in: .global).maxY }
                .onChange(of: g.frame(in: .global).maxY) { _, y in edge = y }
        })
    }
}
