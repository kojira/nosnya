import SwiftUI

struct StudioDetail: View {
    let id: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @State private var history: [StudioVersion] = []
    @State private var edit: StudioDraft?
    @State private var lyricsFirst = false
    @State private var join = false
    @State private var scenes: [SongScene] = []
    @State private var newDrawing = false
    @State private var route: NewDrawingRoute?
    @State private var version: UInt64 = 0
    @State private var failed = false
    @State private var token = UUID().uuidString
    @ObservedObject private var player = SongPlayer.shared
    private var owner: String { model.engine.myPubkey() ?? "" }
    @State private var chosen: String?
    @EnvironmentObject private var settings: Settings
    private var selected: StudioVersion? { history.first { $0.id == chosen } ?? history.last }
    @State private var showHistory = false
    @State private var showScenes = false
    @Environment(\.openProfile) private var openProfile
    var body: some View {
        Group {
            if let song = history.last, let shown = selected {
                VStack(alignment: .leading, spacing: 8) {
                    SongDetailPanel(version: shown, origin: history.count > 1 && shown.id != history.first?.id ? history.first : nil, token: token,
                                    note: song.detached ? L("元の曲が見つからないため、この曲のトラックだけを再生します") : nil)
                    actions(song)
                    if failed { Text("送信できませんでした").font(.caption).foregroundStyle(.red) }
                }
                .padding(.horizontal, 16).padding(.vertical, 8)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .sheet(isPresented: $showHistory) { historySheet(shown) }
                .sheet(isPresented: $showScenes) {
                    NavigationStack {
                        ScrollView { MixPlayback(scenes: scenes, song: id).padding() }
                            .navigationTitle(L("シーン")).navigationBarTitleDisplayMode(.inline)
                            .toolbar { Button("完了") { showScenes = false } }
                    }
                }
            } else { Text("この曲は編集できません").frame(maxWidth: .infinity, maxHeight: .infinity) }
        }
        .navigationTitle(history.last?.title ?? L("作曲")).navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                Text(history.last?.title ?? L("作曲")).font(.headline).lineLimit(1).truncationMode(.tail)
            }
        }
        .task(id: id) {
            model.engine.requestMixSources(ids: [id])
            history = model.engine.scoreHistory(id: id)
            guard let root = history.first, root.allowed else { return }
            model.engine.openSong(token: token, pubkey: root.owner, identifier: root.identifier, relays: [])
            refreshPermission()
        }
        .sheet(isPresented: $newDrawing) {
            NewDrawingSheet { item in newDrawing = false; route = item }
        }
        .navigationDestination(item: $route) { r in
            DrawEditor(doc: DrawDocument(pixelGrid: r.pixel ? r.grid : nil).withSong(id)).id(r.id)
        }
        .onCoreChange { version = model.engine.creativeVersion() }
        .task(id: version) {
            history = model.engine.scoreHistory(id: id)
            scenes = model.engine.scoreScenes(id: id)
            refreshPermission()
        }
        .showsPosts([history.first, selected, history.last].compactMap { $0?.id })
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onAppear { MemLog.shared.mark("song") }
        .onDisappear { stop(); model.engine.closeSong(token: token) }
        .fullScreenCover(item: $edit) { draft in NavigationStack { StudioEditor(owner: owner, draft: draft, startWithLyrics: lyricsFirst) } }
    }
    /// Icon buttons for what can be done with the song, then its reactions.
    private func actions(_ song: StudioVersion) -> some View {
        HStack(spacing: 0) {
            if join, !owner.isEmpty {
                icon("paintbrush.pointed", L("この曲に絵を描く")) { stop(); newDrawing = true }
                if !song.detached { icon("person.2.badge.plus", L("コラボに参加")) { begin(true) } }
                if !song.detached, song.owner != owner { icon("text.bubble", L("歌詞を付ける")) { begin(true, lyrics: true) } }
            }
            if song.owner == owner, !song.detached { icon("pencil", L("公開曲を編集")) { begin(false) } }
            if model.engine.signerKind() != "readonly", !owner.isEmpty {
                Menu {
                    Button("タイムラインに投稿") { share(song.address, nil) }
                    Menu("チャットに投稿") {
                        ForEach(model.engine.joinedChannels(), id: \.id) { ch in
                            Button(ch.name) { share(song.address, ch.id) }
                        }
                    }
                } label: { iconLabel("square.and.arrow.up") }
                .accessibilityLabel(L("公開曲を共有"))
            }
            if !scenes.isEmpty { icon("photo.on.rectangle", L("シーン")) { stop(); showScenes = true } }
            icon("clock.arrow.circlepath", L("コラボ履歴")) { showHistory = true }
            WorkReactions(id: song.id, author: song.owner, scrolls: true).padding(.leading, 4)
        }
    }
    private func icon(_ symbol: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { iconLabel(symbol) }.buttonStyle(.plain).accessibilityLabel(label)
    }
    private func iconLabel(_ symbol: String) -> some View {
        Image(systemName: symbol).font(.system(size: 18, weight: .medium)).foregroundStyle(Theme.accent)
            .frame(width: 44, height: 44).contentShape(Rectangle())
    }
    /// The collab history; a row chooses the version shown on the screen behind.
    private func historySheet(_ shown: StudioVersion) -> some View {
        NavigationStack {
            List {
                ForEach(history.indices, id: \.self) { i in
                    historyRow(history[i], first: i == 0 ? 1 : history[i - 1].count + 1, chosen: history[i].id == shown.id)
                }
            }
            .navigationTitle(L("コラボ履歴")).navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("完了") { showHistory = false } }
        }
        .presentationDetents([.medium, .large])
    }
    private func refreshPermission() {
        guard let root = history.first, root.allowed else { join = false; return }
        join = model.engine.scoreOpen(owner: root.owner, identifier: root.identifier)
    }
    private func stop() { if player.owner?.hasPrefix(token) == true { player.stop() } }
    /// A version of the collab history; the row chooses it for the panel above
    /// (only the author's name opens the profile).
    private func historyRow(_ v: StudioVersion, first: UInt32, chosen isChosen: Bool) -> some View {
        HStack {
            Image(systemName: "checkmark").foregroundStyle(Theme.accent).opacity(isChosen ? 1 : 0)
            VStack(alignment: .leading, spacing: 2) {
                Text(v.title)
                HStack(spacing: 4) {
                    AuthorName(name: v.author, pubkey: v.owner, open: { pk in showHistory = false; openProfile(pk) }, tightTapArea: true) { Text(v.author) }
                    Text(L("· トラック %@〜%@", first, v.count))
                }.font(.caption)
                Text(TimeFormat.absolute(v.createdAt, settings: settings)).font(.caption2.monospacedDigit()).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .onTapGesture { chosen = v.id }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(isChosen ? [.isSelected, .isButton] : .isButton)
        .accessibilityAction(named: L("この版を選ぶ")) { chosen = v.id }
    }
    private func begin(_ fork: Bool, lyrics: Bool = false) {
        stop()
        lyricsFirst = lyrics
        // A fork is a new song: it starts without the original's scenes, which stay pinned to that version.
        guard var score = StudioScore.open(history, fork: fork) else {
            model.toast = L("この曲はスタジオで扱えない音や長さを含むため、編集できません")
            return
        }
        if !fork { score.scenes = scenes.filter(\.available).map { StudioScene(art: $0.art, bar: Int($0.bar)) } }
        edit = StudioDraft(score: score)
    }
    private func share(_ address: String, _ channel: String?) {
        let text = "nostr:" + address
        do {
            if let channel { _ = try model.engine.postMessage(channelId: channel, content: text, replyTo: nil, contentWarning: nil, protected: settings.alwaysProtect) }
            else { _ = try model.engine.postNote(content: text, replyTo: nil, contentWarning: nil, protected: settings.alwaysProtect) }
            model.toast = L("送信しました")
        } catch { failed = true }
    }
}
