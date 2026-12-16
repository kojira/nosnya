import SwiftUI

/// Search screen (NIP-50 on search relays + local cache).
/// With `author`, searches that user's notes only (from the profile screen).
struct SearchView: View {
    var author: String? = nil
    var authorName: String? = nil
    /// search to run on opening (a tapped hashtag)
    var initial: String? = nil
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote
    @State private var query = ""
    @State private var mode = "notes"
    @State private var token: UInt64?
    @State private var notes: [FeedRow] = []
    @State private var people: [Profile] = []
    @State private var done = true
    @State private var exhausted = false
    @FocusState private var focused: Bool

    var body: some View {
        List {
            if author == nil {
                Picker("", selection: $mode) {
                    Text("投稿").tag("notes")
                    Text("ユーザー").tag("people")
                }
                .pickerStyle(.segmented)
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
            }
            if token != nil {
                if mode == "notes" || author != nil {
                    ForEach(notes, id: \.id) { r in
                        Button { openNote(r.id) } label: { noteRow(r) }.buttonStyle(.plain)
                    }
                } else {
                    ForEach(people, id: \.pubkey) { p in
                        Button { openProfile(p.pubkey) } label: { personRow(p) }.buttonStyle(.plain)
                    }
                }
                HStack {
                    Spacer()
                    if !done {
                        ProgressView(); Text("リレーで検索中…").font(.footnote).foregroundStyle(.secondary)
                    } else if count == 0 {
                        Text("見つかりませんでした").font(.footnote).foregroundStyle(.secondary)
                    } else if exhausted {
                        Text(L("%@ 件（これ以上ありません）", count)).font(.footnote).foregroundStyle(.secondary)
                    } else {
                        ProgressView()
                    }
                    Spacer()
                }
                .listRowSeparator(.hidden)
                // infinite scroll: reaching the bottom asks the relays for older matches
                .onAppear { if done, !exhausted, count > 0 { loadMore() } }
            } else {
                Text(author == nil ? L("投稿の本文や、名前・NIP-05・npub で探せます") : L("%@さんの過去の投稿を探します", authorName ?? L("このユーザー")))
                    .font(.footnote).foregroundStyle(.secondary).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: author == nil ? L("検索") : L("%@さんの投稿を検索", authorName ?? ""))
        .onSubmit(of: .search, run)
        .onChange(of: mode) { _, _ in if !query.isEmpty { run() } }
        .onChange(of: model.tick) { _, _ in refresh() }
        .navigationTitle(author == nil ? L("検索") : L("投稿を検索"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .onAppear {
            if let q = initial, token == nil { query = q; mode = "notes"; run() }
            // UI test hook
            if let q = UserDefaults.standard.string(forKey: "testSearch"), token == nil {
                query = q
                if let m = UserDefaults.standard.string(forKey: "testSearchMode") { mode = m }
                run()
            }
        }
    }

    private var count: Int { (mode == "notes" || author != nil) ? notes.count : people.count }

    private func loadMore() {
        guard let t = token else { return }
        if !model.engine.searchMore(token: t) { exhausted = true } else { done = false }
    }

    private func run() {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        notes = []; people = []
        done = false
        exhausted = false
        token = model.engine.search(query: q, kind: author == nil ? mode : "notes", author: author)
        refresh()
    }

    private func refresh() {
        guard let t = token else { return }
        defer {
            // UI test hook: -testSearchTap YES opens the first result once results are in
            if done, UserDefaults.standard.bool(forKey: "testSearchTap") {
                UserDefaults.standard.set(false, forKey: "testSearchTap")
                if mode == "notes", let r = notes.first { openNote(r.id) } else if let p = people.first { openProfile(p.pubkey) }
            }
        }
        if mode == "notes" || author != nil {
            let r = model.engine.searchNotes(token: t)
            if r.items != notes { notes = r.items }
            done = r.done
            exhausted = r.exhausted
        } else {
            let r = model.engine.searchPeople(token: t)
            if r.items != people { people = r.items }
            done = r.done
            exhausted = r.exhausted
        }
    }

    @ViewBuilder private func noteRow(_ r: FeedRow) -> some View {
        HStack(alignment: .top, spacing: 10) {
            RemoteImage(url: r.picture, size: 36) {
                Theme.color(for: r.pubkey).overlay(Text(String(r.author.prefix(1))).font(.system(size: 14, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            .onTapGesture { openProfile(r.pubkey) }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(r.author).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                    Spacer()
                    Text(TimeFormat.absolute(r.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
                highlighted(r.content)
                    .font(.system(size: settings.bodySize - 1)).lineLimit(6)
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    /// Text with the search words marked.
    private func highlighted(_ s: String) -> Text {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init).filter { !$0.isEmpty }
        var a = AttributedString(s)
        for w in words {
            var range = a.startIndex..<a.endIndex
            while let r = a[range].range(of: w, options: .caseInsensitive) {
                a[r].foregroundColor = Theme.accent
                a[r].inlinePresentationIntent = .stronglyEmphasized
                range = r.upperBound..<a.endIndex
            }
        }
        return Text(a)
    }

    @ViewBuilder private func personRow(_ p: Profile) -> some View {
        HStack(spacing: 12) {
            RemoteImage(url: p.picture, size: 44) {
                Theme.color(for: p.pubkey).overlay(Text(String(p.name.prefix(1))).font(.system(size: 18, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(p.name).font(.system(size: settings.bodySize, weight: .bold)).lineLimit(1)
                    if p.followedByMe { Text("フォロー中").font(.caption2).foregroundStyle(.secondary) }
                }
                if !p.nip05.isEmpty { Text(p.nip05).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                if !p.about.isEmpty { Text(p.about).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }
}

struct SearchRoute: Hashable {
    var author: String? = nil
    var authorName: String? = nil
    var initial: String? = nil
}

/// Opens the search screen with a query (a tapped hashtag).
struct OpenSearchAction {
    let open: (String) -> Void
    func callAsFunction(_ query: String) { open(query) }
}

private struct OpenSearchKey: EnvironmentKey {
    static let defaultValue = OpenSearchAction { _ in }
}

extension EnvironmentValues {
    var openSearch: OpenSearchAction {
        get { self[OpenSearchKey.self] }
        set { self[OpenSearchKey.self] = newValue }
    }
}
