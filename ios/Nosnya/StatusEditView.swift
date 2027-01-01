import SwiftUI

/// Write, change or clear our NIP-38 general status. Like `ProfileEditView` it takes
/// the engine and a close action, and stays open until the status is signed.
struct StatusEditView: View {
    private enum Expiry: Hashable { case keep, never, halfHour, oneHour, fourHours, today }

    let engine: Engine
    let close: () -> Void
    @EnvironmentObject var settings: Settings
    /// as it was when the sheet opened; nil while it is read
    @State private var old: EditableStatus?
    @State private var text = ""
    @State private var expiry = Expiry.never
    @State private var busy = false
    @State private var error: String?
    @FocusState private var typing: Bool

    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        NavigationStack {
            Form {
                if (busy && engine.signerKind() == "remote") || error != nil {
                    Section {
                        if busy && engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
                        if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                    }
                }
                if let old {
                    Section {
                        TextField("ステータス", text: $text).focused($typing).submitLabel(.done)
                        Picker("いつ消すか", selection: $expiry) {
                            if let at = old.expires {
                                Text(L("そのまま（%@ まで）", TimeFormat.absolute(at, settings: settings))).tag(Expiry.keep)
                            }
                            Text("消さない").tag(Expiry.never)
                            Text("30 分").tag(Expiry.halfHour)
                            Text("1 時間").tag(Expiry.oneHour)
                            Text("4 時間").tag(Expiry.fourHours)
                            Text("今日いっぱい").tag(Expiry.today)
                        }
                    } footer: {
                        Text("公開され、だれでも見られます。")
                    }
                    .disabled(busy)
                    if !old.text.isEmpty {
                        Section {
                            Button("消す", role: .destructive) { save("", .never) }
                                .disabled(busy)
                                .accessibilityLabel("ステータスを消す")
                        }
                    }
                } else if error == nil {
                    ProgressView().frame(maxWidth: .infinity)
                }
            }
            .navigationTitle("ステータス")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる", action: close) }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button("保存") { save(text, chosen) }.disabled(old == nil || blank) }
                }
            }
            .task {
                let engine = engine
                switch await Task.detached(operation: { Result { try engine.myStatus() } }).value {
                case .success(let s):
                    text = s.text
                    expiry = s.expires == nil ? .never : .keep
                    old = s
                    typing = true
                case .failure(let e): error = e.message
                }
            }
            // another account: nothing typed for the one before stays
            .onCoreChange { if let old, engine.myPubkey() != old.pubkey { close() } }
        }
        .presentationDetents([.medium, .large])
    }

    private var chosen: StatusExpiry {
        switch expiry {
        case .keep: old?.expires.map { .keep(at: $0) } ?? .never
        case .never: .never
        case .halfHour: .halfHour
        case .oneHour: .oneHour
        case .fourHours: .fourHours
        case .today: .today
        }
    }

    private func save(_ text: String, _ expiry: StatusExpiry) {
        guard let old, !busy else { return }
        busy = true
        error = nil
        let engine = engine
        Task.detached {
            do {
                _ = try engine.saveStatus(pubkey: old.pubkey, text: text, expiry: expiry)
                await MainActor.run { busy = false; close() }
            } catch {
                // the remote signer's own error (it is kept, also after others): say it was not signed
                let refused = engine.signerKind() == "remote" && engine.signingStatus().lastError.map { NosnyaError.Msg($0).message } == error.message
                await MainActor.run {
                    busy = false
                    self.error = refused ? L("署名できませんでした: %@", error.message) : error.message
                }
            }
        }
    }
}
