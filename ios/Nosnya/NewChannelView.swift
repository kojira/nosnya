import PhotosUI
import SwiftUI

/// Create a public chat channel (NIP-28). The chosen category is labelled
/// (NIP-32) so it shows under 見つける, and the channel is joined.
struct NewChannelView: View {
    let onCreated: (String, String) -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var about = ""
    @State private var category = ""
    @StateObject private var icon = AttachmentTray()
    @State private var picked: PhotosPickerItem?
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 14) {
                        // read on the main actor; the picker's label closure is not isolated
                        let last = icon.items.last.map { (preview: $0.preview, busy: $0.uploading) }
                        PhotosPicker(selection: $picked, matching: .images, photoLibrary: .shared()) {
                            ZStack {
                                if let a = last {
                                    Image(uiImage: a.preview).resizable().scaledToFill()
                                    if a.busy { ProgressView() }
                                } else {
                                    Theme.accent.opacity(0.15)
                                    Image(systemName: "photo.badge.plus").foregroundStyle(Theme.accent)
                                }
                            }
                            .frame(width: 64, height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: 16))
                        }
                        TextField("チャンネル名", text: $name)
                            .font(.headline)
                    }
                    TextField("説明（なくてもよい）", text: $about, axis: .vertical).lineLimit(2...5)
                }
                Section {
                    Picker("カテゴリ", selection: $category) {
                        Text("選ばない").tag("")
                        ForEach(model.engine.categoriesList(), id: \.self) { Text($0).tag($0) }
                    }
                } footer: {
                    Text("カテゴリを選ぶと「見つける」に並びます。どのチャンネルも「新着」と検索には出ます。")
                }
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
            }
            .navigationTitle("チャンネルを作る")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else {
                        Button("作る", action: create)
                            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || icon.items.contains { $0.url == nil && $0.error == nil })
                    }
                }
            }
            .onChange(of: picked) { _, item in
                guard let item else { return }
                icon.clear()
                Task { await icon.add(item, engine: model.engine, settings: settings) }
            }
        }
    }

    private func create() {
        busy = true
        error = nil
        let (n, a, p, c) = (name, about, icon.urls.last ?? "", category.isEmpty ? nil : category)
        let engine = model.engine
        Task.detached {
            do {
                let id = try engine.createChannel(name: n, about: a, picture: p, category: c)
                await MainActor.run { busy = false; dismiss(); onCreated(id, n) }
            } catch {
                await MainActor.run { busy = false; self.error = error.message }
            }
        }
    }
}
