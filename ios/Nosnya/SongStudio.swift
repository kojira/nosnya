import SwiftUI

struct SongStudio: View {
    @EnvironmentObject private var model: AppModel
    @State private var section = 0
    @State private var songs: [[StudioVersion]] = []
    @State private var open: Set<String> = []
    @State private var drafts: [StudioDraft] = []
    @State private var edit: StudioDraft?
    @State private var error = false
    private var owner: String { model.engine.myPubkey() ?? "" }
    var body: some View {
        List {
            Picker("作曲", selection: $section) {
                Text("新着").tag(0); Text("コラボ").tag(1); Text("自分").tag(2)
            }.pickerStyle(.segmented)
            if section == 2 {
                Section("下書き") {
                    ForEach(drafts) { draft in
                        Button(draft.score.title.isEmpty ? L("無題") : draft.score.title) { edit = draft }
                            .swipeActions {
                                Button("削除", role: .destructive) {
                                    deleteDraft(draft)
                                }
                            }
                    }
                }
            }
            Section("公開曲") {
                ForEach(songs.indices, id: \.self) { i in
                    let history = songs[i]
                    if let song = history.last, section == 0 || (section == 1 ? open.contains(song.id) : song.owner == owner) {
                        NavigationLink { StudioDetail(id: song.id) } label: {
                            VStack(alignment: .leading) {
                                Text(song.title).font(.headline)
                                Text(song.author).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            if error { Text("削除できませんでした") }
        }
        .navigationTitle("作曲").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button { edit = StudioDraft(score: StudioScore()) } label: { Image(systemName: "plus") }
                .disabled(owner.isEmpty).accessibilityLabel("新しい曲")
        }
        .task(id: owner) { await refresh() }
        .refreshable { await refresh() }
        .sheet(item: $edit, onDismiss: { drafts = StudioDraft.load(owner) }) { draft in
            NavigationStack { StudioEditor(owner: owner, draft: draft) }
        }
    }
    private func deleteDraft(_ draft: StudioDraft) {
        do { try draft.remove(owner); drafts.removeAll { $0.id == draft.id } }
        catch { self.error = true }
    }
    private func refresh() async {
        let engine = model.engine
        drafts = StudioDraft.load(owner)
        engine.requestScores()
        for delay in [0, 2] {
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled else { return }
            let result = await Task.detached {
                let histories = engine.scoreIds().map { engine.scoreHistory(id: $0) }.filter { !$0.isEmpty }
                var ids = Set<String>()
                for history in histories {
                    if let root = history.first, let song = history.last, root.allowed, song.count < 4,
                       engine.scoreOpen(owner: root.owner, identifier: root.identifier) { ids.insert(song.id) }
                }
                return (histories, ids)
            }.value
            guard !Task.isCancelled else { return }
            songs = result.0; open = result.1
        }
    }
}

struct StudioDetail: View {
    let id: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @State private var history: [StudioVersion] = []
    @State private var edit: StudioDraft?
    @State private var join = false
    @State private var failed = false
    @State private var token = UUID().uuidString
    @ObservedObject private var player = SongPlayer.shared
    private var owner: String { model.engine.myPubkey() ?? "" }
    var body: some View {
        List {
            if let song = history.last {
                Section(song.title) {
                    if join, !owner.isEmpty { Button("コラボに参加") { begin(true) } }
                    if song.owner == owner { Button("公開曲を編集") { begin(false) } }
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
                    if failed { Text("送信できませんでした") }
                }
                Section("コラボ履歴") {
                    ForEach(history.indices, id: \.self) { i in
                        let v = history[i]
                        let start = i == 0 ? 1 : history[i - 1].count + 1
                        Button { play(v) } label: {
                            HStack {
                                Image(systemName: player.owner == token + v.id ? "stop.circle" : "play.circle")
                                VStack(alignment: .leading) {
                                    Text(v.title)
                                    Text(L("%@ · トラック %@〜%@", v.author, start, v.count)).font(.caption)
                                }
                            }
                        }
                    }
                }
            } else { Text("この曲は編集できません") }
        }
        .navigationTitle("作曲").navigationBarTitleDisplayMode(.inline)
        .task(id: id) {
            history = model.engine.scoreHistory(id: id)
            guard let root = history.first, root.allowed, let last = history.last, last.count < 4 else { return }
            model.engine.openSong(token: token, pubkey: root.owner, identifier: root.identifier, relays: [])
            refreshPermission()
        }
        .onChange(of: model.tick) { _, _ in refreshPermission() }
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onDisappear { stop(); model.engine.closeSong(token: token) }
        .sheet(item: $edit) { draft in NavigationStack { StudioEditor(owner: owner, draft: draft) } }
    }
    private func refreshPermission() {
        guard let root = history.first, root.allowed, let last = history.last, last.count < 4 else { join = false; return }
        join = model.engine.scoreOpen(owner: root.owner, identifier: root.identifier)
    }
    private func stop() { if player.owner?.hasPrefix(token) == true { player.stop() } }
    private func play(_ version: StudioVersion) {
        if player.owner == token + version.id { stop(); return }
        guard let audio = auditionScore(score: version.score) else { return }
        do { try player.play(audio, token: token + version.id) }
        catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
    }
    private func begin(_ fork: Bool) {
        stop()
        if let score = StudioScore.open(history, fork: fork) { edit = StudioDraft(score: score) }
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
