import SwiftUI

/// NIP-36 content warnings: the send button (long press offers sending with a
/// warning), the sheet for the reason, and the cover over posts that carry one.

/// Round send button of the composers. A tap sends; a long press opens a menu
/// to send with a content warning (no extra button next to the text field).
struct SendButton: View {
    let disabled: Bool
    let send: () -> Void
    /// called with the reason ("" = none) once the user confirms the warning
    let sendWarned: (String) -> Void
    @State private var asking = false

    var body: some View {
        Menu {
            Button { asking = true } label: { Label("注意書きをつけて送る", systemImage: "exclamationmark.triangle") }
        } label: {
            Image(systemName: "arrow.up").font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
                .frame(width: 38, height: 38).background(Circle().fill(Theme.accent))
        } primaryAction: {
            send()
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .disabled(disabled)
        .accessibilityLabel("送信")
        .accessibilityHint("長押しで注意書きをつけて送る")
        .accessibilityAction(named: Text("注意書きをつけて送る")) { asking = true }
        .sheet(isPresented: $asking) {
            ContentWarningSheet { reason in asking = false; sendWarned(reason) }
                .presentationDetents([.medium])
        }
    }
}

/// Asks for the reason of a content warning (may stay empty) before sending.
struct ContentWarningSheet: View {
    let confirm: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var reason = ""
    @FocusState private var focused: Bool
    private static let suggestions = [L("ネタバレ"), L("センシティブ"), "NSFW"]

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("理由（なくてもよい）", text: $reason).focused($focused)
                    HStack(spacing: 8) {
                        ForEach(Self.suggestions, id: \.self) { s in
                            Button(s) { reason = s }
                                .buttonStyle(.bordered).tint(reason == s ? Theme.accent : .secondary)
                        }
                    }
                } footer: {
                    Text("見る人には、理由と「タップで表示」だけが出て、本文や画像は隠れます。")
                }
            }
            .navigationTitle("注意書き").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("キャンセル") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("送信") { confirm(reason.trimmingCharacters(in: .whitespacesAndNewlines)) }.bold()
                }
            }
            .onAppear { focused = true }
        }
    }
}

/// Posts opened from behind a warning in this session (by event id).
@MainActor
final class RevealedWarnings: ObservableObject {
    static let shared = RevealedWarnings()
    @Published private(set) var ids: Set<String> = []
    func reveal(_ id: String) { ids.insert(id) }
}

/// Covers the body of a post with a NIP-36 content warning until tapped
/// (stays open for this session). Nothing is covered when `reason` is nil
/// or the user chose to show such posts.
struct ContentWarningCover<Content: View>: View {
    let id: String
    let reason: String?
    var inset: CGFloat = 0
    @ViewBuilder let content: () -> Content
    @ObservedObject private var settings = Settings.shared
    @ObservedObject private var revealed = RevealedWarnings.shared

    var body: some View {
        if let reason, !settings.showContentWarnings, !revealed.ids.contains(id) {
            let title = reason.isEmpty ? L("注意書きのある投稿") : L("注意：%@", reason)
            Button { withAnimation { revealed.reveal(id) } } label: {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle")
                    Text(title).lineLimit(2).multilineTextAlignment(.leading)
                    Spacer(minLength: 4)
                    Text("タップで表示").foregroundStyle(.tertiary)
                }
                .font(.footnote).foregroundStyle(.secondary)
                .padding(.horizontal, 10).padding(.vertical, 8)
                .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 10).fill(Color(.tertiarySystemFill)))
                .padding(.leading, inset)
                .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(Text(title))
            .accessibilityHint(Text("タップで表示"))
        } else {
            content()
        }
    }
}
