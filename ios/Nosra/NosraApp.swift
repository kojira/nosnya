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
                .dynamicTypeSize(settings.followSystemFont ? .large ... .accessibility2 : .large ... .large)
        }
    }
}

struct RootView: View {
    @EnvironmentObject var model: AppModel

    var body: some View {
        TabView {
            ChannelListView()
                .tabItem { Label("チャット", systemImage: "bubble.left") }
            PlaceholderView(title: "タイムライン", text: "次の段階で作ります")
                .tabItem { Label("タイムライン", systemImage: "house") }
            PlaceholderView(title: "通知", text: "次の段階で作ります")
                .tabItem { Label("通知", systemImage: "bell") }
            MeView()
                .tabItem { Label("自分", systemImage: "person") }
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
