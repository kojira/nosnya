import PhotosUI
import SwiftUI

/// Edit our kind 0. Fields not shown here (pronouns etc.) are kept as they are.
/// Takes the engine instead of observing AppModel: every model tick would
/// rebuild this form and reset an open photo picker.
struct ProfileEditView: View {
    let engine: Engine
    var onSaved: () -> Void = {}
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var p = EditableProfile(name: "", displayName: "", about: "", picture: "", banner: "", website: "", nip05: "", lud16: "", birthYear: 0, birthMonth: 0, birthDay: 0)
    @State private var loaded = false
    @State private var busy = false
    @State private var error: String?
    @StateObject private var iconTray = AttachmentTray()
    @StateObject private var bannerTray = AttachmentTray()
    @State private var iconPick: PhotosPickerItem?
    @State private var bannerPick: PhotosPickerItem?
    @State private var choosingIcon = false
    @State private var choosingBanner = false

    private var uploading: Bool {
        (iconTray.items + bannerTray.items).contains { $0.url == nil && $0.error == nil }
    }

    var body: some View {
        NavigationStack {
            Form {
                // a remote signer: approve here, or see why it was not signed (the screen stays open)
                if (busy && engine.signerKind() == "remote") || error != nil {
                    Section {
                        if busy && engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
                        if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                    }
                }
                if !loaded {
                    HStack { ProgressView(); Text("いまのプロフィールを読み込み中").font(.footnote).foregroundStyle(.secondary) }
                } else {
                    Section {
                        let bannerPreview = bannerTray.items.last?.preview
                        let iconPreview = iconTray.items.last?.preview
                        ZStack(alignment: .bottomLeading) {
                            Button { choosingBanner = true } label: {
                                Group {
                                    if let preview = bannerPreview {
                                        Image(uiImage: preview).resizable().scaledToFill()
                                    } else if !p.banner.isEmpty {
                                        RemoteImage(url: p.banner, size: 400) { Color(.tertiarySystemFill) }
                                    } else {
                                        Color(.tertiarySystemFill).overlay(Label("バナー", systemImage: "photo").font(.footnote).foregroundStyle(.secondary))
                                    }
                                }
                                .frame(height: 110).frame(maxWidth: .infinity).clipped()
                            }
                            .buttonStyle(.plain)
                            Button { choosingIcon = true } label: {
                                Group {
                                    if let preview = iconPreview {
                                        Image(uiImage: preview).resizable().scaledToFill()
                                    } else {
                                        RemoteImage(url: p.picture.isEmpty ? nil : p.picture, size: 72) {
                                            Color(.secondarySystemFill).overlay(Image(systemName: "person.crop.circle.badge.plus").foregroundStyle(Theme.accent))
                                        }
                                    }
                                }
                                .frame(width: 72, height: 72).clipShape(Circle())
                                .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 3))
                            }
                            .buttonStyle(.plain)
                            .offset(x: 16, y: 36)
                        }
                        .padding(.bottom, 44)
                        .listRowInsets(EdgeInsets())
                        if uploading { HStack { ProgressView(); Text("画像をアップロード中").font(.footnote).foregroundStyle(.secondary) } }
                    }
                    Section("名前") {
                        TextField("表示名", text: $p.displayName)
                        TextField("ユーザー名（name）", text: $p.name).textInputAutocapitalization(.never).autocorrectionDisabled()
                    }
                    Section("自己紹介") {
                        TextField("自己紹介", text: $p.about, axis: .vertical).lineLimit(3...12)
                    }
                    Section("リンク") {
                        TextField("ウェブサイト", text: $p.website).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        TextField("NIP-05（name@example.com）", text: $p.nip05).keyboardType(.emailAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
                        TextField("ライトニング（lud16）", text: $p.lud16).keyboardType(.emailAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
                    }
                    Section {
                        Picker("月", selection: $p.birthMonth) {
                            Text("なし").tag(UInt32(0))
                            ForEach(1...12, id: \.self) { Text(L("%@月", $0)).tag(UInt32($0)) }
                        }
                        if p.birthMonth > 0 {
                            Picker("日", selection: $p.birthDay) {
                                Text("なし").tag(UInt32(0))
                                ForEach(1...31, id: \.self) { Text(L("%@日", $0)).tag(UInt32($0)) }
                            }
                            TextField("年（なくてもよい）", value: $p.birthYear, format: .number.grouping(.never)).keyboardType(.numberPad)
                        }
                    } header: {
                        Text("誕生日")
                    } footer: {
                        Text("月と日を入れると、その日にプロフィールに猫が出ます。")
                    }
                }
            }
            .navigationTitle("プロフィールを編集")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button("保存", action: save).disabled(!loaded || uploading) }
                }
            }
            .photosPicker(isPresented: $choosingIcon, selection: $iconPick, matching: .images, photoLibrary: .shared())
            .photosPicker(isPresented: $choosingBanner, selection: $bannerPick, matching: .images, photoLibrary: .shared())
            .task {
                let engine = engine
                let r = await Task.detached { Result { try engine.myProfileFields() } }.value
                switch r {
                case .success(let v): p = v
                case .failure(let e): error = e.message
                }
                loaded = true
            }
            .onChange(of: iconPick) { _, item in
                guard let item else { return }
                iconTray.clear()
                iconTray.add([item], engine: engine, settings: settings)
            }
            .onChange(of: bannerPick) { _, item in
                guard let item else { return }
                bannerTray.clear()
                bannerTray.add([item], engine: engine, settings: settings)
            }
        }
    }

    private func save() {
        var q = p
        if let u = iconTray.urls.last { q.picture = u }
        if let u = bannerTray.urls.last { q.banner = u }
        if q.birthMonth == 0 || q.birthDay == 0 { q.birthMonth = 0; q.birthDay = 0; q.birthYear = 0 }
        busy = true
        error = nil
        let engine = engine
        Task.detached {
            do {
                _ = try engine.updateProfile(p: q)
                await MainActor.run { busy = false; onSaved(); dismiss() }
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
