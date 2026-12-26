import SwiftUI

/// Creates a poll (NIP-88, kind 1068): a question, 2 to 10 options, single or
/// multiple choice and an optional end. Asks before sending; `sent` runs once
/// the poll went out.
struct PollComposeSheet: View {
    /// the composer's choice: the question comes from there too
    @Binding var protected: Bool
    let sent: () -> Void
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var question: String
    @State private var options: [PollDraftOption] = [PollDraftOption(), PollDraftOption()]
    @State private var multiple = false
    /// seconds from now; 0 = no end
    @State private var duration: UInt64 = 0
    /// the end picked when `duration` is `custom`
    @State private var customEnd = PollComposeSheet.inAnHour()
    @State private var confirming = false
    @State private var sending = false
    @State private var error: String?

    static let maxOptions = 10
    static let minOptions = 2
    private static let durations: [(UInt64, String)] = [(0, "なし"), (3600, "1 時間"), (86400, "1 日"), (3 * 86400, "3 日"), (7 * 86400, "7 日"), (custom, "カスタム")]
    /// `duration` value for an end date picked by hand
    private static let custom = UInt64.max

    /// an hour from now, rounded up to the next 5 minutes (the custom end starts here)
    static func inAnHour() -> Date {
        let t = Date().timeIntervalSince1970 + 3600
        return Date(timeIntervalSince1970: (t / 300).rounded(.up) * 300)
    }

    /// the end the poll will get, for the confirmation
    private var endText: String? {
        let end: Date? = switch duration {
        case 0: nil
        case Self.custom: customEnd
        default: Date().addingTimeInterval(TimeInterval(duration))
        }
        guard let end else { return nil }
        return L("締め切り %@", end.formatted(date: .abbreviated, time: .shortened))
    }

    init(question: String, protected: Binding<Bool>, sent: @escaping () -> Void) {
        _protected = protected
        self.sent = sent
        _question = State(initialValue: question.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    private var labels: [String] { options.map { $0.label.trimmingCharacters(in: .whitespacesAndNewlines) } }

    private var ready: Bool {
        let l = labels
        return !question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !l.contains("") && Set(l).count == l.count
    }

    var body: some View {
        NavigationStack {
            Form {
                Section("質問") {
                    TextField("質問", text: $question, axis: .vertical).lineLimit(1...5)
                }
                Section {
                    ForEach($options) { $o in
                        let i = (options.firstIndex { $0.id == o.id } ?? 0) + 1
                        HStack {
                            TextField(L("選択肢 %@", i), text: $o.label)
                            if options.count > Self.minOptions {
                                Button { options.removeAll { $0.id == o.id } } label: {
                                    Image(systemName: "minus.circle.fill").foregroundStyle(.red)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(L("選択肢 %@ を消す", i))
                            }
                        }
                    }
                    if options.count < Self.maxOptions {
                        Button { options.append(PollDraftOption()) } label: {
                            Label("選択肢を足す", systemImage: "plus.circle.fill")
                        }
                    }
                } header: {
                    Text("選択肢")
                } footer: {
                    if Set(labels.filter { !$0.isEmpty }).count < labels.filter({ !$0.isEmpty }).count {
                        Text("同じ選択肢があります").foregroundStyle(.red)
                    }
                }
                Section {
                    Toggle(isOn: $multiple) { Label("複数選択", systemImage: "checklist") }
                    Picker(selection: $duration) {
                        ForEach(Self.durations, id: \.0) { d in Text(L(d.1)).tag(d.0) }
                    } label: {
                        Label("締め切り", systemImage: "clock")
                    }
                    if duration == Self.custom {
                        DatePicker(selection: $customEnd, in: Date().addingTimeInterval(60)...) {
                            Label("日時", systemImage: "calendar")
                        }
                    }
                }
                if protected {
                    Section { ProtectedChip(isOn: $protected) }.listRowBackground(Color.clear)
                }
                if let e = error {
                    Section { Text(e).foregroundStyle(.red) }
                }
            }
            .disabled(sending)
            .navigationTitle("投票を作る").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("キャンセル") { dismiss() }.disabled(sending) }
                ToolbarItem(placement: .confirmationAction) {
                    if sending {
                        ProgressView()
                    } else {
                        Button { confirming = true } label: { Label("投票を作る", systemImage: "chart.bar.doc.horizontal") }
                            .labelStyle(.titleAndIcon).bold()
                            .disabled(!ready)
                    }
                }
            }
            .confirmationDialog("この投票を送りますか？", isPresented: $confirming, titleVisibility: .visible) {
                Button("投票を作る") { create() }
                Button("キャンセル", role: .cancel) {}
            } message: {
                Text([question.trimmingCharacters(in: .whitespacesAndNewlines), endText].compactMap { $0 }.joined(separator: "\n"))
            }
            .interactiveDismissDisabled(sending)
        }
    }

    private func create() {
        guard ready, !sending else { return }
        sending = true
        error = nil
        let engine = model.engine
        let q = question
        let l = labels
        let m = multiple, protect = protected
        let endsAt: UInt64? = switch duration {
        case 0: nil
        case Self.custom: UInt64(customEnd.timeIntervalSince1970)
        default: UInt64(Date().timeIntervalSince1970) + duration
        }
        Task {
            do {
                _ = try await Task.detached { try engine.createPoll(question: q, options: l, multiple: m, endsAt: endsAt, protected: protect) }.value
                sending = false
                sent()
                dismiss()
            } catch {
                self.error = error.message
                sending = false
            }
        }
    }
}

/// One option row being written (stable identity for adding and removing).
struct PollDraftOption: Identifiable {
    let id = UUID()
    var label = ""
}
