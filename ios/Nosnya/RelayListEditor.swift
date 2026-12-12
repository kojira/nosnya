import SwiftUI

/// Edit my relay list (NIP-65, kind 10002): each relay is used for reading
/// (where others' posts and replies to me are fetched), writing (where my
/// posts go), or both.
struct RelayListEditor: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var relays: [MyRelay] = []
    @State private var loaded = false
    @State private var hadList = false
    @State private var newURL = ""
    @State private var error: String?
    @State private var saving = false
    @State private var saved = false
    @State private var original: [MyRelay] = []
    @State private var editMode: EditMode = .inactive

    private var readOnly: Bool { model.engine.myPubkey() == nil || model.engine.signerKind() == "readonly" }
    private var changed: Bool { relays != original }

    var body: some View {
        List {
            Section {
                if relays.isEmpty && loaded {
                    Text(hadList ? L("リレーがありません") : L("まだリレーリストがありません。足すと、ここに並びます。")).font(.footnote).foregroundStyle(.secondary)
                }
                ForEach($relays, id: \.url) { $r in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(display(r.url)).font(.body).lineLimit(1).truncationMode(.middle)
                        HStack(spacing: 8) {
                            chip(L("読む"), systemImage: "arrow.down.circle", on: $r.read)
                            chip(L("書く"), systemImage: "arrow.up.circle", on: $r.write)
                            Spacer()
                            if !r.read && !r.write {
                                Text("使わない").font(.caption2).foregroundStyle(.orange)
                            }
                        }
                    }
                    .padding(.vertical, 2)
                }
                .onDelete { relays.remove(atOffsets: $0) }
                .onMove { relays.move(fromOffsets: $0, toOffset: $1) }
                .disabled(readOnly)
            } header: {
                Text("あなたのリレー（NIP-65）")
            } footer: {
                Text("読む：ほかの人があなたへの返信やリアクションを探しに来るリレー。書く：あなたの投稿を送るリレー。両方にもできます。左にスワイプで消せます。")
            }
            if !readOnly {
                Section("リレーを足す") {
                    HStack {
                        TextField("wss://relay.example.com", text: $newURL)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                            .onSubmit(add)
                        Button("足す", action: add).disabled(newURL.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                    let suggestions = Self.suggested.filter { s in !relays.contains { $0.url == s } }
                    if !suggestions.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack {
                                ForEach(suggestions, id: \.self) { s in
                                    Button(display(s)) { relays.append(MyRelay(url: s, read: true, write: true)) }
                                        .buttonStyle(.bordered).font(.caption)
                                }
                            }
                        }
                    }
                }
            }
            if let error { Section { Text(error).foregroundStyle(.red).font(.footnote) } }
            if model.engine.clusterInfo().enabled {
                Section {
                    Label("いまはクラスタを使っているので、送受信にはクラスタのリレーを使います。このリストは、ほかの人があなたの投稿を探すときに使われます。", systemImage: "info.circle")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
        }
        .environment(\.editMode, $editMode)
        .navigationTitle("リレーの編集")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !readOnly {
                ToolbarItem(placement: .topBarLeading) {
                    Button(editMode == .active ? L("完了") : L("並べ替え")) { withAnimation { editMode = editMode == .active ? .inactive : .active } }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if saving { ProgressView() } else { Button("保存", action: save).bold().disabled(!changed) }
                }
            }
        }
        .alert("保存しました", isPresented: $saved) { Button("OK") {} } message: { Text("新しいリレーリストを、前と今のリレーの両方に送りました。") }
        .onAppear {
            model.engine.fetchMyRelayList()
            load()
            // the newest list may still be on its way
            Task { try? await Task.sleep(for: .seconds(2)); if !changed { load() }
            }
        }
    }

    private func chip(_ title: String, systemImage: String, on: Binding<Bool>) -> some View {
        Button { on.wrappedValue.toggle() } label: {
            Label(title, systemImage: on.wrappedValue ? systemImage.replacingOccurrences(of: ".circle", with: ".circle.fill") : systemImage)
                .font(.caption.bold())
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background(Capsule().fill(on.wrappedValue ? Theme.accent.opacity(0.2) : Color(.tertiarySystemFill)))
                .foregroundStyle(on.wrappedValue ? Theme.accent : .secondary)
        }
        .buttonStyle(.plain)
        .accessibilityValue(on.wrappedValue ? L("オン") : L("オフ"))
    }

    private func display(_ u: String) -> String {
        u.replacingOccurrences(of: "wss://", with: "").replacingOccurrences(of: "ws://", with: "ws://").trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    private func load() {
        let l = model.engine.myRelayList()
        hadList = l != nil
        relays = l ?? []
        original = relays
        loaded = true
    }

    private func add() {
        error = nil
        guard let u = model.engine.normalizeRelay(url: newURL) else { error = L("リレーの URL が正しくありません"); return }
        if relays.contains(where: { $0.url == u }) { error = L("もう入っています"); return }
        relays.append(MyRelay(url: u, read: true, write: true))
        newURL = ""
    }

    private func save() {
        error = nil
        saving = true
        let list = relays.filter { $0.read || $0.write }
        let engine = model.engine
        Task {
            do {
                try await Task.detached { try engine.saveMyRelayList(relays: list) }.value
                relays = list
                original = list
                saved = true
            } catch {
                self.error = error.message
            }
            saving = false
        }
    }

    static let suggested = ["wss://yabu.me/", "wss://r.kojira.io/", "wss://relay-jp.nostr.wirednet.jp/", "wss://nos.lol/", "wss://relay.damus.io/"]
}
