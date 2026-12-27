import SwiftUI

/// The timeline around a post, opened from the post's own screen.
struct MomentRoute: Hashable {
    let id: String
    let pubkey: String
    let createdAt: UInt64
}

/// What was posted before and after a post. The conversation around it is often
/// not in its thread (posts that answer each other without saying so).
struct MomentView: View {
    let moment: MomentRoute
    @EnvironmentObject var model: AppModel
    /// chosen here only: the timeline tab keeps its own choice
    @State private var feed: String?

    var body: some View {
        Group {
            if let feed {
                let shown = model.npub == nil ? "global" : feed
                FeedView(feed: shown, composer: false, moment: moment).id(shown)
            } else {
                Color(.systemBackground)
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                FeedPicker(feed: Binding(get: { feed ?? "global" }, set: { feed = $0 }))
            }
        }
        .onAppear {
            guard feed == nil else { return }
            let mine = model.engine.myPubkey() == moment.pubkey
            feed = model.npub != nil && (mine || model.engine.profile(pubkey: moment.pubkey).followedByMe) ? "home" : "global"
        }
    }
}

/// Follows / global, in the title's place. Without an account there is only global.
struct FeedPicker: View {
    @Binding var feed: String
    @EnvironmentObject var model: AppModel

    var body: some View {
        if model.npub == nil {
            Text("グローバル").font(.headline)
        } else {
            Picker("", selection: $feed) {
                Text("フォロー").tag("home")
                Text("グローバル").tag("global")
            }
            .pickerStyle(.segmented).frame(width: 220)
        }
    }
}

/// Screens showing the same feed share one subscription: closing one of them (which
/// can come after the one below has appeared again) must not stop it for the others.
@MainActor
enum FeedSubscriptions {
    private static var open: [String: Set<UUID>] = [:]

    static func open(_ feed: String, by view: UUID, _ engine: Engine) {
        open[feed, default: []].insert(view)
        engine.openFeed(name: feed)
    }

    static func close(_ feed: String, by view: UUID, _ engine: Engine) {
        guard open[feed]?.remove(view) != nil, open[feed]?.isEmpty == true else { return }
        open[feed] = nil
        engine.closeFeed(name: feed)
    }
}
