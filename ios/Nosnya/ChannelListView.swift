import SwiftUI

/// All known public channels, newest activity first. Rows are paged in from the
/// Rust index; when the end is reached, older channels are requested from relays.
struct ChannelListView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var channels: [ChannelRow] = []
    @State private var shown = 60
    @State private var version: UInt64 = .max
    @State private var exhausted = false
    @State private var loadingOlder = false
    @State private var path = NavigationPath()
    /// chat tab search: filters channels by title (and about)
    @State private var query = ""
    @State private var found: [ChannelRow] = []
    @State private var searchedAt: UInt64 = 0

    private let page = 60
    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    private var rows: [ChannelRow] { searching ? found : channels }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                ForEach(rows, id: \.id) { ch in
                    NavigationLink(value: ch.id) { ChannelRowView(ch: ch) }
                        .listRowBackground(Color.clear)
                        .onAppear { if !searching, ch.id == channels.last?.id { more() } }
                }
                if searching {
                    Text(found.isEmpty ? "「\(query)」のチャンネルを探しています…" : "\(found.count) 件")
                        .font(.footnote).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity)
                        .listRowBackground(Color.clear).listRowSeparator(.hidden)
                } else if !channels.isEmpty {
                    HStack {
                        Spacer()
                        if exhausted {
                            Text("これより古いチャンネルはありません").font(.footnote).foregroundStyle(.secondary)
                        } else {
                            ProgressView()
                        }
                        Spacer()
                    }
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    .onAppear(perform: more)
                }
            }
            .listStyle(.plain)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "チャンネル名で絞り込む")
            .onChange(of: query) { _, _ in runSearch() }
            .overlay {
                if channels.isEmpty && !searching {
                    VStack(spacing: 8) {
                        ProgressView()
                        Text("リレーから読み込み中…").font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            .navigationTitle("チャット")
            .navigationBarTitleDisplayMode(.inline)
            .profileNavigation(path: $path)
            .navigationDestination(for: String.self) { id in
                let ch = channels.first { $0.id == id } ?? found.first { $0.id == id }
                ChannelView(channelId: id, name: ch?.name ?? "", picture: ch?.picture.isEmpty == false ? ch?.picture : nil)
                    .navActions(NavActions(path: $path))
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    NavigationLink(value: SearchRoute()) { Image(systemName: "magnifyingglass") }
                }
                ToolbarItem(placement: .topBarTrailing) { SignalButton() }
            }
        }
        .onAppear {
            reload(force: true)
            // measurement hook: keep paging the list to its end
            if UserDefaults.standard.bool(forKey: "autoScrollList") {
                Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { t in
                    Task { @MainActor in
                        more()
                        if exhausted { t.invalidate(); print("list exhausted at \(channels.count)") }
                    }
                }
            }
        }
        .onChange(of: model.tick) { _, _ in
            reload(force: false)
            // only re-run when channels or their names changed
            if searching, model.engine.channelsVersion() != searchedAt {
                searchedAt = model.engine.channelsVersion()
                let n = model.engine.searchChannels(query: query, limit: 200)
                if n != found { found = n }
            }
        }
    }

    private func runSearch() {
        searchedAt = model.engine.channelsVersion()
        found = searching ? model.engine.searchChannels(query: query, limit: 200) : []
    }

    /// Show the next page from the index; ask relays for older channels when the index runs out.
    private func more() {
        let total = Int(model.engine.channelCount())
        if shown < total {
            shown = min(shown + page, total)
            reload(force: true)
        } else if !exhausted, !loadingOlder {
            loadingOlder = true
            exhausted = !model.engine.loadOlderChannels()
            let before = total
            // results arrive asynchronously through the index; give up the spinner after a while
            DispatchQueue.main.asyncAfter(deadline: .now() + 11) {
                loadingOlder = false
                if Int(model.engine.channelCount()) == before { exhausted = true }
            }
        }
    }

    private func reload(force: Bool) {
        let v = model.engine.channelsVersion()
        guard force || v != version else { return }
        version = v
        let next = model.engine.channels(offset: 0, limit: UInt32(shown))
        if next != channels { channels = next }
        if exhausted, Int(model.engine.channelCount()) > channels.count { exhausted = false }
        // UI test hook: -openFirstChannel YES [-openChannelNamed name]
        if path.isEmpty, UserDefaults.standard.bool(forKey: "openFirstChannel"), !channels.isEmpty {
            let name = UserDefaults.standard.string(forKey: "openChannelNamed")
            if let c = name.flatMap({ n in channels.first { $0.name == n } }) ?? (name == nil ? channels.first : nil) {
                UserDefaults.standard.set(false, forKey: "openFirstChannel")
                path.append(c.id)
            }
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
                    Text(ch.lastAuthor.isEmpty ? (ch.about.isEmpty ? "まだ発言がありません" : ch.about) : "\(ch.lastAuthor): \(ch.lastContent)")
                        .font(.system(size: settings.bodySize - 1)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 4)
    }
}
