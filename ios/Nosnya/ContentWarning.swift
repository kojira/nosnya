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
    @Binding var protected: Bool
    /// opens the poll composer; the menu offers it only when given (new posts on the home timeline)
    var pollAction: (() -> Void)? = nil
    @State private var asking = false

    var body: some View {
        Menu {
            Button { asking = true } label: { Label("注意書きをつけて送る", systemImage: "exclamationmark.triangle") }
                .disabled(disabled)
            ProtectedToggle(isOn: $protected)
            if let poll = pollAction {
                Button { poll() } label: { Label("投票を作る", systemImage: "chart.bar.doc.horizontal") }
            }
        } label: {
            Image(systemName: "arrow.up").font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
                .frame(width: 38, height: 38).background(Circle().fill(Theme.accent))
        } primaryAction: {
            if !disabled { send() }
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        // with a poll in the menu, an empty composer still opens it on a long press
        .opacity(disabled && pollAction != nil ? 0.5 : 1)
        .disabled(disabled && pollAction == nil)
        .accessibilityLabel("送信")
        .accessibilityHint(pollAction == nil ? "長押しで注意書きをつけて送る" : "長押しで注意書きをつけて送る、または投票を作る")
        .accessibilityAction(named: Text("注意書きをつけて送る")) { if !disabled { asking = true } }
        .accessibilityActions {
            Button("転載を防ぐ") { protected.toggle() }
            if let poll = pollAction { Button("投票を作る") { poll() } }
        }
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
                    Text("注意書きをつけた投稿は、送ったあとも本文や画像が隠れます。見る人には注意書きと理由だけが出て、「タップで表示」を押すと読めます。")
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
    func hide(_ id: String) { ids.remove(id) }
}

/// Covers the body of a post with a NIP-36 content warning until tapped
/// (stays open for this session). Nothing is covered when `reason` is nil
/// or the user chose to show such posts.
struct ContentWarningCover<Content: View>: View {
    let id: String
    let reason: String?
    var inset: CGFloat = 0
    /// drawn on the accent-coloured bubble of one's own message
    var onAccent = false
    @ViewBuilder let content: () -> Content
    @ObservedObject private var settings = Settings.shared
    @ObservedObject private var revealed = RevealedWarnings.shared

    var body: some View {
        if let reason, !settings.showContentWarnings, !revealed.ids.contains(id) {
            let title = reason.isEmpty ? L("注意書きのある投稿") : L("注意書き：%@", reason)
            Button { withAnimation { revealed.reveal(id) } } label: {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(onAccent ? .white : .orange)
                    Text(title).foregroundStyle(onAccent ? Color.white : Color.primary)
                        .lineLimit(3).multilineTextAlignment(.leading)
                    Spacer(minLength: 4)
                    Text("タップで表示").bold().foregroundStyle(onAccent ? Theme.accent : .white)
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(Capsule().fill(onAccent ? Color.white : Theme.accent))
                        .fixedSize()
                }
                .font(.subheadline)
                .padding(.horizontal, 12).padding(.vertical, 10)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 10).fill(onAccent ? Color.black.opacity(0.18) : Color.orange.opacity(0.12)))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(onAccent ? Color.white.opacity(0.5) : Color.orange.opacity(0.5)))
                .padding(.leading, inset)
                .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(Text(title))
            .accessibilityHint(Text("タップで表示"))
        } else if let reason, !settings.showContentWarnings {
            // Opened: a small bar above the post hides it again.
            let title = reason.isEmpty ? L("注意書きのある投稿") : L("注意書き：%@", reason)
            VStack(alignment: .leading, spacing: 6) {
                Button { withAnimation { revealed.hide(id) } } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(onAccent ? .white : .orange)
                        Text(title).lineLimit(1)
                        Spacer(minLength: 4)
                        HStack(spacing: 3) {
                            Image(systemName: "eye.slash")
                            Text("隠す")
                        }
                        .foregroundStyle(onAccent ? Color.white : Theme.accent).bold(onAccent).fixedSize()
                    }
                    .font(.caption).foregroundStyle(onAccent ? Color.white.opacity(0.85) : Color.secondary)
                    .padding(.leading, inset)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(title))
                .accessibilityHint(Text("隠す"))
                content()
            }
            .fixedSize(horizontal: false, vertical: true)
        } else {
            content()
        }
    }
}
