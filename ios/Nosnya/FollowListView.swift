import SwiftUI

/// The people someone follows. Our own list can be edited: changes stay on
/// screen until 保存, which sends one kind 3 after confirming the counts.
struct FollowListView: View {
    let pubkey: String
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @State private var list = FollowList(items: [], loaded: false, createdAt: 0)
    @State private var version = ""
    @State private var filter = ""
    @State private var byName = false
    /// people to unfollow / follow on save (hex)
    @State private var removing: Set<String> = []
    @State private var adding: [Profile] = []
    /// petnames changed on screen (hex -> name, "" clears)
    @State private var petnames: [String: String] = [:]
    @State private var selecting = false
    @State private var selected: Set<String> = []
    @State private var searching = false
    @State private var naming: PetnameTarget?
    @State private var confirmSave = false
    @State private var confirmDrop = false
    @State private var confirmUndo = false
    @State private var busy = false
    @State private var error: String?
    @State private var notice: String?
    @State private var undo: FollowUndo?
    /// rows on screen whose profiles were asked for
    @State private var visible: Set<String> = []
    @State private var askScheduled = false

    private var mine: Bool { model.npub != nil && model.engine.myPubkey() == pubkey }
    private var editable: Bool { mine && model.engine.signerKind() != "readonly" }
    private var changed: Bool { !removing.isEmpty || !adding.isEmpty || !petnames.isEmpty }

    var body: some View {
        List {
            if busy && model.engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
            if let e = error { Text(e).font(.footnote).foregroundStyle(.red) }
            if let n = notice { Text(n).font(.footnote).foregroundStyle(Theme.ok) }
            controls
            if !adding.isEmpty {
                Section(L("追加する人")) {
                    ForEach(adding, id: \.pubkey) { p in
                        row(pubkey: p.pubkey, name: p.name, original: nil, picture: p.picture, nip05: p.nip05, nip05State: p.nip05State, about: firstLine(p.about), adding: true)
                    }
                }
            }
            Section {
                if !list.loaded {
                    HStack { Spacer(); ProgressView(); Spacer() }.listRowSeparator(.hidden)
                } else if shown.isEmpty {
                    Text(filter.isEmpty ? L("まだ誰もフォローしていません") : L("見つかりませんでした"))
                        .font(.footnote).foregroundStyle(.secondary)
                }
                ForEach(shown, id: \.pubkey) { f in
                    let pet = petname(f)
                    row(pubkey: f.pubkey, name: pet ?? display(f), original: pet != nil ? display(f) : nil, picture: f.picture, nip05: f.nip05, nip05State: f.nip05State, about: f.about, adding: false)
                        .onAppear { appeared(f.pubkey) }
                }
            }
        }
        .listStyle(.plain)
        .searchable(text: $filter, placement: .navigationBarDrawer(displayMode: .always), prompt: L("名前・npub・hex で絞り込み"))
        .navigationTitle(L("フォロー"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationBarBackButtonHidden(changed)
        .toolbar { toolbar }
        .onAppear {
            MemLog.shared.mark("follows")
            if mine { model.engine.refreshMyFollows() }
            reload()
            if editable { undo = model.engine.followUndo() }
        }
        .onCoreChange { reload() }
        .sheet(isPresented: $searching) {
            FollowSearchSheet(following: Set(list.items.map(\.pubkey)).union(adding.map(\.pubkey)).subtracting(removing)) { p in
                if removing.contains(p.pubkey) {
                    removing.remove(p.pubkey)
                } else if !list.items.contains(where: { $0.pubkey == p.pubkey }), !adding.contains(where: { $0.pubkey == p.pubkey }) {
                    adding.append(p)
                }
            }
            .environmentObject(model).environmentObject(settings)
        }
        .sheet(item: $naming) { t in
            PetnameSheet(target: t) { name in petnames[t.pubkey] = name }
        }
        .alert(L("フォローリストを保存しますか？"), isPresented: $confirmSave) {
            Button(L("保存")) { save(allowDrop: false) }
            Button(L("キャンセル"), role: .cancel) {}
        } message: { Text(summary) }
        .alert(L("フォローが大きく減ります"), isPresented: $confirmDrop) {
            Button(L("このまま保存"), role: .destructive) { save(allowDrop: true) }
            Button(L("キャンセル"), role: .cancel) {}
        } message: { Text(L("最新のフォローリストから、外すつもりのない人まで減ります。別の端末での変更が届いていない可能性があります。")) }
        .alert(L("直前の変更を元に戻しますか？"), isPresented: $confirmUndo, presenting: undo) { _ in
            Button(L("元に戻す")) { runUndo() }
            Button(L("キャンセル"), role: .cancel) {}
        } message: { u in Text(undoSummary(u)) }
    }

    @ViewBuilder private var controls: some View {
        Picker("", selection: $byName) {
            Text("フォローした順").tag(false)
            Text("名前順").tag(true)
        }
        .pickerStyle(.segmented)
        .listRowSeparator(.hidden)
        if list.loaded {
            // a plain row, not a section header: plain-style headers stick and show through the rows
            Text(L("%@ 人", list.items.count)).font(.footnote).foregroundStyle(.secondary)
                .listRowSeparator(.hidden)
        }
        if editable && list.loaded {
            HStack(spacing: 12) {
                Button { searching = true } label: { Label("追加", systemImage: "person.badge.plus") }
                if selecting {
                    Button(role: .destructive) {
                        removing.formUnion(selected)
                        selected = []
                        selecting = false
                    } label: { Text(L("%@ 人を外す", selected.count)) }
                    .disabled(selected.isEmpty)
                }
                Spacer()
                if undo != nil, !changed {
                    Button { confirmUndo = true } label: { Label("元に戻す", systemImage: "arrow.uturn.backward") }
                }
            }
            .buttonStyle(.borderless)
            .font(.subheadline)
            .listRowSeparator(.hidden)
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        if editable && list.loaded {
            if changed {
                ToolbarItem(placement: .topBarLeading) {
                    Button(L("変更を破棄")) { removing = []; adding = []; petnames = [:] }.disabled(busy)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if busy { ProgressView() } else { Button(L("保存")) { confirmSave = true }.bold() }
                }
            } else {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(selecting ? L("完了") : L("選択")) { selecting.toggle(); selected = [] }
                }
            }
        }
    }

    @ViewBuilder private func row(pubkey pk: String, name: String, original: String?, picture: String?, nip05: String, nip05State: Nip05State, about: String, adding isNew: Bool) -> some View {
        let gone = removing.contains(pk)
        HStack(spacing: 10) {
            if selecting && !isNew {
                Image(systemName: selected.contains(pk) || gone ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(gone ? Color.secondary : Theme.accent)
            }
            PersonRowLabel(pubkey: pk, name: name, original: original, picture: picture, nip05: nip05, nip05State: nip05State, about: about)
                .opacity(gone ? 0.45 : 1)
            Spacer(minLength: 4)
            if editable && !selecting {
                Button {
                    if isNew { adding.removeAll { $0.pubkey == pk } } else if gone { removing.remove(pk) } else { removing.insert(pk) }
                } label: {
                    Text(gone ? L("フォローする") : isNew ? L("追加予定") : L("フォロー中")).font(.caption.bold())
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(Capsule().fill(gone ? Theme.accent : Color(.tertiarySystemFill)))
                        .foregroundStyle(gone ? Color.white : Color.primary)
                }
                .buttonStyle(.borderless)
                .disabled(busy)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            if selecting && !isNew {
                if gone { removing.remove(pk) } else if selected.contains(pk) { selected.remove(pk) } else { selected.insert(pk) }
            } else {
                openProfile(pk)
            }
        }
        .swipeActions(edge: .trailing) {
            if editable && !isNew && !gone && !selecting {
                Button(L("呼び名")) { naming = PetnameTarget(pubkey: pk, name: original ?? name, petname: original != nil ? name : "") }.tint(Theme.accent)
            }
        }
        .contextMenu {
            if editable && !isNew {
                Button { naming = PetnameTarget(pubkey: pk, name: original ?? name, petname: original != nil ? name : "") } label: { Label("呼び名", systemImage: "character.cursor.ibeam") }
            }
        }
    }

    // MARK: data

    /// Rows after filter and sort (newest follow first by default).
    private var shown: [Followee] {
        var rows = list.items
        let q = filter.trimmingCharacters(in: .whitespaces).lowercased()
        if !q.isEmpty {
            rows = rows.filter { f in
                [petname(f) ?? "", f.profileName, f.username, f.nip05, f.npub, f.pubkey].contains { $0.lowercased().contains(q) }
            }
        }
        if byName {
            return rows.sorted { a, b in
                let (x, y) = (petname(a) ?? display(a), petname(b) ?? display(b))
                // people without a name yet go last
                if x.isEmpty != y.isEmpty { return !x.isEmpty }
                return x.localizedStandardCompare(y) == .orderedAscending
            }
        }
        return rows.reversed()
    }

    private func petname(_ f: Followee) -> String? {
        if let p = petnames[f.pubkey] { return p.isEmpty ? nil : p }
        return f.petname
    }

    private func display(_ f: Followee) -> String {
        f.profileName.isEmpty ? String(f.npub.prefix(12)) + "…" : f.profileName
    }

    private func firstLine(_ s: String) -> String {
        s.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
    }

    private func reload() {
        let v = model.engine.followListVersion(pubkey: pubkey)
        guard v != version else { return }
        version = v
        list = model.engine.followList(pubkey: pubkey)
    }

    /// Profiles are asked for in one batch for the rows that came on screen.
    private func appeared(_ pk: String) {
        guard !visible.contains(pk) else { return }
        visible.insert(pk)
        guard !askScheduled else { return }
        askScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
            askScheduled = false
            let missing = list.items.filter { visible.contains($0.pubkey) && $0.profileName.isEmpty }.map(\.pubkey)
            if !missing.isEmpty { model.engine.requestProfiles(pubkeys: missing) }
        }
    }

    private var summary: String {
        var parts: [String] = []
        if !removing.isEmpty { parts.append(L("%@ 人を外す", removing.count)) }
        if !adding.isEmpty { parts.append(L("%@ 人を追加", adding.count)) }
        if !petnames.isEmpty { parts.append(L("呼び名 %@ 件", petnames.count)) }
        return parts.joined(separator: "\n")
    }

    private func undoSummary(_ u: FollowUndo) -> String {
        var parts: [String] = []
        if u.refollow > 0 { parts.append(L("%@ 人をフォローし直す", u.refollow)) }
        if u.unfollow > 0 { parts.append(L("%@ 人を外す", u.unfollow)) }
        if u.petnames > 0 { parts.append(L("呼び名 %@ 件", u.petnames)) }
        return parts.joined(separator: "\n")
    }

    private func save(allowDrop: Bool) {
        let edit = FollowEdit(remove: Array(removing), add: adding.map(\.pubkey),
                              petnames: petnames.map { PetnameChange(pubkey: $0.key, petname: $0.value) }, allowLargeDrop: allowDrop)
        run { try $0.editFollows(edit: edit) } done: { r in
            removing = []; adding = []; petnames = [:]
            notice = L("保存しました（%@ 人 → %@ 人）", r.before, r.after)
        }
    }

    private func runUndo() {
        run { try $0.undoFollowEdit() } done: { r in
            notice = L("元に戻しました（%@ 人 → %@ 人）", r.before, r.after)
        }
    }

    /// Runs an edit off the main thread (a remote signer is waited for).
    private func run(_ work: @escaping @Sendable (Engine) throws -> FollowEditResult, done: @escaping (FollowEditResult) -> Void) {
        busy = true
        error = nil
        notice = nil
        let engine = model.engine
        Task.detached {
            do {
                let r = try work(engine)
                await MainActor.run {
                    busy = false
                    done(r)
                    version = ""
                    reload()
                    undo = engine.followUndo()
                }
            } catch {
                let raw = (error as? NosnyaError).map { if case .Msg(let m) = $0 { return m } else { return "" } } ?? ""
                let refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != nil
                await MainActor.run {
                    busy = false
                    if raw == "フォローが大きく減ります" {
                        confirmDrop = true
                    } else {
                        self.error = refused ? L("署名できませんでした: %@", error.message) : error.message
                    }
                }
            }
        }
    }
}

/// Avatar, name (petname first, their own name small), NIP-05 and the
/// first line of the about text: one row of a people list.
struct PersonRowLabel: View {
    let pubkey: String
    let name: String
    let original: String?
    let picture: String?
    let nip05: String
    let nip05State: Nip05State
    let about: String
    @EnvironmentObject var settings: Settings

    var body: some View {
        HStack(spacing: 10) {
            RemoteImage(url: picture, size: 40) {
                Theme.color(for: pubkey).overlay(Text(String(name.prefix(1))).font(.system(size: 16, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    Text(name).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                    if let original, original != name { Text(original).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                }
                if !nip05.isEmpty { Nip05Label(address: nip05, state: nip05State).font(.caption) }
                if !about.isEmpty { Text(about).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            }
        }
    }
}

/// Whose petname is being edited.
struct PetnameTarget: Identifiable {
    let pubkey: String
    /// their own name
    let name: String
    let petname: String
    var id: String { pubkey }
}

/// One text field for a petname (NIP-02). Empty clears it.
struct PetnameSheet: View {
    let target: PetnameTarget
    let onDone: (String) -> Void
    @State private var text = ""
    @Environment(\.dismiss) private var dismiss
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(target.name, text: $text).focused($focused).submitLabel(.done).onSubmit(done)
                } footer: {
                    Text("自分だけの呼び名です。タイムラインやチャットで名前の代わりに表示されます。フォローリストに保存され、空にすると消えます。")
                }
            }
            .navigationTitle(L("呼び名"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button(L("完了"), action: done) }
            }
            .onAppear { text = target.petname; focused = true }
        }
        .presentationDetents([.medium])
    }

    private func done() {
        onDone(text.trimmingCharacters(in: .whitespacesAndNewlines))
        dismiss()
    }
}

/// People search (npub, nprofile, NIP-05, name) to add to the follow list,
/// or to another list of people.
struct FollowSearchSheet: View {
    /// already in the list
    let following: Set<String>
    var title = L("フォローする人を追加")
    /// what the button of someone already in the list says
    var taken: (String) -> String = { _ in L("フォロー中") }
    let onAdd: (Profile) -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var token: UInt64?
    @State private var people: [Profile] = []
    @State private var done = true
    @State private var added: Set<String> = []

    var body: some View {
        NavigationStack {
            List {
                if token == nil {
                    Text("npub・nprofile・NIP-05・名前で探せます").font(.footnote).foregroundStyle(.secondary)
                }
                ForEach(people.filter { !$0.isMe }, id: \.pubkey) { p in
                    HStack(spacing: 10) {
                        RemoteImage(url: p.picture, size: 36) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                        VStack(alignment: .leading, spacing: 1) {
                            Text(p.name).font(.system(size: settings.bodySize - 1, weight: .bold)).lineLimit(1)
                            if !p.nip05.isEmpty { Nip05Label(address: p.nip05, state: p.nip05State).font(.caption) }
                        }
                        Spacer()
                        let on = following.contains(p.pubkey) || added.contains(p.pubkey)
                        Button {
                            added.insert(p.pubkey)
                            onAdd(p)
                        } label: {
                            Text(on ? taken(p.pubkey) : L("追加")).font(.caption.bold())
                                .padding(.horizontal, 10).padding(.vertical, 5)
                                .background(Capsule().fill(on ? Color(.tertiarySystemFill) : Theme.accent))
                                .foregroundStyle(on ? Color.primary : Color.white)
                        }
                        .buttonStyle(.borderless)
                        .disabled(on)
                    }
                }
                if token != nil && !done { HStack { Spacer(); ProgressView(); Spacer() }.listRowSeparator(.hidden) }
            }
            .listStyle(.plain)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: L("検索"))
            .onSubmit(of: .search, run)
            .onCoreChange { refresh() }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L("完了")) { dismiss() } } }
            .onAppear {
                // UI test hook: -testFollowSearch QUERY
                if let q = UserDefaults.standard.string(forKey: "testFollowSearch"), token == nil { query = q; run() }
            }
        }
    }

    private func run() {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        people = []
        done = false
        token = model.engine.search(query: q, kind: "people", author: nil)
        refresh()
    }

    private func refresh() {
        guard let t = token else { return }
        let r = model.engine.searchPeople(token: t)
        if r.items != people { people = r.items }
        done = r.done
    }
}
