import SwiftUI

@main
struct NosraApp: App {
    @StateObject private var model = AppModel()
    @ObservedObject private var settings = Settings.shared

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .environmentObject(settings)
                .tint(Theme.accent)
                .onChange(of: settings.sendVia) { _, on in model.engine.setSendClientTag(on: on) }
                .dynamicTypeSize(settings.followSystemFont ? .large ... .accessibility2 : .large ... .large)
        }
    }
}

struct RootView: View {
    @EnvironmentObject var model: AppModel
    // UI test hook: -startTab N
    @State private var tab = UserDefaults.standard.integer(forKey: "startTab")

    var body: some View {
        TabView(selection: $tab) {
            ChannelListView()
                .tabItem { Label("チャット", systemImage: "bubble.left") }.tag(0)
            TimelineView()
                .tabItem { Label("タイムライン", systemImage: "house") }.tag(1)
            NavigationStack {
                FeedView(feed: "notifications", composer: false)
                    .navigationTitle("通知").navigationBarTitleDisplayMode(.inline)
            }
            .tabItem { Label("通知", systemImage: "bell") }.tag(2)
            MeView()
                .tabItem { Label("自分", systemImage: "person") }.tag(3)
        }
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

struct TimelineView: View {
    @EnvironmentObject var model: AppModel
    @State private var feed = UserDefaults.standard.string(forKey: "startFeed") ?? "home"

    var body: some View {
        NavigationStack {
            FeedView(feed: model.npub == nil ? "global" : feed, composer: true)
                .id(model.npub == nil ? "global" : feed)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .principal) {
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
        }
    }
}
