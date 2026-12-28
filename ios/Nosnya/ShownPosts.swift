import SwiftUI

/// Tells the core which posts are on screen: those looked at lately are kept the
/// longest when the post database gets full. Looks once a second at what is really
/// visible, instead of following each row while scrolling: rows only prepared, or
/// flicked past in between, do not count. Stays on this device.
@MainActor
final class ShownPosts {
    static let shared = ShownPosts()
    /// what stays on screen is reported again after this
    private static let again: TimeInterval = 60

    private let lists = NSHashTable<RowsCollectionView>.weakObjects()
    /// posts of screens that are not such a list
    private var views: [UUID: [String]] = [:]
    /// reported since `since`
    private var reported = Set<String>()
    private var since = Date.distantPast
    private weak var engine: Engine?
    private var timer: Timer?

    func start(_ engine: Engine) {
        self.engine = engine
        guard timer == nil else { return }
        let t = Timer(timeInterval: 1, repeats: true) { _ in MainActor.assumeIsolated { ShownPosts.shared.look() } }
        t.tolerance = 0.3
        // also while a finger scrolls
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    /// The app leaves the screen: have what was shown written down.
    func save() {
        engine?.saveShownPosts()
    }

    func add(_ list: RowsCollectionView) { lists.add(list) }

    fileprivate func set(_ ids: [String]?, by view: UUID) { views[view] = ids }

    private func look() {
        guard let engine, UIApplication.shared.applicationState == .active else { return }
        if abs(since.timeIntervalSinceNow) > Self.again {
            reported = []
            since = Date()
        }
        var new: [String] = []
        for list in lists.allObjects where list.window != nil {
            for ip in list.indexPathsForVisibleItems {
                for id in list.postsOfRow?(ip.item) ?? [] where reported.insert(id).inserted { new.append(id) }
            }
        }
        for id in views.values.joined() where reported.insert(id).inserted { new.append(id) }
        if !new.isEmpty { engine.postsShown(ids: new) }
    }
}

private struct ShownPostsModifier: ViewModifier {
    let ids: [String]
    @State private var view = UUID()
    @State private var visible = false

    func body(content: Content) -> some View {
        content
            .onAppear { visible = true; ShownPosts.shared.set(ids, by: view) }
            .onDisappear { visible = false; ShownPosts.shared.set(nil, by: view) }
            .onChange(of: ids) { _, ids in if visible { ShownPosts.shared.set(ids, by: view) } }
    }
}

extension View {
    /// This view shows these events. Not needed in rows of a `RowsCollectionView`,
    /// nor for what a post embeds (quotes, songs): the core finds those itself.
    func showsPosts(_ ids: [String]) -> some View { modifier(ShownPostsModifier(ids: ids)) }
}
