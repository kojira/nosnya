import SwiftUI

/// Choose people: the ones we follow are there at once and narrow as we type;
/// "すべて" also searches for anyone else, below them.
struct PickPeopleSheet: View {
    let title: String
    /// already chosen (or not to be chosen again)
    let chosen: Set<String>
    /// what the button of someone in `chosen` says
    let taken: (String) -> String
    let onAdd: (Profile) -> Void
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var everyone = false
    @State private var query = ""
    @State private var pick = PeoplePick(following: [], others: [], followCount: 0, loaded: false, done: true)
    /// the text `pick` answers (nil before the first answer)
    @State private var answered: String?
    /// the relay search for "すべて" and its text
    @State private var search: (text: String, token: UInt64)?
    @State private var reading = false
    @State private var readAgain = false
    /// rows that came on screen without a profile, not asked for yet
    @State private var unnamed: Set<String> = []

    private var text: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    /// the search for this text has not ended, or not started yet
    private var searching: Bool { everyone && !text.isEmpty && (search?.text != text || answered != text || !pick.done) }

    var body: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                List {
                    ForEach(pick.following, id: \.pubkey) { f in
                        let own = f.profileName.isEmpty ? String(f.npub.prefix(12)) + "…" : f.profileName
                        row(f.pubkey, name: f.petname ?? own, original: f.petname == nil ? nil : own, picture: f.picture, nip05: f.nip05, nip05State: f.nip05State)
                            .onAppear { if f.profileName.isEmpty { ask(f.pubkey) } }
                    }
                    if everyone && !pick.others.isEmpty {
                        // a plain row: plain-style section headers stick and show through the rows
                        Text(L("ほかの人")).font(.footnote).foregroundStyle(.secondary)
                            .accessibilityAddTraits(.isHeader)
                            .listRowSeparator(.hidden)
                        ForEach(pick.others, id: \.pubkey) { p in
                            row(p.pubkey, name: p.name, original: nil, picture: p.picture, nip05: p.nip05, nip05State: p.nip05State)
                        }
                    }
                    ending
                }
                .listStyle(.plain)
                .onChange(of: answered) {
                    if let first = pick.following.first?.pubkey ?? pick.others.first?.pubkey { scroll.scrollTo(first, anchor: .top) }
                }
            }
            .safeAreaInset(edge: .top, spacing: 0) {
                Picker(L("探す範囲"), selection: $everyone) {
                    Text(L("フォロー中")).tag(false)
                    Text(L("すべて")).tag(true)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16).padding(.vertical, 8)
                .background(Color(.systemBackground))
            }
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: L("名前・npub で探す"))
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .onSubmit(of: .search, find)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L("完了")) { dismiss() } } }
            .onAppear {
                model.engine.refreshMyFollows()
                read()
            }
            .onChange(of: query) { read() }
            .onChange(of: everyone) { read() }
            .onCoreChange { read() }
            // relays are asked once typing pauses, not for every letter
            .task(id: everyone ? text : "") {
                try? await Task.sleep(for: .milliseconds(700))
                if !Task.isCancelled { find() }
            }
        }
    }

    /// Below the people: still looking, nobody found, or where else to look.
    @ViewBuilder private var ending: some View {
        let none = pick.following.isEmpty && pick.others.isEmpty
        Group {
            if !pick.loaded {
                VStack(spacing: 8) {
                    RowSpinner()
                    if answered != nil { Text(L("フォロー一覧を読み込んでいます")).font(.footnote).foregroundStyle(.secondary) }
                }
                .frame(maxWidth: .infinity)
            } else if searching {
                RowSpinner().frame(maxWidth: .infinity)
            } else if none && answered == text {
                VStack(spacing: 12) {
                    Text(!text.isEmpty ? L("見つかりませんでした") : everyone ? L("npub・nprofile・NIP-05・名前で探せます") : L("まだ誰もフォローしていません"))
                        .font(.footnote).foregroundStyle(.secondary)
                    if !everyone {
                        Button { everyone = true } label: { Label(L("「すべて」で探す"), systemImage: "magnifyingglass") }
                            .buttonStyle(.bordered)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.top, 24)
            }
        }
        .listRowSeparator(.hidden)
    }

    private func row(_ pubkey: String, name: String, original: String?, picture: String?, nip05: String, nip05State: Nip05State) -> some View {
        let on = chosen.contains(pubkey)
        let says = on ? taken(pubkey) : L("追加")
        return HStack(spacing: 10) {
            PersonRowLabel(pubkey: pubkey, name: name, original: original, picture: picture, nip05: nip05, nip05State: nip05State, about: "")
            Spacer(minLength: 4)
            Button { onAdd(model.engine.profile(pubkey: pubkey)) } label: {
                Text(says).font(.caption.bold())
                    .padding(.horizontal, 10).padding(.vertical, 5)
                    .background(Capsule().fill(on ? Color(.tertiarySystemFill) : Theme.accent))
                    .foregroundStyle(on ? Color.primary : Color.white)
            }
            .buttonStyle(.borderless)
            .disabled(on)
            .accessibilityLabel("\(name), \(says)")
        }
    }

    /// Reads the people for the text off the main thread, one read at a time.
    private func read() {
        if reading { readAgain = true; return }
        reading = true
        let engine = model.engine
        let (q, all) = (text, everyone)
        let token = all && search?.text == q ? search?.token : nil
        // the same text: whoever is on screen stays in place
        let keep = answered == q && !q.isEmpty ? pick.following.map(\.pubkey) + pick.others.map(\.pubkey) : []
        Task {
            let r = await Task.detached(priority: .userInitiated) { engine.pickPeople(query: q, search: token, keep: keep) }.value
            if r != pick { pick = r }
            if answered != q { answered = q }
            reading = false
            if readAgain { readAgain = false; read() }
        }
    }

    /// Searches relays for the text ("すべて" only).
    private func find() {
        let q = text
        guard everyone, !q.isEmpty, search?.text != q else { return }
        search = (q, model.engine.search(query: q, kind: "people", author: nil))
        read()
    }

    /// Profiles are asked for in one batch for the rows that came on screen.
    private func ask(_ pubkey: String) {
        let first = unnamed.isEmpty
        unnamed.insert(pubkey)
        guard first else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
            model.engine.requestProfiles(pubkeys: Array(unnamed))
            unnamed = []
        }
    }
}

/// A spinner for a List row. A plain ProgressView stays blank when its row is
/// shown again, so a new one is made each time it appears.
private struct RowSpinner: View {
    @State private var shown = 0

    var body: some View {
        // onAppear stays outside the id: inside, each new spinner would make another
        ZStack { ProgressView().id(shown) }.onAppear { shown += 1 }
    }
}
