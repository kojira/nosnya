import SwiftUI

/// A poll (NIP-88, kind 1068) under its question: option buttons until we vote
/// or it ends, then bars with each option's share and count.
struct PollCard: View {
    let id: String
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @State private var poll: Poll?
    /// multiplechoice: options ticked before "vote"
    @State private var picked: Set<String> = []
    @State private var sending = false
    /// options waiting for the user's OK before the vote is sent
    @State private var confirming: [String]?
    /// showing the options again to change a vote we already sent
    @State private var changing = false

    init(id: String) {
        self.id = id
        _poll = State(initialValue: AppModel.shared?.engine.poll(id: id))
    }

    var body: some View {
        Group {
            if let p = poll {
                VStack(alignment: .leading, spacing: 6) {
                    if showResults(p) {
                        ForEach(p.options, id: \.id) { o in result(o, total: p.total) }
                    } else {
                        ForEach(p.options, id: \.id) { o in choice(o, poll: p) }
                        if p.multiple || changing { voteButton(p) }
                    }
                    footer(p)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .confirmationDialog(confirmTitle(p), isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                                    titleVisibility: .visible) {
                    Button("投票する") { if let o = confirming { vote(o) }; confirming = nil }
                    Button("キャンセル", role: .cancel) { confirming = nil }
                } message: {
                    Text("あとから選び直せます。")
                }
            }
        }
        .onAppear(perform: load)
        .onCoreChange { load() }
    }

    private func load() {
        if let p = model.engine.poll(id: id), p != poll { poll = p }
    }

    private var canVote: Bool { model.npub != nil && model.engine.signerKind() != "readonly" }

    private func showResults(_ p: Poll) -> Bool { p.ended || !canVote || (!p.mine.isEmpty && !changing) }

    private func confirmTitle(_ p: Poll) -> String {
        let labels = p.options.filter { confirming?.contains($0.id) == true }.map(\.label)
        return L("「%@」に投票しますか？", labels.joined(separator: "」「"))
    }

    private func percent(_ votes: UInt32, _ total: UInt32) -> Int {
        total == 0 ? 0 : Int((Double(votes) / Double(total) * 100).rounded())
    }

    private func choice(_ o: PollOption, poll p: Poll) -> some View {
        let on = picked.contains(o.id)
        return Button {
            if p.multiple {
                if on { picked.remove(o.id) } else { picked.insert(o.id) }
            } else if changing {
                picked = [o.id]
            } else {
                confirming = [o.id]
            }
        } label: {
            HStack(spacing: 8) {
                if p.multiple {
                    Image(systemName: on ? "checkmark.square.fill" : "square").foregroundStyle(Theme.accent)
                }
                Text(o.label).font(.system(size: settings.bodySize - 1)).foregroundStyle(.primary)
                    .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12).padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 10).fill(on ? Theme.accentBg : Color(.secondarySystemBackground)))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(on ? Theme.accent : Color(.separator), lineWidth: on ? 1.5 : 0.5))
            .contentShape(RoundedRectangle(cornerRadius: 10))
        }
        .buttonStyle(.plain)
        .disabled(sending)
        .accessibilityLabel(o.label)
        .accessibilityHint(p.multiple || changing ? L("選ぶ") : L("投票する"))
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func voteButton(_ p: Poll) -> some View {
        Button { confirming = p.options.map(\.id).filter(picked.contains) } label: {
            HStack(spacing: 6) {
                if sending { ProgressView().controlSize(.small) } else { Image(systemName: "checkmark") }
                Text("投票")
            }
            .font(.system(size: settings.bodySize - 2, weight: .semibold))
            .padding(.horizontal, 14).padding(.vertical, 7)
            .background(Capsule().fill(picked.isEmpty ? Color(.tertiarySystemFill) : Theme.accent))
            .foregroundStyle(picked.isEmpty ? Color.secondary : Color.white)
        }
        .buttonStyle(.plain)
        .disabled(picked.isEmpty || sending)
        .accessibilityLabel(L("投票する"))
    }

    private func result(_ o: PollOption, total: UInt32) -> some View {
        let pct = percent(o.votes, total)
        return Button { showVoters() } label: { resultBar(o, pct: pct) }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L("%@、%@ 票、%@%%", o.label, o.votes, pct) + (o.mine ? L("、あなたの投票") : ""))
            .accessibilityHint(L("投票した人"))
    }

    private func resultBar(_ o: PollOption, pct: Int) -> some View {
        HStack(spacing: 8) {
            Text(o.label).font(.system(size: settings.bodySize - 1, weight: o.mine ? .bold : .regular))
                .multilineTextAlignment(.leading)
            if o.mine { Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.accent).imageScale(.small) }
            Spacer(minLength: 4)
            Text("\(pct)%").font(.system(size: settings.bodySize - 2, weight: .semibold).monospacedDigit())
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(alignment: .leading) {
            GeometryReader { g in
                RoundedRectangle(cornerRadius: 10)
                    .fill(o.mine ? Theme.accent.opacity(0.32) : Color(.systemFill))
                    .frame(width: max(0, g.size.width * CGFloat(pct) / 100))
            }
        }
        .background(RoundedRectangle(cornerRadius: 10).fill(Color(.secondarySystemBackground)))
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .contentShape(RoundedRectangle(cornerRadius: 10))
    }

    private func showVoters() {
        if poll?.total ?? 0 > 0 { model.pollVotersTarget = PollVotersTarget(pollId: id) }
    }

    private func footer(_ p: Poll) -> some View {
        HStack(spacing: 12) {
            Button { showVoters() } label: { Label("\(p.total)", systemImage: "person.2") }
                .buttonStyle(.borderless)
                .disabled(p.total == 0)
                .accessibilityLabel(L("%@ 人が投票", p.total))
                .accessibilityHint(L("投票した人"))
            if p.multiple {
                Image(systemName: "checklist").accessibilityLabel(L("複数選択"))
            }
            if let end = p.endsAt {
                Label(p.ended ? L("終了") : remaining(end), systemImage: p.ended ? "lock" : "clock")
                    .accessibilityLabel(p.ended ? L("投票は終了しました") : L("投票の残り時間 %@", remaining(end)))
            }
            Spacer(minLength: 0)
            if !p.ended && canVote && !p.mine.isEmpty {
                Button {
                    if changing { changing = false; picked = [] } else { picked = Set(p.mine); changing = true }
                } label: {
                    Image(systemName: changing ? "xmark" : "arrow.uturn.backward").frame(width: 28, height: 22)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(changing ? L("選び直しをやめる") : L("投票を選び直す"))
            }
        }
        .font(.system(size: 12).monospacedDigit())
        .foregroundStyle(.secondary)
        .padding(.top, 2)
    }

    private func remaining(_ end: UInt64) -> String {
        let f = DateComponentsFormatter()
        var cal = Calendar.current
        cal.locale = AppLanguage.current.locale
        f.calendar = cal
        f.unitsStyle = .short
        f.maximumUnitCount = 1
        f.allowedUnits = [.day, .hour, .minute]
        let left = max(60, TimeInterval(end) - Date().timeIntervalSince1970)
        return L("残り %@", f.string(from: left) ?? "")
    }

    private func vote(_ options: [String]) {
        guard !options.isEmpty, !sending else { return }
        sending = true
        let engine = model.engine
        let pollId = id
        Task {
            do {
                _ = try await Task.detached { try engine.votePoll(id: pollId, optionIds: options) }.value
                picked = []
                changing = false
            } catch {
                model.toast = error.message
            }
            sending = false
            load()
        }
    }
}

struct PollVotersTarget: Identifiable {
    let id = UUID()
    let pollId: String
}

/// Who voted for which option of a poll (counted responses only).
struct PollVotersView: View {
    let pollId: String
    @EnvironmentObject var model: AppModel
    @ObservedObject private var settings = Settings.shared
    @Environment(\.openProfile) private var openProfile
    @Environment(\.dismiss) private var dismiss
    @State private var poll: Poll?
    @State private var voters: [PollVoter] = []
    @State private var names: [String: Person] = [:]
    private struct Person: Equatable { let name: String; let picture: String? }

    var body: some View {
        List {
            if let p = poll {
                ForEach(p.options, id: \.id) { o in
                    let people = voters.filter { $0.optionIds.contains(o.id) }
                    Section {
                        ForEach(people, id: \.pubkey) { v in person(v) }
                    } header: {
                        HStack(spacing: 6) {
                            Text(o.label).lineLimit(2)
                            if o.mine { Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.accent) }
                            Spacer(minLength: 4)
                            Label("\(people.count)", systemImage: "person.2").monospacedDigit()
                                .accessibilityLabel(L("%@ 人が投票", people.count))
                        }
                    }
                }
            }
        }
        .listStyle(.plain)
        .overlay {
            if voters.isEmpty { ContentUnavailableView("まだ投票はありません", systemImage: "person.2") }
        }
        .navigationTitle("投票した人").navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: reload)
        .onCoreChange { reload() }
    }

    private func person(_ v: PollVoter) -> some View {
        let name = names[v.pubkey]?.name ?? ""
        let mine = v.pubkey == model.engine.myPubkey()
        return Button { dismiss(); openProfile(v.pubkey) } label: {
            HStack(spacing: 10) {
                RemoteImage(url: names[v.pubkey]?.picture, size: 32) { Theme.color(for: v.pubkey) }.clipShape(Circle())
                Text(mine ? L("%@（自分）", name) : name).font(.subheadline.bold()).lineLimit(1)
                Spacer(minLength: 4)
                Text(TimeFormat.absolute(v.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func reload() {
        if let p = model.engine.poll(id: pollId), p != poll { poll = p }
        let v = model.engine.pollVoters(id: pollId)
        let n = Dictionary(v.map { ($0.pubkey, Person(name: model.engine.authorName(pubkey: $0.pubkey), picture: model.engine.authorPicture(pubkey: $0.pubkey))) },
                           uniquingKeysWith: { a, _ in a })
        if n != names { names = n }
        if v != voters { voters = v }
    }
}
