import SwiftUI

/// Chat tab: the channels you joined (NIP-51 kind 10005). New users, and
/// "見つける", get categories (NIP-32 labels by curators and users).
/// Adult channels are hidden unless turned on in settings; a built-in
/// blocklist is never shown.
struct ChannelListView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var joined: [ChannelRow] = []
    @State private var categories: [CategoryCount] = []
    @State private var path = NavigationPath()
    @State private var query = ""
    @State private var found: [ChannelRow] = []
    @State private var newOnes: [ChannelRow] = []
    @State private var version: UInt64 = .max
    @State private var searchedAt: UInt64 = 0
    @State private var mode = 0       // 0 参加中, 2 新着, 1 見つける
    @State private var creating = false
    /// the channel just created: opened once its sheet has gone
    @State private var created: String?

    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                if !searching {
                    Picker("", selection: $mode) {
                        Text("参加中").tag(0)
                        Text("新着").tag(2)
                        Text("見つける").tag(1)
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear).listRowSeparator(.hidden)
                }
                if searching {
                    ForEach(found.filter(visible), id: \.id) { ch in row(ch) }
                    Text(found.isEmpty ? L("「%@」のチャンネルを探しています…", query) : L("%@ 件", found.filter(visible).count))
                        .font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                        .listRowBackground(Color.clear).listRowSeparator(.hidden)
                } else if mode == 0 {
                    if joined.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("まだ参加しているチャンネルはありません").font(.subheadline.bold())
                            Text("「見つける」からカテゴリを選んで、気になるチャンネルに参加してみましょう。").font(.footnote).foregroundStyle(.secondary)
                        }
                        .listRowSeparator(.hidden)
                        categoryRows
                    } else {
                        ForEach(joined.filter(visible), id: \.id) { ch in row(ch) }
                    }
                } else if mode == 2 {
                    ForEach(newOnes, id: \.id) { ch in row(ch) }
                    Text(newOnes.isEmpty ? L("新しいチャンネルを探しています…") : L("最近 30 日に作られたチャンネル %@ 件", newOnes.count))
                        .font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                        .listRowBackground(Color.clear).listRowSeparator(.hidden)
                } else {
                    categoryRows
                }
            }
            .listStyle(.plain)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: L("チャンネル名で探す"))
            .onChange(of: query) { _, _ in runSearch() }
            .navigationTitle("チャット")
            .navigationBarTitleDisplayMode(.inline)
            .profileNavigation(path: $path)
            .navigationDestination(for: String.self) { id in
                let ch = (joined + found + newOnes).first { $0.id == id }
                ChannelView(channelId: id, name: ch?.name ?? "", picture: ch?.picture.isEmpty == false ? ch?.picture : nil)
                    .navActions(NavActions(path: $path))
            }
            .navigationDestination(for: CategoryRoute.self) { r in
                CategoryChannelsView(category: r.name).navActions(NavActions(path: $path))
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    NavigationLink(value: SearchRoute()) { Image(systemName: "magnifyingglass") }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if model.npub != nil && model.engine.signerKind() != "readonly" {
                        Button { creating = true } label: { Image(systemName: "plus.bubble") }
                    }
                }
                ToolbarItem(placement: .topBarTrailing) { SignalButton() }
            }
            // pushing while the sheet is still closing builds the chat screen without
            // the environment objects (a crash with the keyboard up), so wait for it
            .sheet(isPresented: $creating, onDismiss: openCreated) {
                NewChannelView(engine: model.engine, close: { creating = false }) { id, _ in
                    mode = 0
                    reload(force: true)
                    created = id
                }
                .environmentObject(model)
                .environmentObject(settings)
            }
        }
        .onAppear { MemLog.shared.mark("chat-list"); reload(force: true) }
        .onChange(of: model.tick) { _, _ in reload(force: false) }
        .onChange(of: model.npub) { _, _ in reload(force: true) }
        .onChange(of: mode) { _, _ in reload(force: true) }
    }

    @ViewBuilder private var categoryRows: some View {
        Section("カテゴリ") {
            ForEach(categories, id: \.name) { c in
                NavigationLink(value: CategoryRoute(name: c.name)) {
                    HStack {
                        Image(systemName: CategoryRoute.icon(c.name)).foregroundStyle(Theme.accent).frame(width: 26)
                        Text(L(c.name))
                        Spacer()
                        Text("\(c.count)").font(.footnote.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
            }
            if settings.showAdultChannels {
                NavigationLink(value: CategoryRoute(name: "成人向け")) {
                    HStack {
                        Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).frame(width: 26)
                        Text("成人向け")
                    }
                }
            }
            if categories.isEmpty {
                HStack { ProgressView(); Text("カテゴリを読み込み中").font(.footnote).foregroundStyle(.secondary) }
            }
        }
    }

    private func row(_ ch: ChannelRow) -> some View {
        NavigationLink(value: ch.id) { ChannelRowView(ch: ch) }.listRowBackground(Color.clear)
    }

    private func openCreated() {
        guard let id = created else { return }
        created = nil
        path.append(id)
    }

    /// Adult channels only when allowed in settings.
    private func visible(_ c: ChannelRow) -> Bool { settings.showAdultChannels || !c.nsfw }

    private func runSearch() {
        searchedAt = model.engine.channelsVersion() &+ model.engine.curationVersion()
        found = searching ? model.engine.searchChannels(query: query, limit: 200) : []
    }

    private func reload(force: Bool) {
        let v = model.engine.channelsVersion() &+ model.engine.curationVersion() &* 7919
        guard force || v != version else { return }
        version = v
        let j = model.engine.joinedChannels()
        if j != joined { joined = j }
        if mode == 2 {
            let n = model.engine.newChannels(days: 30, limit: 200, includeAdult: settings.showAdultChannels)
            if n != newOnes { newOnes = n }
        }
        let c = model.engine.channelCategories()
        if c != categories { categories = c }
        if searching, v != searchedAt {
            searchedAt = v
            let n = model.engine.searchChannels(query: query, limit: 200)
            if n != found { found = n }
        }
        // UI test hook: -openFirstChannel YES [-openChannelNamed name]
        if path.isEmpty, UserDefaults.standard.bool(forKey: "openFirstChannel") {
            let name = UserDefaults.standard.string(forKey: "openChannelNamed")
            let pool = model.engine.channels(offset: 0, limit: 300)
            if let ch = name.flatMap({ n in pool.first { $0.name == n } }) ?? (name == nil ? pool.first : nil) {
                UserDefaults.standard.set(false, forKey: "openFirstChannel")
                path.append(ch.id)
            }
        }
    }
}

struct CategoryRoute: Hashable {
    let name: String

    static func icon(_ name: String) -> String {
        switch name {
        case "雑談": return "bubble.left.and.bubble.right"
        case "Nostr": return "bolt.horizontal"
        case "技術・開発": return "chevron.left.forwardslash.chevron.right"
        case "AI・bot": return "cpu"
        case "ゲーム": return "gamecontroller"
        case "アニメ・マンガ": return "sparkles.tv"
        case "スポーツ・実況": return "sportscourt"
        case "趣味": return "paintpalette"
        case "創作": return "pencil.and.outline"
        case "地域": return "map"
        case "ニュース・情報": return "newspaper"
        case "お金・暗号資産": return "bitcoinsign.circle"
        case "海外": return "globe"
        default: return "square.grid.2x2"
        }
    }
}

/// Channels of one category, most recently active first.
struct CategoryChannelsView: View {
    let category: String
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var rows: [ChannelRow] = []
    @State private var version: UInt64 = .max

    var body: some View {
        List {
            if category == "成人向け" {
                Label("成人向けのチャンネルです。", systemImage: "exclamationmark.triangle")
                    .font(.footnote).foregroundStyle(.orange).listRowSeparator(.hidden)
            }
            ForEach(rows, id: \.id) { ch in
                NavigationLink(value: ch.id) { ChannelRowView(ch: ch) }.listRowBackground(Color.clear)
            }
            if rows.isEmpty {
                HStack { ProgressView(); Text("読み込み中").font(.footnote).foregroundStyle(.secondary) }
            }
        }
        .listStyle(.plain)
        .navigationTitle(L(category))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationDestination(for: String.self) { id in
            let ch = rows.first { $0.id == id }
            ChannelView(channelId: id, name: ch?.name ?? "", picture: ch?.picture.isEmpty == false ? ch?.picture : nil)
        }
        .onAppear { reload(true) }
        .onChange(of: model.tick) { _, _ in reload(false) }
    }

    private func reload(_ force: Bool) {
        let v = model.engine.channelsVersion() &+ model.engine.curationVersion() &* 7919
        guard force || v != version else { return }
        version = v
        let n = model.engine.channelsInCategory(category: category, includeAdult: settings.showAdultChannels)
        if n != rows { rows = n }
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
                HStack(spacing: 6) {
                    Text(ch.name).font(.system(size: settings.bodySize + 1, weight: .bold)).lineLimit(1)
                    if ch.nsfw { Text("成人向け").font(.caption2.bold()).foregroundStyle(.orange) }
                    if let c = ch.category { Text(L(c)).font(.caption2).foregroundStyle(.secondary) }
                    Spacer()
                    if ch.lastAt > 0 {
                        Text(TimeFormat.string(ch.lastAt, settings: settings))
                            .font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                HStack(spacing: 5) {
                    if Date().timeIntervalSince1970 - Double(ch.lastAt) < 600 {
                        Circle().fill(Theme.ok).frame(width: 7, height: 7)
                    }
                    Text(ch.lastAuthor.isEmpty ? (ch.about.isEmpty ? (ch.category.map { L($0) } ?? L("まだ発言がありません")) : ch.about) : "\(ch.lastAuthor): \(ch.lastContent)")
                        .font(.system(size: settings.bodySize - 1)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

