import SwiftUI

@main
struct NosnyaApp: App {
    @UIApplicationDelegateAdaptor(PushAppDelegate.self) private var pushDelegate
    @StateObject private var model = AppModel()
    @ObservedObject private var settings = Settings.shared
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .environmentObject(settings)
                .preferredColorScheme(settings.appearance.scheme)
                .tint(Theme.accent)
                .modifier(ReactionPickerHost(model: model, settings: settings))
                .modifier(OnboardingGate(model: model))
                // back in the foreground: retry relays that gave up while we were away
                .onChange(of: phase) { _, p in
                    if p == .active { model.engine.retryRelays(); model.music.appeared() }
                    if p == .background { ShownPosts.shared.save(); model.music.left() }
                }
                .sheet(isPresented: $model.showRelaySheet) { NavigationStack { RelayStatusSheet() }.environmentObject(model).environmentObject(settings) }
                .onChange(of: settings.sendVia) { _, on in model.engine.setSendClientTag(on: on) }
                .onChange(of: settings.linkPreviews) { _, on in model.engine.setLinkPreviews(on: on) }
                .onChange(of: settings.feedReactions) { _, on in model.engine.setFeedReactions(on: on) }
                .onChange(of: settings.feedStatuses) { _, on in model.engine.setFeedStatuses(on: on) }
                .environment(\.locale, settings.language.locale)
                .dynamicTypeSize(settings.followSystemFont ? .large ... .accessibility2 : .large ... .large)
        }
    }
}

struct RootView: View {
    @EnvironmentObject var settings: Settings
    @ObservedObject private var push = PushNotifications.shared
    @Environment(\.scenePhase) private var phase
    @AppStorage("termsAccepted") private var termsAccepted = 0
    @State private var holdingTimeline = false
    @State private var notificationPath = NavigationPath()
    /// a score that was open in the studio when the system ended the app
    @State private var reopenedScore: StudioDraft?

    private var notificationListVisible: Bool {
        phase == .active && tab == 2 && notificationPath.isEmpty && push.pending == nil && termsAccepted >= Terms.version
    }
    private var traveling: Bool { settings.tabReselect == 1 }
    private var timelineLabel: String { traveling ? L("タイムライン（過去に遡る）") : L("タイムライン") }

    private func toggleTravel() {
        settings.tabReselect = traveling ? 0 : 1
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        UIAccessibility.post(notification: .announcement, argument: timelineLabel)
    }

    @EnvironmentObject var model: AppModel
    // UI test hook: -startTab N
    @State private var tab = UserDefaults.standard.integer(forKey: "startTab")
    // UI test hook: -testReselect N re-taps the current tab N times, 4 s apart
    @State private var reselectsLeft = UserDefaults.standard.integer(forKey: "testReselect")

    var body: some View {
        tabs.task {
            while reselectsLeft > 0 {
                try? await Task.sleep(for: .seconds(4))
                reselectsLeft -= 1
                model.tabReselected.send(tab)
            }
        }
    }

    private var tabs: some View {
        tabsInner.task {
            // UI test hook: -testRowPicker YES opens the root picker as a timeline row would
            if UserDefaults.standard.bool(forKey: "testRowPicker") {
                try? await Task.sleep(for: .seconds(6))
                model.reactionTarget = ReactionTarget(noteId: String(repeating: "a", count: 64), author: String(repeating: "b", count: 64))
            }
        }
        .onCoreChange { refreshUnread(); push.mutesMaybeChanged() }
        .onChange(of: model.npub, initial: true) { _, _ in
            refreshUnread(); refreshPush()
            if reopenedScore == nil { reopenedScore = StudioDraft.reopened(model.engine.myPubkey() ?? "") }
        }
        .fullScreenCover(item: $reopenedScore) { draft in
            NavigationStack { StudioEditor(owner: model.engine.myPubkey() ?? "", draft: draft) }
        }
        // A read-only account can gain a signer without its public key changing.
        .onChange(of: PushNotifications.service == nil ? nil : model.engine.signerKind()) { _, _ in refreshPush() }
        .onChange(of: settings.language) { _, _ in refreshPush() }
        .onChange(of: phase) { _, _ in refreshPush() }
        .onChange(of: termsAccepted) { _, _ in refreshPush() }
        .onChange(of: push.pending, initial: true) { _, route in
            guard let route else { return }
            notificationPath = NavigationPath([route])
            tab = 2
            push.pending = nil
        }
        .onChange(of: notificationListVisible, initial: true) { _, visible in
            push.notificationsVisible(visible)
            if visible { markNotificationsSeen() }
        }
    }

    private func refreshPush() {
        guard phase == .active, termsAccepted >= Terms.version else { return }
        push.refresh()
    }

    /// notifications since the notification tab was last opened (red badge)
    @State private var unread: UInt32 = 0

    private func markNotificationsSeen() {
        UserDefaults.standard.set(Int(Date().timeIntervalSince1970), forKey: seenKey)
        unread = 0
    }

    private var seenKey: String { "notifSeenAt:" + (model.npub ?? "") }

    private func refreshUnread() {
        guard model.npub != nil else { unread = 0; return }
        if notificationListVisible { markNotificationsSeen(); return }
        var seen = UserDefaults.standard.integer(forKey: seenKey)
        if seen == 0 {
            // first run for this account: start counting from now
            seen = Int(Date().timeIntervalSince1970)
            UserDefaults.standard.set(seen, forKey: seenKey)
        }
        let n = model.engine.unreadNotifications(since: UInt64(seen))
        if n != unread { unread = n }
    }

    private var tabsInner: some View {
        TabView(selection: Binding(get: { tab }, set: { new in
            if new == 1 && holdingTimeline { return }
            if new == tab { model.tabReselected.send(new) }
            tab = new
        })) {
            ChannelListView()
                .tabItem { Image(systemName: "bubble.left.and.bubble.right").accessibilityLabel("チャット") }.tag(0)
            TimelineView()
                .tabItem {
                    Image(systemName: traveling ? "clock" : "house").accessibilityLabel(Text(timelineLabel))
                }.tag(1)
            NotificationsTab(path: $notificationPath)
            .tabItem { Image(systemName: "bell").accessibilityLabel("通知") }.tag(2)
            .badge(unread == 0 ? nil : (unread >= 100 ? "99+" : "\(unread)"))
            if UserDefaults.standard.bool(forKey: "galleryTest") {
                ImageGallery(urls: ["https://share.yabu.me/b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f/cb162e140a6c35e14eb9e5bbbef1fd88bf73be2c3ccf79b4e9247002ade4de90.webp", "https://nostter.app/logo.png", "https://opengraph.githubassets.com/1/kojira/nosnya"], start: UserDefaults.standard.integer(forKey: "galleryStart"))
                    .tabItem { Label("g", systemImage: "photo") }.tag(7)
            }
            if UserDefaults.standard.bool(forKey: "pickerTest") {

                NavigationStack { EmojiPicker { _ in } }.tabItem { Label("e", systemImage: "face.smiling") }.tag(8)
            }
            if UserDefaults.standard.string(forKey: "quoteTest") != nil {
                QuoteTestTab().tabItem { Label("t", systemImage: "hammer") }.tag(9)
            }
            CreativeTab()
                .tabItem { Image(systemName: "paintbrush.pointed").accessibilityLabel("創作") }.tag(4)
            MyProfileTab()
                .tabItem { Image(systemName: "person.crop.circle").accessibilityLabel("自分") }.tag(3)
        }
        .background(TimelineTabPress(holding: $holdingTimeline, toggle: toggleTravel))
    }
}

struct PlaceholderView: View {
    let title: String
    let text: String
    var body: some View {
        NavigationStack {
            Text(text).foregroundStyle(.secondary)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
        }
    }
}

/// "自分" tab: our own profile (with the edit button). Not logged in: points to settings.
/// "自分" tab: our own profile; settings (⚙️) open from its top-left.
struct MyProfileTab: View {
    @EnvironmentObject var model: AppModel
    @State private var path = NavigationPath()

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if let npub = model.npub {
                    ProfileView(pubkey: model.engine.myPubkey() ?? npub, hidesTabBar: false).id(npub)
                } else {
                    // not logged in: the settings screen is where keys are set up
                    MeView(embedded: true)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if model.npub != nil {
                        NavigationLink(value: SettingsRoute()) { Image(systemName: "gearshape") }
                            .accessibilityLabel("設定")
                    }
                }
                ToolbarItem(placement: .topBarLeading) {
                    if model.npub != nil {
                        NavigationLink(value: BookmarksRoute()) { Image(systemName: "bookmark") }
                            .accessibilityLabel("ブックマーク一覧")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) { SignalButton() }
            }
            .navigationDestination(for: SettingsRoute.self) { _ in MeView(embedded: true) }
            .profileNavigation(path: $path)
        }
    }
}

struct SettingsRoute: Hashable {}

struct NotificationsTab: View {
    @Binding var path: NavigationPath
    var body: some View {
        NavigationStack(path: $path) {
            FeedView(feed: "notifications", composer: false, tabTag: 2)
                .navigationTitle("通知").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .topBarTrailing) { SignalButton() } }
                .profileNavigation(path: $path)
        }
    }
}

struct TimelineView: View {
    @EnvironmentObject var model: AppModel
    @State private var feed = UserDefaults.standard.string(forKey: "startFeed") ?? "home"
    @State private var path = NavigationPath()
    @AppStorage("mediaOnlyHome") private var homeMedia = false
    @AppStorage("mediaOnlyGlobal") private var globalMedia = false
    private var shown: String { model.npub == nil ? "global" : feed }
    private var media: Binding<Bool> { shown == "home" ? $homeMedia : $globalMedia }

    var body: some View {
        NavigationStack(path: $path) {
            TimelineFeed(feed: shown, media: media.wrappedValue)
                .id(shown)
                .profileNavigation(path: $path)
                .onAppear {
                    // UI test hooks: -openProfile <pubkey> / -openNote <id>
                    if path.isEmpty, let pk = UserDefaults.standard.string(forKey: "openProfile") {
                        UserDefaults.standard.removeObject(forKey: "openProfile")
                        path.append(ProfileRoute(pubkey: pk))
                    }
                    if path.isEmpty, UserDefaults.standard.string(forKey: "testSearch") != nil {
                        let a = UserDefaults.standard.string(forKey: "testSearchAuthor")
                        path.append(SearchRoute(author: a, authorName: a == nil ? nil : "kojira"))
                    }
                    if path.isEmpty, let id = UserDefaults.standard.string(forKey: "openNote") {
                        UserDefaults.standard.removeObject(forKey: "openNote")
                        path.append(NoteRoute(id: id))
                    }
                }
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        NavigationLink(value: SearchRoute()) { Image(systemName: "magnifyingglass") }
                    }
                    ToolbarItem(placement: .topBarTrailing) { MediaOnlyButton(on: media) }
                    ToolbarItem(placement: .topBarTrailing) { SignalButton() }
                    ToolbarItem(placement: .principal) {
                        FeedPicker(feed: $feed)
                    }
                }
        }
    }
}

/// UI test only (shown when -quoteTest <nevent/note id hex> is given): renders a quote card.
struct QuoteTestTab: View {
    var body: some View {
        if let id = UserDefaults.standard.string(forKey: "quoteTest") {
            ScrollView {
                RichContent(segments: [.text(text: L("許された！\n")), .quote(id: id, relays: [])], fontSize: 16, foreground: .primary, linkColor: Theme.accent)
                    .padding()
            }
        }
    }
}
