import SwiftUI

/// The fetch behind one followers screen; stops when the screen is gone
/// (not when a follower's profile is pushed on top of it).
final class FollowersFetch: ObservableObject {
    let engine: Engine
    let token: UInt64
    init(engine: Engine, pubkey: String) {
        self.engine = engine
        token = engine.openFollowers(pubkey: pubkey)
    }
    deinit { engine.closeFollowers(token: token) }
}

/// People whose newest follow list has `pubkey`, fetched from the relays
/// while this screen is open. The count is only what was found ("N 人以上").
struct FollowersView: View {
    let pubkey: String
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @StateObject private var fetch: FollowersFetch
    @State private var page = FollowerPage(items: [], loading: true, more: true)
    @State private var version = ""
    @State private var filter = ""
    /// people followed from this screen, waiting for the new list
    @State private var following: Set<String> = []
    @State private var error: String?
    /// rows on screen whose profiles were asked for
    @State private var visible: Set<String> = []
    @State private var askScheduled = false

    init(pubkey: String, engine: Engine) {
        self.pubkey = pubkey
        _fetch = StateObject(wrappedValue: FollowersFetch(engine: engine, pubkey: pubkey))
    }

    private var mine: Bool { model.npub != nil && model.engine.myPubkey() == pubkey }
    private var canFollow: Bool { mine && model.engine.signerKind() != "readonly" }

    var body: some View {
        List {
            if !following.isEmpty && model.engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
            if let e = error { Text(e).font(.footnote).foregroundStyle(.red) }
            // a plain row, not a section header: plain-style headers stick and show through the rows
            Text(page.loading ? L("%@ 人（取得中…）", page.items.count) : L("%@ 人以上", page.items.count))
                .font(.footnote).foregroundStyle(.secondary)
                .listRowSeparator(.hidden)
            if !page.loading && shown.isEmpty {
                Text(filter.isEmpty ? L("フォロワーは見つかりませんでした") : L("見つかりませんでした"))
                    .font(.footnote).foregroundStyle(.secondary)
            }
            ForEach(shown, id: \.pubkey) { f in
                row(f).onAppear { appeared(f.pubkey) }
            }
            if page.loading {
                HStack { Spacer(); ProgressView(); Spacer() }.listRowSeparator(.hidden)
            } else if page.more {
                // reaching the bottom asks for older lists
                Button(L("続きを読み込む")) { more() }
                    .font(.footnote)
                    .frame(maxWidth: .infinity)
                    .buttonStyle(.borderless)
                    .listRowSeparator(.hidden)
                    .onAppear { more() }
            }
        }
        .listStyle(.plain)
        .searchable(text: $filter, placement: .navigationBarDrawer(displayMode: .always), prompt: L("名前・npub・hex で絞り込み"))
        .navigationTitle(L("フォロワー"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .onAppear {
            MemLog.shared.mark("followers")
            reload()
        }
        .onCoreChange { reload() }
    }

    @ViewBuilder private func row(_ f: Follower) -> some View {
        let name = f.petname ?? display(f)
        HStack(spacing: 10) {
            PersonRowLabel(pubkey: f.pubkey, name: name, original: f.petname != nil ? display(f) : nil, picture: f.picture, nip05: f.nip05, nip05State: f.nip05State, about: f.about)
            Spacer(minLength: 4)
            if canFollow && !f.followedByMe {
                let waiting = following.contains(f.pubkey)
                Button { follow(f.pubkey) } label: {
                    Text(waiting ? L("承認待ち") : L("フォローする")).font(.caption.bold())
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(Capsule().fill(waiting ? Color(.tertiarySystemFill) : Theme.accent))
                        .foregroundStyle(waiting ? Color.primary : Color.white)
                }
                .buttonStyle(.borderless)
                .disabled(waiting)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { openProfile(f.pubkey) }
    }

    private var shown: [Follower] {
        let q = filter.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return page.items }
        return page.items.filter { f in
            [f.petname ?? "", f.profileName, f.username, f.nip05, f.npub, f.pubkey].contains { $0.lowercased().contains(q) }
        }
    }

    private func display(_ f: Follower) -> String {
        f.profileName.isEmpty ? String(f.npub.prefix(12)) + "…" : f.profileName
    }

    private func reload() {
        let v = model.engine.followersVersion(token: fetch.token)
        guard v != version else { return }
        version = v
        let p = model.engine.followers(token: fetch.token)
        following.subtract(p.items.filter(\.followedByMe).map(\.pubkey))
        if p != page { page = p }
    }

    private func more() {
        guard page.more, !page.loading else { return }
        model.engine.moreFollowers(token: fetch.token)
        version = ""
        reload()
    }

    /// Profiles are asked for in one batch for the rows that came on screen.
    private func appeared(_ pk: String) {
        guard !visible.contains(pk) else { return }
        visible.insert(pk)
        guard !askScheduled else { return }
        askScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
            askScheduled = false
            let missing = page.items.filter { visible.contains($0.pubkey) && $0.profileName.isEmpty }.map(\.pubkey)
            if !missing.isEmpty { model.engine.requestProfiles(pubkeys: missing) }
        }
    }

    /// Adds one person to our newest follow list (same safeguards as the
    /// follow list editor; a remote signer is waited for off the main thread).
    private func follow(_ pk: String) {
        following.insert(pk)
        error = nil
        let engine = model.engine
        let edit = FollowEdit(remove: [], add: [pk], petnames: [], allowLargeDrop: false)
        Task.detached {
            do {
                _ = try engine.editFollows(edit: edit)
                await MainActor.run { version = ""; reload() }
            } catch {
                let refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != nil
                await MainActor.run {
                    following.remove(pk)
                    self.error = refused ? L("署名できませんでした: %@", error.message) : error.message
                }
            }
        }
    }
}
