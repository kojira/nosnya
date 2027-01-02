import SwiftUI

/// Bookmarking a post (NIP-51 kind 10003, public), or taking the bookmark off.
@MainActor enum BookmarkPost {
    static func title(_ on: Bool) -> String { on ? L("ブックマークを外す") : L("ブックマーク") }
    static func icon(_ on: Bool) -> String { on ? "bookmark.slash" : "bookmark" }
    private static let toldPublic = "toldBookmarksArePublic"

    static func actions(_ id: String) -> [UIAction] {
        guard let model = AppModel.shared, model.engine.canBookmark(id: id) else { return [] }
        let on = model.engine.isBookmarked(id: id)
        return [UIAction(title: title(on), image: UIImage(systemName: icon(on))) { _ in run(id, on: !on, model: model) }]
    }

    /// The first time, asks at the app root (see `AppModel.bookmarkTarget`).
    static func run(_ id: String, on: Bool, model: AppModel) {
        if on, !UserDefaults.standard.bool(forKey: toldPublic) { model.bookmarkTarget = id; return }
        save(on: on, model: model) { try $0.beginBookmark(id: id, on: on) }
    }

    static func confirmed(_ id: String, model: AppModel) {
        UserDefaults.standard.set(true, forKey: toldPublic)
        run(id, on: true, model: model)
    }

    static func remove(key: String, model: AppModel) {
        save(on: false, model: model) { try $0.beginRemoveBookmark(key: key) }
    }

    /// The tap counts at once, in order; saving waits for the relays and maybe a remote
    /// signer. Not in a Task: those share few threads, and every tap waits in one.
    private static func save(on: Bool, model: AppModel, begin: (Engine) throws -> UInt64) {
        let engine = model.engine
        do {
            let ticket = try begin(engine)
            if engine.signerKind() == "remote" { model.toast = L("署名アプリの承認を待っています") }
            DispatchQueue.global(qos: .userInitiated).async {
                let result = Result { try engine.finishBookmark(ticket: ticket) }
                DispatchQueue.main.async {
                    switch result {
                    case .success: model.toast = on ? L("ブックマークしました") : L("ブックマークを外しました")
                    case .failure(let e): model.toast = e.message
                    }
                }
            }
        } catch { model.toast = error.message }
    }
}

/// Next to the time of the opened post.
struct BookmarkMark: View {
    let shown: Bool

    var body: some View {
        if shown {
            Image(systemName: "bookmark.fill").font(.system(size: 11)).foregroundStyle(Theme.accent)
                .accessibilityLabel("ブックマーク済み")
        }
    }
}

struct BookmarksRoute: Hashable {}

/// Our bookmarks, newest first.
struct BookmarksView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openNote) private var openNote
    @State private var list: Bookmarks?
    @State private var version = ""
    @State private var limit: UInt32 = page
    /// the limit `list` was read with
    @State private var loaded: UInt32 = 0
    private static let page: UInt32 = 100
    /// Long lists take a while to read.
    private static let reader = DispatchQueue(label: "nosnya.bookmarks", qos: .userInitiated)

    var body: some View {
        let editable = model.engine.canEditBookmarks()
        List {
            VStack(alignment: .leading, spacing: 4) {
                Label("ブックマークは公開されます。だれでも見られます", systemImage: "globe")
                if list?.hasPrivate == true { Label("ほかに非公開のブックマークがあります", systemImage: "lock") }
            }
            .font(.footnote).foregroundStyle(.secondary)
            .listRowSeparator(.hidden)
            if let list {
                ForEach(list.items, id: \.key) { b in
                    row(b, editable: editable)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 12))
                        .swipeActions(edge: .trailing) { if editable { removeButton(b).tint(.red) } }
                }
                if list.more {
                    ProgressView().frame(maxWidth: .infinity).listRowSeparator(.hidden)
                        .id(loaded)
                        // once for each read: it may appear again before the next rows are here
                        .onAppear { if limit == loaded { limit += Self.page; open() } }
                } else if list.items.isEmpty, !list.loading {
                    Text("まだブックマークはありません").font(.footnote).foregroundStyle(.secondary).listRowSeparator(.hidden)
                }
            }
            if list == nil || list?.items.isEmpty == true && list?.loading == true {
                ProgressView().frame(maxWidth: .infinity).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .navigationTitle("ブックマーク一覧")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .refreshable { open(again: true) }
        .onAppear { open() }
        .onChange(of: model.npub) { _, _ in list = nil; version = ""; limit = Self.page; loaded = 0; open() }
        .onCoreChange { reload() }
    }

    private func open(again: Bool = false) {
        model.engine.openBookmarks(limit: limit, again: again)
        reload()
    }

    private func reload() {
        let engine = model.engine, npub = model.npub, limit = limit, seen = version
        Self.reader.async {
            let version = "\(limit):" + engine.bookmarksVersion()
            guard version != seen else { return }
            let read = engine.bookmarks(limit: limit)
            DispatchQueue.main.async {
                // another account or more rows were asked for meanwhile: read again already
                guard limit == self.limit, npub == model.npub else { return }
                self.version = version
                loaded = limit
                if read != list { list = read }
            }
        }
    }

    private func removeButton(_ b: Bookmark) -> some View {
        Button { BookmarkPost.remove(key: b.key, model: model) } label: {
            Label(BookmarkPost.title(true), systemImage: BookmarkPost.icon(true))
        }
    }

    @ViewBuilder private func row(_ b: Bookmark, editable: Bool) -> some View {
        if let r = b.row {
            HStack(alignment: .bottom, spacing: 0) {
                FeedRowView(r: r, bubbles: false, settings: settings, onReply: { openNote(r.id) }, onChooseRecipients: { openNote(r.id) }, onReact: {})
                // the others have "…", which means this very post
                if editable, r.kind != 1, r.kind != 1068 { removeIcon(b) }
            }
            .contentShape(Rectangle())
            .onTapGesture { openNote(r.id) }
            .accessibilityAction(named: Text("投稿")) { openNote(r.id) }
            .showsPosts([r.id])
        } else if b.state == .address, let a = b.address {
            HStack(spacing: 4) {
                AddrCard(kind: a.kind, pubkey: a.pubkey, identifier: a.identifier, relays: [])
                if editable { removeIcon(b) }
            }
            .showsPosts([a.id])
        } else {
            HStack(spacing: 8) {
                switch b.state {
                case .searching: ProgressView().controlSize(.small); Text("読み込み中")
                case .deleted: Image(systemName: "trash"); Text("削除されています")
                case .hidden: Image(systemName: "eye.slash"); Text("ミュートしています")
                case .other: Image(systemName: "questionmark.square.dashed"); Text(L("表示できない種類です（%@）", b.label)).lineLimit(2)
                default: Image(systemName: "questionmark.bubble"); Text("見つかりません")
                }
                Spacer(minLength: 4)
                if editable { removeIcon(b) }
            }
            .font(.footnote).foregroundStyle(.secondary)
            .frame(minHeight: 44)
        }
    }

    private func removeIcon(_ b: Bookmark) -> some View {
        removeButton(b).labelStyle(.iconOnly).buttonStyle(.borderless)
            .font(.system(size: 14)).foregroundStyle(.secondary)
            .frame(minWidth: 44, minHeight: 44)
    }
}
