import SwiftUI

struct StudioDetail: View {
    let id: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @State private var history: [StudioVersion] = []
    @State private var edit: StudioDraft?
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
    var body: some View {
        List {
            if let song = history.last, let shown = selected {
                Section {
                    SongDetailPanel(version: shown, origin: history.count > 1 && shown.id != history.first?.id ? history.first : nil, token: token)
                    WorkReactions(id: song.id, author: song.owner)
                }
                Section {
                    if !scenes.isEmpty { MixPlayback(scenes: scenes, song: id) }
                    if join, !owner.isEmpty {
                        Button("この曲に絵を描く") { stop(); newDrawing = true }
                        if !song.detached { Button("コラボに参加") { begin(true) } }
                    }
                    if song.owner == owner, !song.detached { Button("公開曲を編集") { begin(false) } }
                    if model.engine.signerKind() != "readonly", !owner.isEmpty {
                        Menu("公開版を共有") {
                            Button("タイムラインに投稿") { share(song.address, nil) }
                            Menu("チャットに投稿") {
                                ForEach(model.engine.joinedChannels(), id: \.id) { ch in
                                    Button(ch.name) { share(song.address, ch.id) }
                                }
                            }
                        }
                    }
                    if song.detached { Text("元の曲が見つからないため、この曲のトラックだけを再生します").font(.caption).foregroundStyle(.secondary) }
                    if failed { Text("送信できませんでした") }
                }
                Section("コラボ履歴") {
                    ForEach(history.indices, id: \.self) { i in
                        historyRow(history[i], first: i == 0 ? 1 : history[i - 1].count + 1, chosen: history[i].id == shown.id)
                    }
                }
            } else { Text("この曲は編集できません") }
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
        .onChange(of: model.tick) { _, _ in version = model.engine.creativeVersion() }
        .task(id: version) {
            history = model.engine.scoreHistory(id: id)
            scenes = model.engine.scoreScenes(id: id)
            refreshPermission()
        }
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onDisappear { stop(); model.engine.closeSong(token: token) }
        .fullScreenCover(item: $edit) { draft in NavigationStack { StudioEditor(owner: owner, draft: draft) } }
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
                    AuthorName(name: v.author, pubkey: v.owner, tightTapArea: true) { Text(v.author) }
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
    private func begin(_ fork: Bool) {
        stop()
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
            if let channel { _ = try model.engine.postMessage(channelId: channel, content: text, replyTo: nil) }
            else { _ = try model.engine.postNote(content: text, replyTo: nil) }
            model.toast = L("送信しました")
        } catch { failed = true }
    }
}
