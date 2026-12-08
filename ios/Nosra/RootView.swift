import SwiftUI

/// Tab shell matching design v0.5: チャット / タイムライン / 通知 / 自分.
struct RootView: View {
    var body: some View {
        TabView {
            Placeholder(title: "チャット").tabItem { Label("チャット", systemImage: "bubble.left") }
            Placeholder(title: "タイムライン").tabItem { Label("タイムライン", systemImage: "house") }
            Placeholder(title: "通知").tabItem { Label("通知", systemImage: "bell") }
            Placeholder(title: "自分").tabItem { Label("自分", systemImage: "person") }
        }
        .tint(Color(red: 0x8B / 255, green: 0x7C / 255, blue: 1))
    }
}

private struct Placeholder: View {
    let title: String
    var body: some View {
        NavigationStack {
            Text("nosra core \(coreVersion())")
                .foregroundStyle(.secondary)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
        }
    }
}
