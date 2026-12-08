import SwiftUI

struct ChannelListView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var channels: [ChannelRow] = []
    @State private var path: [String] = []

    var body: some View {
        NavigationStack(path: $path) {
            List(channels, id: \.id) { ch in
                NavigationLink(value: ch.id) {
                    ChannelRowView(ch: ch)
                }
                .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            .overlay {
                if channels.isEmpty {
                    VStack(spacing: 8) {
                        ProgressView()
                        Text("リレーから読み込み中…").font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            .navigationTitle("チャット")
            .navigationBarTitleDisplayMode(.inline)   // design v0.2: no large titles
            .navigationDestination(for: String.self) { id in
                let ch = channels.first { $0.id == id }
                ChannelView(channelId: id, name: ch?.name ?? "", picture: ch?.picture.isEmpty == false ? ch?.picture : nil)
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink { ClusterView() } label: { Image(systemName: "point.3.connected.trianglepath.dotted") }
                }
            }
        }
        .onAppear(perform: reload)
        .onChange(of: model.tick) { _, _ in reload() }
    }

    private func reload() {
        let next = model.engine.channels(max: 60)
        if next != channels { channels = next }
        // UI test hook: -openFirstChannel YES opens the busiest channel once data arrives
        if path.isEmpty, UserDefaults.standard.bool(forKey: "openFirstChannel"),
           let c = (UserDefaults.standard.string(forKey: "openChannelNamed").flatMap { n in channels.first { $0.name == n } })
                ?? channels.max(by: { $0.recentCount < $1.recentCount }) {
            UserDefaults.standard.set(false, forKey: "openFirstChannel")
            path = [c.id]
        }
    }
}

struct ChannelRowView: View {
    let ch: ChannelRow
    @EnvironmentObject var settings: Settings

    var body: some View {
        HStack(spacing: 12) {
            RemoteImage(url: ch.picture.isEmpty ? nil : ch.picture, size: 48) {
                Theme.color(for: ch.id).opacity(0.22)
                    .overlay(Text(String(ch.name.prefix(1))).font(.system(size: 20, weight: .bold)).foregroundStyle(Theme.color(for: ch.id)))
            }
            .clipShape(RoundedRectangle(cornerRadius: 14))
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(ch.name).font(.system(size: settings.bodySize + 1, weight: .bold)).lineLimit(1)
                    Spacer()
                    Text(TimeFormat.string(ch.lastAt, settings: settings))
                        .font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                }
                HStack(spacing: 5) {
                    if Date().timeIntervalSince1970 - Double(ch.lastAt) < 600 {
                        Circle().fill(Theme.ok).frame(width: 7, height: 7)
                    }
                    Text("\(ch.lastAuthor): \(ch.lastContent)")
                        .font(.system(size: settings.bodySize - 1)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 4)
    }
}
