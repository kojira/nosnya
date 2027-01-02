import SwiftUI

/// Bookmarking a post (NIP-51 kind 10003, public or private), or taking the bookmark off.
@MainActor enum BookmarkPost {
    static func title(_ to: Bookmarked) -> String {
        switch to {
        case .no: L("ブックマークを外す")
        case .public: L("ブックマーク")
        case .private: L("非公開でブックマーク")
        }
    }
    static func icon(_ to: Bookmarked) -> String {
        switch to {
        case .no: "bookmark.slash"
        case .public: "bookmark"
        case .private: "lock"
        }
    }
    private static let toldPublic = "toldBookmarksArePublic"

    static func actions(_ id: String) -> [UIAction] {
        guard let model = AppModel.shared else { return [] }
        return choices(id, model: model).map { to in
            UIAction(title: title(to), image: UIImage(systemName: icon(to))) { _ in run(id, to: to, model: model) }
        }
    }

    /// What the menu of this post offers.
    static func choices(_ id: String, model: AppModel) -> [Bookmarked] {
        guard model.engine.canBookmark(id: id) else { return [] }
        return model.engine.bookmarked(id: id) == .no ? [.public, .private] : [.no]
    }

    /// The first time, asks at the app root (see `AppModel.bookmarkTarget`).
    static func run(_ id: String, to: Bookmarked, model: AppModel) {
        if to == .public, !UserDefaults.standard.bool(forKey: toldPublic) { model.bookmarkTarget = id; return }
        let done = switch to {
        case .no: L("ブックマークを外しました")
        case .public: L("ブックマークしました")
        case .private: L("非公開でブックマークしました")
        }
        save(done, model: model) { try $0.beginBookmark(id: id, to: to) }
    }

    static func confirmed(_ id: String, model: AppModel) {
        UserDefaults.standard.set(true, forKey: toldPublic)
        run(id, to: .public, model: model)
    }

    static func remove(key: String, model: AppModel) {
        save(L("ブックマークを外しました"), model: model) { try $0.beginRemoveBookmark(key: key) }
    }

    static func move(key: String, private: Bool, model: AppModel) {
        let done = `private` ? L("非公開にしました。前に公開した記録がリレーに残ることがあります") : L("公開しました")
        save(done, model: model) { try $0.beginMoveBookmark(key: key, private: `private`) }
    }

    /// The tap counts at once, in order; saving waits for the relays and maybe a remote
    /// signer. Not in a Task: those share few threads, and every tap waits in one.
    private static func save(_ done: String, model: AppModel, begin: (Engine) throws -> UInt64) {
        let engine = model.engine
        do {
            let ticket = try begin(engine)
            if engine.signerKind() == "remote" { model.toast = L("署名アプリの承認を待っています") }
            DispatchQueue.global(qos: .userInitiated).async {
                let result = Result { try engine.finishBookmark(ticket: ticket) }
                DispatchQueue.main.async {
                    switch result {
                    case .success: model.toast = done
                    case .failure(let e): model.toast = e.message
                    }
                }
            }
        } catch { model.toast = error.message }
    }
}

/// Next to the time of the opened post.
struct BookmarkMark: View {
    let state: Bookmarked

    var body: some View {
        if state != .no {
            HStack(spacing: 2) {
                Image(systemName: "bookmark.fill").font(.system(size: 11))
                if state == .private { Image(systemName: "lock.fill").font(.system(size: 9)) }
            }
            .foregroundStyle(Theme.accent)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(state == .private ? Text("非公開でブックマーク済み") : Text("ブックマーク済み"))
        }
    }
}

struct BookmarksRoute: Hashable {}

/// Our bookmarks: private ones, then public ones, each newest first.
struct BookmarksView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openNote) private var openNote
    @State private var list: Bookmarks?
    @State private var version = ""
    @State private var limit: UInt32 = page
    /// the limit `list` was read with
    @State private var loaded: UInt32 = 0
    /// the private one to be made public, waiting for "everybody can see it"
    @State private var publishing: String?
    private static let page: UInt32 = 100
    /// Long lists take a while to read.
    private static let reader = DispatchQueue(label: "nosnya.bookmarks", qos: .userInitiated)

    var body: some View {
        let editable = model.engine.canEditBookmarks()
        List {
            VStack(alignment: .leading, spacing: 4) {
                Label("鍵の印のものは自分だけ、ほかはだれでも見られます", systemImage: "globe")
                if let list { privateNote(list) }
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
                } else if list.items.isEmpty, !list.loading, list.private == .listed {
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
        .alert("公開しますか？", isPresented: Binding(get: { publishing != nil }, set: { if !$0 { publishing = nil } }), presenting: publishing) { key in
            Button("公開する") { BookmarkPost.move(key: key, private: false, model: model) }
            Button("やめる", role: .cancel) {}
        } message: { _ in Text("だれでも見られるようになります") }
        .onChange(of: model.npub) { _, _ in list = nil; publishing = nil; version = ""; limit = Self.page; loaded = 0; open() }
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

    /// Only when private ones are missing from the list.
    @ViewBuilder private func privateNote(_ list: Bookmarks) -> some View {
        switch list.private {
        case .listed: EmptyView()
        case .reading: Label("非公開のブックマークを読み込み中", systemImage: "lock")
        case .noKey: Label("閲覧専用のため、非公開のブックマークは読めません", systemImage: "lock")
        // while loading, they may be about to be read
        case .unread: if !list.loading {
            Button { model.engine.readPrivateBookmarks(); reload() } label: {
                Label("ほかに非公開のブックマークがあります。押すともう一度読みます", systemImage: "lock")
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
        }
        }
    }

    private func removeButton(_ b: Bookmark) -> some View {
        Button { BookmarkPost.remove(key: b.key, model: model) } label: {
            Label(BookmarkPost.title(.no), systemImage: BookmarkPost.icon(.no))
        }
    }

    @ViewBuilder private func row(_ b: Bookmark, editable: Bool) -> some View {
        if let r = b.row {
            HStack(alignment: .bottom, spacing: 0) {
                FeedRowView(r: r, bubbles: false, settings: settings, onReply: { openNote(r.id) }, onChooseRecipients: { openNote(r.id) }, onReact: {})
                if editable { rowMenu(b) }
            }
            .contentShape(Rectangle())
            .onTapGesture { openNote(r.id) }
            .accessibilityAction(named: Text("投稿")) { openNote(r.id) }
            .showsPosts([r.id])
        } else if b.state == .address, let a = b.address {
            HStack(spacing: 4) {
                AddrCard(kind: a.kind, pubkey: a.pubkey, identifier: a.identifier, relays: [])
                if editable { rowMenu(b) }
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
                if editable { rowMenu(b) }
            }
            .font(.footnote).foregroundStyle(.secondary)
            .frame(minHeight: 44)
        }
    }

    /// Says whether it is private, and changes that.
    private func rowMenu(_ b: Bookmark) -> some View {
        Menu {
            if b.private {
                Button { publishing = b.key } label: { Label("公開にする", systemImage: "globe") }
            } else {
                Button { BookmarkPost.move(key: b.key, private: true, model: model) } label: { Label("非公開にする", systemImage: "lock") }
            }
            removeButton(b)
        } label: {
            Image(systemName: b.private ? "lock.fill" : "bookmark").font(.system(size: 14)).foregroundStyle(Color.secondary)
                .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(b.private ? Text("非公開のブックマーク") : Text("公開のブックマーク"))
    }
}
