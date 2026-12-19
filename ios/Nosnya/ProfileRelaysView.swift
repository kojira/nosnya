import SwiftUI

/// Someone's relays (their NIP-65 list), with whether each is in my list and
/// connected. Relays can be added to or removed from my list one at a time,
/// after a confirmation.
struct ProfileRelaysView: View {
    let pubkey: String
    let isMe: Bool
    @EnvironmentObject var model: AppModel
    @State private var relays: [ProfileRelay] = []
    @State private var confirm: ProfileRelay?
    @State private var working: String?
    @State private var error: String?

    private var canEdit: Bool { !isMe && model.engine.myPubkey() != nil && model.engine.signerKind() != "readonly" }

    var body: some View {
        List {
            Section {
                ForEach(relays, id: \.url) { r in row(r) }
            } footer: {
                if canEdit {
                    Text("＋で自分のリレーに足し、−で外します。足すときは、この人の読む・書くをそのまま使います。")
                }
            }
            if let error { Section { Text(error).foregroundStyle(.red).font(.footnote) } }
        }
        .navigationTitle("リレー")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if isMe {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink { RelayListEditor() } label: { Image(systemName: "slider.horizontal.3") }
                        .accessibilityLabel("リレーを編集")
                }
            }
        }
        .confirmationDialog(confirmTitle, isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } }), titleVisibility: .visible, presenting: confirm) { r in
            if r.inMine {
                Button("外す", role: .destructive) { change(r) }
            } else {
                Button("追加") { change(r) }
            }
            Button("キャンセル", role: .cancel) {}
        } message: { r in
            Text(r.inMine ? L("自分のリレーリストから外して、新しいリストを送ります。") : L("自分のリレーリストに足して、新しいリストを送ります。（%@）", rwText(r.read, r.write)))
        }
        .onAppear {
            model.engine.fetchMyRelayList()
            load()
        }
        .onChange(of: model.tick) { _, _ in load() }
    }

    private var confirmTitle: String {
        guard let r = confirm else { return "" }
        return r.inMine ? L("%@ を外しますか？", display(r.url)) : L("%@ を追加しますか？", display(r.url))
    }

    @ViewBuilder private func row(_ r: ProfileRelay) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "circle.fill")
                .font(.system(size: 8))
                .foregroundStyle(r.connected ? .green : Color(.tertiaryLabel))
                .accessibilityLabel(r.connected ? L("接続中") : L("未接続"))
            VStack(alignment: .leading, spacing: 4) {
                Text(display(r.url)).font(.body).lineLimit(1).truncationMode(.middle)
                HStack(spacing: 8) {
                    rw(r.read, r.write)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(L("この人: %@", rwText(r.read, r.write)))
                    if r.inMine {
                        Label { Text("自分のリストにあり") } icon: { Image(systemName: "checkmark.circle.fill") }
                            .font(.caption2).foregroundStyle(Theme.accent)
                            .labelStyle(.iconOnly)
                            .accessibilityLabel(L("自分: %@", rwText(r.myRead, r.myWrite)))
                        if !isMe { rw(r.myRead, r.myWrite).foregroundStyle(Theme.accent).accessibilityHidden(true) }
                    }
                }
            }
            Spacer()
            if canEdit {
                if working == r.url {
                    ProgressView()
                } else {
                    Button { confirm = r } label: {
                        Image(systemName: r.inMine ? "minus.circle" : "plus.circle.fill")
                            .font(.title2)
                            .foregroundStyle(r.inMine ? Color.red : Theme.accent)
                    }
                    .buttonStyle(.borderless)
                    .disabled(working != nil)
                    .accessibilityLabel(r.inMine ? L("自分のリレーから外す") : L("自分のリレーに追加"))
                }
            }
        }
        .padding(.vertical, 2)
    }

    private func rw(_ read: Bool, _ write: Bool) -> some View {
        HStack(spacing: 2) {
            Image(systemName: read ? "arrow.down.circle.fill" : "arrow.down.circle").opacity(read ? 1 : 0.3)
            Image(systemName: write ? "arrow.up.circle.fill" : "arrow.up.circle").opacity(write ? 1 : 0.3)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
    }

    private func rwText(_ read: Bool, _ write: Bool) -> String {
        switch (read, write) {
        case (true, true): return L("読む・書く")
        case (true, false): return L("読む")
        case (false, true): return L("書く")
        default: return L("使わない")
        }
    }

    private func display(_ u: String) -> String {
        u.replacingOccurrences(of: "wss://", with: "").trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    private func load() {
        let l = model.engine.profileRelays(pubkey: pubkey) ?? []
        if l != relays { relays = l }
    }

    private func change(_ r: ProfileRelay) {
        error = nil
        working = r.url
        let engine = model.engine
        Task {
            do {
                if r.inMine {
                    try await Task.detached { try engine.removeMyRelay(url: r.url) }.value
                } else {
                    try await Task.detached { try engine.addMyRelay(url: r.url, read: r.read, write: r.write) }.value
                }
            } catch {
                self.error = error.message
            }
            working = nil
            load()
        }
    }
}
