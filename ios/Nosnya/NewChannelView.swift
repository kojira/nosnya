import PhotosUI
import SwiftUI

/// Create a public chat channel (NIP-28), or edit our own (`editing`: kind 41).
/// The chosen category is labelled (NIP-32) so it shows under 見つける; a new
/// channel is joined.
/// Takes the engine instead of observing AppModel: every model tick would
/// rebuild this form and reset an open photo picker.
struct NewChannelView: View {
    let engine: Engine
    /// the channel to edit (we created it); nil creates a new one
    let editing: ChannelDetail?
    let onCreated: (String, String) -> Void
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var about: String
    @State private var category: String
    @StateObject private var icon = AttachmentTray()
    @State private var picked: PhotosPickerItem?
    @State private var choosingIcon = false
    @State private var busy = false
    @State private var error: String?

    init(engine: Engine, editing: ChannelDetail? = nil, onCreated: @escaping (String, String) -> Void = { _, _ in }) {
        self.engine = engine
        self.editing = editing
        self.onCreated = onCreated
        // taken once when the screen opens; later updates of the channel do not overwrite the typing
        _name = State(initialValue: editing?.name ?? "")
        _about = State(initialValue: editing?.about ?? "")
        _category = State(initialValue: editing?.myCategory ?? "")
    }

    var body: some View {
        NavigationStack {
            Form {
                // a remote signer: approve here, or see why it was not signed (the screen stays open)
                if busy && engine.signerKind() == "remote" {
                    Section { SigningBanner().listRowInsets(EdgeInsets()) }
                }
                Section {
                    HStack(spacing: 14) {
                        let last = icon.items.last.map { (preview: $0.preview, busy: $0.uploading) }
                        let current = editing?.picture ?? ""
                        Button { choosingIcon = true } label: {
                            ZStack {
                                if let a = last {
                                    Image(uiImage: a.preview).resizable().scaledToFill()
                                    if a.busy { ProgressView() }
                                } else if !current.isEmpty {
                                    RemoteImage(url: current, size: 64) { Theme.accent.opacity(0.15) }
                                } else {
                                    Theme.accent.opacity(0.15)
                                    Image(systemName: "photo.badge.plus").foregroundStyle(Theme.accent)
                                }
                            }
                            .frame(width: 64, height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: 16))
                        }
                        .buttonStyle(.plain)
                        TextField("チャンネル名", text: $name)
                            .font(.headline)
                    }
                    TextField("説明（なくてもよい）", text: $about, axis: .vertical).lineLimit(2...5)
                }
                Section {
                    Picker("カテゴリ", selection: $category) {
                        Text("選ばない").tag("")
                        ForEach(engine.categoriesList(), id: \.self) { Text(L($0)).tag($0) }
                    }
                } footer: {
                    Text("カテゴリを選ぶと「見つける」に並びます。どのチャンネルも「新着」と検索には出ます。")
                }
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
            }
            .navigationTitle(editing == nil ? L("チャンネルを作る") : L("チャンネルを編集"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else {
                        Button(editing == nil ? L("作る") : L("保存"), action: save)
                            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || icon.items.contains { $0.url == nil && $0.error == nil })
                    }
                }
            }
            .photosPicker(isPresented: $choosingIcon, selection: $picked, matching: .images, photoLibrary: .shared())
            .onChange(of: picked) { _, item in
                guard let item else { return }
                icon.clear()
                icon.add([item], engine: engine, settings: settings)
            }
        }
    }

    private func save() {
        busy = true
        error = nil
        let p = icon.urls.last ?? editing?.picture ?? ""
        let (n, a, c) = (name, about, category.isEmpty ? nil : category)
        let edit = editing.map { (id: $0.id, category: $0.myCategory) }
        let engine = engine
        Task.detached {
            do {
                if let edit {
                    _ = try engine.updateChannel(channelId: edit.id, name: n, about: a, picture: p)
                    if c != edit.category { _ = try engine.setChannelCategory(channelId: edit.id, category: c) }
                    await MainActor.run { busy = false; dismiss() }
                } else {
                    let id = try engine.createChannel(name: n, about: a, picture: p, category: c)
                    await MainActor.run { busy = false; dismiss(); onCreated(id, n) }
                }
            } catch {
                // a remote signer refused or did not answer: say it was not signed
                let refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != nil
                await MainActor.run {
                    busy = false
                    self.error = refused ? L("署名できませんでした: %@", error.message) : error.message
                }
            }
        }
    }
}
