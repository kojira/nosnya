import SwiftUI

/// Opens a user's profile from anywhere inside a tab's NavigationStack.
struct OpenProfileAction {
    let open: (String) -> Void
    func callAsFunction(_ pubkey: String) { open(pubkey) }
}

private struct OpenProfileKey: EnvironmentKey {
    static let defaultValue = OpenProfileAction { _ in }
}

extension EnvironmentValues {
    var openProfile: OpenProfileAction {
        get { self[OpenProfileKey.self] }
        set { self[OpenProfileKey.self] = newValue }
    }
}

/// An author's name inside a card: only the name opens the profile, the card keeps its own tap.
/// The own style is set here so a surrounding list or bordered style does not restyle the name.
/// The hit area reaches 44 pt tall without changing the layout; it extends above and below the
/// name, so a sibling placed above it that must keep its own tap needs `.zIndex(1)`.
struct AuthorName<Content: View>: View {
    let name: String
    let pubkey: String
    /// set inside sheets to close them before the profile is pushed
    var open: ((String) -> Void)?
    /// keeps the hit area to the name itself, for cells where the 44 pt area would cover the title
    var tightTapArea = false
    @ViewBuilder let content: Content
    @Environment(\.openProfile) private var openProfile
    var body: some View {
        Button { if let open { open(pubkey) } else { openProfile(pubkey) } } label: { content }
            .buttonStyle(AuthorNameStyle(tight: tightTapArea))
            .accessibilityLabel(L("%@のプロフィール", name))
    }
}

extension AuthorName where Content == Text {
    init(_ name: String, pubkey: String, open: ((String) -> Void)? = nil) {
        self.init(name: name, pubkey: pubkey, open: open) { Text(name) }
    }
}

/// Avatar and name as one profile button, filling the width it is given.
struct AuthorLine: View {
    let name: String
    let pubkey: String
    let picture: String?
    /// only the avatar and name open the profile (no full width, no 44 pt height)
    var tightTapArea = false
    var body: some View {
        AuthorName(name: name, pubkey: pubkey, tightTapArea: tightTapArea) {
            HStack(spacing: 4) {
                RemoteImage(url: picture, size: 16) { Theme.color(for: pubkey) }.clipShape(Circle())
                Text(name).lineLimit(1)
                if !tightTapArea { Spacer(minLength: 0) }
            }
        }
    }
}

/// Dims while pressed; the tap area is at least 44 pt tall unless `tight`.
private struct AuthorNameStyle: ButtonStyle {
    let tight: Bool
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.5 : 1)
            .contentShape(AuthorTapArea(grows: !tight))
    }
}

/// The view's rectangle grown evenly above and below to 44 pt.
private struct AuthorTapArea: Shape {
    let grows: Bool
    func path(in rect: CGRect) -> Path {
        Path(grows ? rect.insetBy(dx: 0, dy: -max(0, (44 - rect.height) / 2)) : rect)
    }
}

/// Navigation value for profiles (distinct from channel ids, which are Strings).
struct ProfileRoute: Hashable { let pubkey: String }

/// The own statistics, and a channel opened from there. On the path like the
/// profiles opened from them, so that going back leads here again.
struct StatsRoute: Hashable {}
struct StatsChannelRoute: Hashable { let id: String; let name: String; let picture: String? }

/// Icon / banner opened in the full-screen viewer.
struct ImageViewerTarget: Identifiable {
    let urls: [String]
    let start: Int
    var id: String { urls.joined(separator: "|") }
}

/// Actions that push onto a tab's NavigationStack.
struct NavActions {
    let profile: OpenProfileAction
    let note: OpenNoteAction
    let search: OpenSearchAction
    init(path: Binding<NavigationPath>) {
        profile = OpenProfileAction { pk in path.wrappedValue.append(ProfileRoute(pubkey: pk)) }
        note = OpenNoteAction { id, destination in path.wrappedValue.appendNote(id, destination: destination) }
        search = OpenSearchAction { q in path.wrappedValue.append(SearchRoute(initial: q)) }
    }
}

extension View {
    func navActions(_ a: NavActions) -> some View {
        environment(\.openProfile, a.profile).environment(\.openNote, a.note).environment(\.openSearch, a.search)
    }

    /// Make `openProfile` push onto this NavigationStack's path.
    func profileNavigation(path: Binding<NavigationPath>) -> some View {
        let openP = OpenProfileAction { pk in path.wrappedValue.append(ProfileRoute(pubkey: pk)) }
        let openN = OpenNoteAction { id, destination in path.wrappedValue.appendNote(id, destination: destination) }
        let openS = OpenSearchAction { q in path.wrappedValue.append(SearchRoute(initial: q)) }
        // pushed screens do not reliably inherit environment values set here,
        // so every destination gets the same actions explicitly
        return self
            .environment(\.openProfile, openP)
            .environment(\.openNote, openN)
            .environment(\.openSearch, openS)
            .modifier(PendingProfile(open: openP))
            // the root disappears when a screen is pushed, so the screen on top
            // takes a profile asked for from a sheet (see PendingProfile)
            .navigationDestination(for: ProfileRoute.self) { r in
                ProfileView(pubkey: r.pubkey).environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: NoteRoute.self) { r in
                NoteView(id: r.id).environment(\.openProfile, openP).environment(\.openNote, openN.quoting(to: r.destination)).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: MomentRoute.self) { r in
                MomentView(moment: r).environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: DrawingRoute.self) { r in
                DrawingView(pubkey: r.pubkey, identifier: r.identifier).environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: BookmarksRoute.self) { _ in
                BookmarksView().environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: StatsRoute.self) { _ in
                StatsView().environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: StatsChannelRoute.self) { r in
                ChannelView(channelId: r.id, name: r.name, picture: r.picture).environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
            .navigationDestination(for: SearchRoute.self) { r in
                SearchView(author: r.author, authorName: r.authorName, initial: r.initial).environment(\.openProfile, openP).environment(\.openNote, openN).environment(\.openSearch, openS)
                    .modifier(PendingProfile(open: openP))
            }
    }
}

/// Opens a profile asked for from a sheet at the app root, from the screen on top
/// of the tab on screen.
struct PendingProfile: ViewModifier {
    let open: OpenProfileAction
    @EnvironmentObject var model: AppModel
    @State private var visible = false
    func body(content: Content) -> some View {
        content
            .onAppear { visible = true }
            .onDisappear { visible = false }
            .onChange(of: model.pendingProfile) { _, pk in
                guard visible, let pk else { return }
                model.pendingProfile = nil
                open(pk)
            }
    }
}

struct ProfileView: View {
    let pubkey: String
    /// false when shown as a tab's root (the 自分 tab), so the tab bar stays
    var hidesTabBar = true
    @EnvironmentObject var model: AppModel
    @Environment(\.dynamicTypeSize) private var typeSize
    @EnvironmentObject var settings: Settings
    @State private var p: Profile?
    @State private var busy = false
    @State private var error: String?
    /// follow state asked of the remote signer, shown until it answers
    @State private var pendingFollow: Bool?
    @MainActor private static var testFollowTapped = false
    @State private var aboutExpanded = false
    @State private var copied = false
    @State private var jsonFor: JSONTarget?
    @State private var celebrating = false
    @State private var celebrated = false
    @State private var editing = false
    @State private var editingStatus = false
    @State private var openedSong: SongDetail?
    /// the person was muted already when the song was opened: no reason to close it
    @State private var openedSongMuted = false
    @State private var viewer: ImageViewerTarget?
    @State private var naming: PetnameTarget?
    /// pictures and videos only; every profile starts with its posts
    @State private var media = false
    @State private var pickerEdge: CGFloat?
    @State private var showingFollows = false
    @State private var showingFollowers = false
    @State private var showingRelays = false
    /// relays in their NIP-65 list (nil when it is not known)
    @State private var relayCount: Int?
    @State private var muteState = ""
    @State private var badges: [ProfileBadge] = []
    @State private var pinned: [FeedRow] = []
    @State private var openedBadge: ProfileBadge?
    @State private var choosingBadges = false
    @State private var givingBadge = false
    @Environment(\.displayScale) private var displayScale
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote

    var body: some View {
        // the profile scrolls away with the posts (newest first)
        ZStack {
            FeedView(feed: "user:\(pubkey)", composer: false, tabTag: -1, newestFirst: true, header: top, pinned: pinned)
                .behindMedia(media)
            if media {
                MediaListView(feed: "user:\(pubkey)", header: top, headerEdge: pickerEdge, list: MediaLists.list("user:\(pubkey)", model))
            }
        }
        .navigationTitle(p?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(hidesTabBar ? .hidden : .automatic, for: .tabBar)
        .toolbar {
            if let p {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink(value: SearchRoute(author: p.pubkey, authorName: p.name)) {
                        Image(systemName: "magnifyingglass")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button { UIPasteboard.general.string = p.npub } label: { Label("npub をコピー", systemImage: "doc.on.doc") }
                        Button { UIPasteboard.general.string = p.pubkey } label: { Label("公開鍵（hex）をコピー", systemImage: "number") }
                        if let id = p.eventId {
                            Button { jsonFor = JSONTarget(id: id) } label: { Label("プロフィールの JSON を表示", systemImage: "curlybraces") }
                        }
                        if !p.isMe && p.followedByMe && model.engine.signerKind() != "readonly" {
                            Button {
                                naming = PetnameTarget(pubkey: p.pubkey, name: p.profileName.isEmpty ? p.name : p.profileName, petname: p.petname ?? "")
                            } label: { Label("呼び名", systemImage: "character.cursor.ibeam") }
                        }
                        if !p.isMe && model.npub != nil && model.engine.signerKind() != "readonly" {
                            Button { givingBadge = true } label: { Label(L("バッジを贈る"), systemImage: "gift") }
                        }
                        if !p.isMe {
                            Divider()
                            let state = muteState
                            let canPublish = model.npub != nil && model.engine.signerKind() != "readonly"
                            if state == "local" || state == "both" {
                                Button { _ = try? model.engine.setMutedLocal(pubkey: p.pubkey, mute: false); reload() } label: { Label("この端末のミュートを解除", systemImage: "speaker.wave.2") }
                            } else {
                                Button { _ = try? model.engine.setMutedLocal(pubkey: p.pubkey, mute: true); reload() } label: { Label("この端末だけでミュート", systemImage: "iphone") }
                            }
                            if canPublish {
                                if state == "synced" || state == "both" {
                                    Button { model.editPrivateMutes({ [pk = p.pubkey] in try $0.setMuted(session: $1, pubkey: pk, mute: false) }) { _ in reload() } } label: { Label("ミュートリストから外す", systemImage: "speaker.wave.2") }
                                } else {
                                    Button { model.editPrivateMutes({ [pk = p.pubkey] in try $0.setMuted(session: $1, pubkey: pk, mute: true) }) { _ in reload() } } label: { Label("暗号化してミュート", systemImage: "list.bullet") }
                                }
                                Button(role: .destructive) { model.reportTarget = ReportTarget(pubkey: p.pubkey, name: p.name, noteId: nil) } label: {
                                    Label("この人を通報", systemImage: "exclamationmark.bubble")
                                }
                            }
                        }
                        ShareLink(item: "nostr:\(p.npub)") { Label("共有", systemImage: "square.and.arrow.up") }
                    } label: { Image(systemName: "ellipsis.circle") }
                }
            }
        }
        .onAppear {
            model.engine.openProfile(pubkey: pubkey)
            model.engine.openBadges(pubkey: pubkey)
            model.engine.openPins(pubkey: pubkey)
            reload()
        }
        .onDisappear { model.engine.closeProfile(pubkey: pubkey) }
        .sheet(item: $jsonFor) { t in NavigationStack { EventJSONView(id: t.id) } }
        .sheet(isPresented: $editing) { ProfileEditView(engine: model.engine, close: { editing = false }) { reload() } }
        .sheet(isPresented: $editingStatus) { StatusEditView(engine: model.engine) { editingStatus = false } }
        .sheet(item: $openedSong) { SongSheet(detail: $0) }
        .navigationDestination(isPresented: $showingFollows) {
            FollowListView(pubkey: pubkey).environment(\.openProfile, openProfile)
        }
        .navigationDestination(isPresented: $showingFollowers) {
            FollowersView(pubkey: pubkey, engine: model.engine).environment(\.openProfile, openProfile)
        }
        .navigationDestination(isPresented: $showingRelays) {
            ProfileRelaysView(pubkey: pubkey, isMe: p?.isMe ?? false)
        }
        .navigationDestination(isPresented: $choosingBadges) {
            OwnBadgesView().environment(\.openProfile, openProfile)
        }
        .sheet(isPresented: $givingBadge) {
            if let p { NavigationStack { MadeBadgesView(person: p) }.environmentObject(model).environmentObject(settings) }
        }
        .sheet(item: $openedBadge) { BadgeSheet(badge: $0).environment(\.openProfile, openProfile) }
        .sheet(item: $naming) { t in PetnameSheet(target: t) { savePetname(t.pubkey, $0) } }
        .fullScreenCover(item: $viewer) { v in ImageGallery(urls: v.urls, start: v.start) }
        // their birthday: cats float up (once per opening of the profile)
        .overlay {
            if celebrating { BirthdayCats().transition(.opacity) }
        }
        .onChange(of: p?.birthdayToday) { _, today in
            if today == true && !celebrated {
                celebrated = true
                celebrating = true
                DispatchQueue.main.asyncAfter(deadline: .now() + 6) { celebrating = false }
            }
        }
        .onCoreChange { reload() }
    }

    /// The profile and what to show below it.
    private var top: AnyView? {
        p.map { p in
            AnyView(VStack(spacing: 0) {
                header(p)
                ProfileMediaPicker(media: $media) { pickerEdge = $0 }
            }
            .environmentObject(model).environmentObject(settings))
        }
    }

    private func reload() {
        let n = model.engine.profile(pubkey: pubkey)
        if n != p { p = n }
        let ms = model.engine.muteState(pubkey: n.pubkey)
        if ms != muteState { muteState = ms }
        // the sheet keeps the song it was opened with, also when that ends or another one starts
        if let song = openedSong?.song, !openedSongMuted, model.engine.isSongMuted(pubkey: n.pubkey, song: song) { openedSong = nil }
        let rc = model.engine.profileRelays(pubkey: pubkey)?.count
        if rc != relayCount { relayCount = rc }
        let bs = model.engine.profileBadges(pubkey: pubkey, px: UInt32(BadgeRow.size * displayScale))
        if bs != badges { badges = bs }
        let pins = model.engine.pinnedPosts(pubkey: pubkey)
        if pins != pinned { pinned = pins }
        // UI test hook: -testFollowTap YES presses フォロー once
        if UserDefaults.standard.bool(forKey: "testFollowTap"), !Self.testFollowTapped, !n.isMe, model.npub != nil,
           model.engine.profile(pubkey: model.engine.myPubkey() ?? "").following != nil {
            Self.testFollowTapped = true
            toggleFollow(n)
        }
        if let want = pendingFollow, n.followedByMe == want || model.engine.signingStatus().waiting == 0 {
            pendingFollow = nil
            if n.followedByMe != want, let e = model.engine.signingStatus().lastError {
                error = L("署名できませんでした: %@", AppLanguage.coreMessage(e))
            }
        }
    }

    /// NIP-38 user status
    private func statusLabel(_ text: String, _ segments: [Segment]) -> some View {
        Label {
            StatusText(text: text, segments: segments, uiFont: .preferred(.footnote, at: typeSize), lines: 2)
        } icon: {
            Image(systemName: "text.bubble")
        }
        .font(.footnote)
    }

    @ViewBuilder private func header(_ p: Profile) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .bottomLeading) {
                // the banner must never size the layout: a fixed-height box, image as overlay, clipped
                Color(.secondarySystemBackground)
                    .frame(maxWidth: .infinity).frame(height: 96)
                    .overlay {
                        if let b = p.banner {
                            BannerImage(url: b)
                                .contentShape(Rectangle())
                                .onTapGesture { viewer = ImageViewerTarget(urls: [b] + (p.picture.map { [$0] } ?? []), start: 0) }
                        } else {
                            LinearGradient(colors: [Theme.color(for: p.pubkey).opacity(0.6), Theme.accent.opacity(0.5)], startPoint: .topLeading, endPoint: .bottomTrailing)
                        }
                    }
                    .clipped()
                RemoteImage(url: p.picture, size: 72) {
                    Theme.color(for: p.pubkey).overlay(Text(String(p.name.prefix(1))).font(.system(size: 28, weight: .bold)).foregroundStyle(.white))
                }
                .clipShape(Circle())
                .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 3))
                .contentShape(Circle())
                .onTapGesture {
                    if let pic = p.picture { viewer = ImageViewerTarget(urls: [pic] + (p.banner.map { [$0] } ?? []), start: 0) }
                }
                .offset(x: 16, y: 36)
            }
            .padding(.bottom, 30)
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(p.name).font(.title3.bold()).lineLimit(2)
                    if p.petname != nil, !p.profileName.isEmpty, p.profileName != p.name {
                        // our petname is shown; their own name stays visible, small
                        Text(p.profileName).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    }
                    if p.isMe && model.npub != nil && model.engine.signerKind() != "readonly" {
                        Button { editingStatus = true } label: {
                            statusLabel(p.status ?? L("ステータスを書く"), p.statusSegments)
                                .foregroundStyle(p.status == nil ? .tertiary : .secondary)
                                .padding(.vertical, 4)
                                .frame(minWidth: 44, minHeight: 44, alignment: .bottomLeading).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        // as high as a finger needs, or it also takes taps on the song below; the room is under the name
                        .padding(.top, -18)
                        .accessibilityHint(p.status == nil ? "" : L("ステータスを編集"))
                    } else if let st = p.status {
                        statusLabel(st, p.statusSegments).foregroundStyle(.secondary)
                    }
                    if let song = p.music {
                        ProfileSong(detail: SongDetail(song: song, segments: p.musicSegments, page: p.musicPage.flatMap(URL.init(string:)), cover: p.musicCover, missing: p.musicCoverMissing)) {
                            openedSongMuted = model.engine.isSongMuted(pubkey: p.pubkey, song: $0.song)
                            openedSong = $0
                        }
                    }
                    if p.followsMe {
                        Text("フォローされています").font(.caption2.bold()).foregroundStyle(.secondary)
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .background(Capsule().fill(Color(.tertiarySystemFill)))
                    }
                    if !p.username.isEmpty && p.username != p.name {
                        Text("@\(p.username)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    }
                    if !p.nip05.isEmpty {
                        Nip05Label(address: p.nip05, state: p.nip05State, prominent: true).font(.footnote)
                    }
                    Button {
                        UIPasteboard.general.string = p.npub
                        withAnimation { copied = true }
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { withAnimation { copied = false } }
                    } label: {
                        HStack(spacing: 4) {
                            Text(shortNpub(p.npub)).font(.system(.caption, design: .monospaced))
                            Image(systemName: copied ? "checkmark" : "doc.on.doc").font(.caption2)
                            if copied { Text("コピーしました").font(.caption2) }
                        }
                        .foregroundStyle(copied ? Theme.ok : .secondary)
                        .padding(.horizontal, 8).padding(.vertical, 3)
                        .background(Capsule().fill(Color(.tertiarySystemFill)))
                    }
                    .buttonStyle(.plain)
                    .padding(.top, 2)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if !p.isMe && model.npub != nil && model.engine.signerKind() != "readonly" {
                    YoButton(pubkey: p.pubkey)
                }
                // zap the person (not a note); only when they have a lightning address
                if !p.isMe && p.zappable && model.npub != nil && model.engine.signerKind() != "readonly" {
                    Button { model.zapTarget = ZapTarget(pubkey: p.pubkey, noteId: nil, name: p.name) } label: {
                        Image(systemName: "bolt.fill").font(.subheadline.bold()).foregroundStyle(Theme.zap)
                            .padding(.horizontal, 12).padding(.vertical, 7)
                            .background(Capsule().fill(Color(.tertiarySystemFill)))
                    }
                    .accessibilityLabel("Zap")
                }
                if p.isMe && model.npub != nil {
                    NavigationLink(value: StatsRoute()) {
                        Image(systemName: "chart.bar.xaxis").font(.subheadline.bold())
                            .padding(.horizontal, 14).padding(.vertical, 7)
                            .background(Capsule().fill(Color(.tertiarySystemFill)))
                            .foregroundStyle(Color.primary)
                    }
                    // above the posts it is in a list, which would put an arrow after it and stretch it
                    // (Xcode 16 cannot hide the arrow)
                    #if compiler(>=6.2)
                    .navigationLinkIndicatorVisibility(.hidden)
                    #endif
                    .fixedSize()
                    .accessibilityLabel(L("自分の統計"))
                }
                if p.isMe && model.engine.signerKind() != "readonly" {
                    Button { editing = true } label: {
                        Image(systemName: "pencil").font(.subheadline.bold())
                            .padding(.horizontal, 14).padding(.vertical, 7)
                            .background(Capsule().fill(Color(.tertiarySystemFill)))
                            .foregroundStyle(Color.primary)
                    }
                    .accessibilityLabel("プロフィールを編集")
                }
                if !p.isMe && model.npub != nil {
                    if PushNotifications.service != nil {
                        AuthorPushBell(pubkey: p.pubkey)
                    }
                    Button {
                        toggleFollow(p)
                    } label: {
                        Text(pendingFollow != nil ? L("承認待ち") : p.followedByMe ? L("フォロー中") : L("フォローする")).font(.subheadline.bold())
                            .padding(.horizontal, 14).padding(.vertical, 7)
                            .background(Capsule().fill(p.followedByMe ? Color(.tertiarySystemFill) : Theme.accent))
                            .foregroundStyle(p.followedByMe ? Color.primary : Color.white)
                    }
                    .disabled(busy || pendingFollow != nil)
                }
            }
            BadgeRow(badges: badges, open: { openedBadge = $0 },
                     choose: p.isMe && model.npub != nil && model.engine.signerKind() != "readonly" ? { choosingBadges = true } : nil)
            if !p.aboutSegments.isEmpty {
                // the whole about text: links stay links, no OG card in the profile
                let long = p.about.count > 280 || p.about.filter({ $0 == "\n" }).count > 10
                InlineText(segments: p.aboutSegments, fontSize: settings.bodySize - 1, foreground: .primary, linkColor: Theme.accent)
                    .lineLimit(long && !aboutExpanded ? 10 : nil)
                    .fixedSize(horizontal: false, vertical: true)
                if long {
                    Button(aboutExpanded ? L("閉じる") : L("続きを読む")) { withAnimation { aboutExpanded.toggle() } }
                        .font(.footnote.bold())
                }
            }
            // the header is hosted inside the feed's list: push from the profile itself
            HStack(spacing: 16) {
                if let f = p.following {
                    Button { showingFollows = true } label: { countLink(L("%@ フォロー", f)) }
                        .buttonStyle(.plain)
                }
                Button { showingFollowers = true } label: { countLink(L("フォロワー")) }
                    .buttonStyle(.plain)
                if let n = relayCount, n > 0 {
                    Button { showingRelays = true } label: {
                        HStack(spacing: 2) {
                            Image(systemName: "antenna.radiowaves.left.and.right")
                            Text("\(n)")
                            Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.secondary)
                        }
                        .font(.footnote)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L("リレー %@ 件", n))
                }
            }
            // every kind 0 field, one per row, selectable
            VStack(alignment: .leading, spacing: 4) {
                if !p.website.isEmpty, let u = URL(string: p.website.hasPrefix("http") ? p.website : "https://\(p.website)") {
                    fieldRow(icon: "link", label: nil) { Link(p.website, destination: u) }
                }
                if !p.lud16.isEmpty {
                    fieldRow(icon: "bolt.fill", label: nil) { Text(p.lud16).textSelection(.enabled) }
                }
                if let birthday = p.birthday {
                    let b = AppLanguage.birthday(birthday)
                    fieldRow(icon: "birthday.cake", label: nil) {
                        Text(p.birthdayToday ? L("%@（今日が誕生日！🎉）", b) : b)
                    }
                    .onTapGesture { if p.birthdayToday { celebrating = false; DispatchQueue.main.async { celebrating = true; DispatchQueue.main.asyncAfter(deadline: .now() + 6) { celebrating = false } } } }
                }
                ForEach(p.extra, id: \.key) { f in
                    fieldRow(icon: nil, label: f.key) {
                        if let u = URL(string: f.value), u.scheme == "https" || u.scheme == "http" {
                            Link(f.value, destination: u)
                        } else {
                            Text(f.value).textSelection(.enabled)
                        }
                    }
                }
            }
            .font(.footnote)
            if busy && model.engine.signerKind() == "remote" { SigningBanner().padding(.horizontal, -14) }
            if let e = error { Text(e).font(.caption).foregroundStyle(.red) }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
        .background(Color(.systemBackground))
        Divider()
    }

    private func countLink(_ title: String) -> some View {
        HStack(spacing: 2) {
            Text(title)
            Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.secondary)
        }
        .font(.footnote)
    }

    @ViewBuilder private func fieldRow<V: View>(icon: String?, label: String?, @ViewBuilder value: () -> V) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            if let icon { Image(systemName: icon).foregroundStyle(.secondary).frame(width: 16) }
            if let label { Text(label).foregroundStyle(.secondary).lineLimit(1) }
            value().lineLimit(3).foregroundStyle(.primary)
        }
    }

    private func toggleFollow(_ p: Profile) {
        busy = true
        error = nil
        do {
            _ = try model.engine.setFollowing(pubkey: p.pubkey, follow: !p.followedByMe)
            if model.engine.signerKind() == "remote" { pendingFollow = !p.followedByMe }
        } catch { self.error = error.message }
        busy = false
        reload()
    }

    /// Saves a petname as one kind 3 (waits for a remote signer off the main thread).
    private func savePetname(_ pk: String, _ name: String) {
        busy = true
        error = nil
        let engine = model.engine
        Task.detached {
            do {
                _ = try engine.setPetname(pubkey: pk, petname: name)
                await MainActor.run { busy = false; reload() }
            } catch {
                let refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != nil
                await MainActor.run {
                    busy = false
                    self.error = refused ? L("署名できませんでした: %@", error.message) : error.message
                }
            }
        }
    }

    private func shortNpub(_ s: String) -> String {
        s.count > 20 ? "\(s.prefix(12))…\(s.suffix(6))" : s
    }
}

struct BannerImage: View {
    let url: String
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale
    var body: some View {
        GeometryReader { g in
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
                    .frame(width: g.size.width, height: g.size.height).clipped()
            } else {
                Color(.secondarySystemBackground)
            }
        }
        .task(id: url) { image = await ImageLoader.shared.image(url, px: Int(400 * scale)) }
    }
}

