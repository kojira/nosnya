import SwiftUI

/// Our badges: the ones worn on the profile, then the ones received but not worn.
/// A tap puts one on or takes it off; 保存 sends all changes at once.
struct OwnBadgesView: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.displayScale) private var scale
    @State private var own = OwnBadges(worn: [], received: [], loading: true, more: false)
    @State private var version = ""
    @State private var removing: Set<String> = []
    /// in the order tapped, which is the order they are put on
    @State private var adding: [String] = []
    @State private var busy = false
    @State private var error: String?
    @State private var opened: ProfileBadge?
    @State private var showingMade = false
    @Environment(\.openProfile) private var openProfile

    private static let size: CGFloat = 64
    private var changed: Bool { !removing.isEmpty || !adding.isEmpty }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if busy && model.engine.signerKind() == "remote" { SigningBanner().padding(.horizontal, -14) }
                if let e = error { Text(e).font(.footnote).foregroundStyle(.red) }
                title(L("付けている"))
                if own.worn.isEmpty {
                    if own.loading { waiting } else { empty(L("まだ付けていません")) }
                }
                grid(own.worn, worn: true)
                if own.worn.contains(where: { !$0.shown }) && !own.loading {
                    Label(L("確かめられないか、ミュート中のため、プロフィールに出ていないバッジ"), systemImage: "questionmark.circle")
                        .font(.caption).foregroundStyle(.secondary)
                }
                title(L("もらったけれど付けていない")).padding(.top, 12)
                if own.received.isEmpty {
                    if own.loading { waiting } else { empty(L("ありません")) }
                }
                grid(own.received, worn: false)
                if own.more {
                    Button(L("続きを読み込む")) { model.engine.moreReceivedBadges() }
                        .font(.subheadline).disabled(own.loading).frame(maxWidth: .infinity)
                }
            }
            .padding(16)
        }
        .navigationTitle(L("バッジ"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .navigationBarBackButtonHidden(changed || busy)
        .toolbar {
            if changed {
                ToolbarItem(placement: .topBarLeading) {
                    Button(L("変更を破棄")) { removing = []; adding = []; error = nil }.disabled(busy)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if busy { ProgressView() } else { Button(L("保存"), action: save).bold() }
                }
            } else {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showingMade = true } label: { Image(systemName: "gift") }
                        .accessibilityLabel(L("バッジを作る・贈る"))
                }
            }
        }
        .onAppear {
            model.engine.openOwnBadges()
            reload()
        }
        .onCoreChange { reload() }
        .navigationDestination(isPresented: $showingMade) { MadeBadgesView() }
        .sheet(item: $opened) { BadgeSheet(badge: $0).environment(\.openProfile, openProfile) }
    }

    private func title(_ s: String) -> some View {
        Text(s).font(.subheadline.bold()).accessibilityAddTraits(.isHeader)
    }
    private func empty(_ s: String) -> some View { Text(s).font(.footnote).foregroundStyle(.secondary) }
    private var waiting: some View { ProgressView().frame(maxWidth: .infinity) }

    private func grid(_ list: [OwnBadge], worn: Bool) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 8, alignment: .top)], spacing: 14) {
            ForEach(list, id: \.key) { b in cell(b, worn: worn) }
        }
    }

    private func isOn(_ b: OwnBadge, worn: Bool) -> Bool {
        worn ? !removing.contains(b.key) : adding.contains(b.key)
    }

    private func cell(_ b: OwnBadge, worn: Bool) -> some View {
        let on = isOn(b, worn: worn)
        return Button { toggle(b, worn: worn) } label: {
            VStack(spacing: 4) {
                BadgePicture(urls: [b.badge.thumb, b.badge.image], size: Self.size)
                    .opacity(on ? 1 : 0.4)
                    .overlay(alignment: .bottomTrailing) {
                        Image(systemName: on ? "checkmark.circle.fill" : "circle")
                            .font(.system(size: 20))
                            .foregroundStyle(on ? Theme.accent : Color.secondary)
                            .background(Circle().fill(Color(.systemBackground)))
                            .offset(x: 6, y: 6)
                    }
                HStack(spacing: 2) {
                    if !b.shown && !own.loading { Image(systemName: "questionmark.circle").foregroundStyle(.secondary) }
                    Text(b.badge.name).lineLimit(2).multilineTextAlignment(.center)
                }
                .font(.caption2)
                .foregroundStyle(on ? Color.primary : Color.secondary)
                .padding(.top, 4)
            }
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(busy)
        .contextMenu {
            if b.shown { Button { opened = b.badge } label: { Label(L("詳しく見る"), systemImage: "info.circle") } }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L("バッジ: %@", b.badge.name))
        .accessibilityValue(on ? L("付けている") : L("付けていない"))
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }

    private func toggle(_ b: OwnBadge, worn: Bool) {
        if isOn(b, worn: worn) {
            adding.removeAll { $0 == b.key }
            if worn { removing.insert(b.key) }
        } else {
            removing.remove(b.key)
            if !worn { adding.append(b.key) }
        }
    }

    private func reload() {
        let v = model.engine.ownBadgesVersion()
        guard v != version else { return }
        version = v
        let n = model.engine.ownBadges(px: UInt32(Self.size * scale))
        if n != own { own = n }
    }

    /// Off the main thread: a remote signer is waited for. The changes stay on
    /// screen until everything is saved.
    private func save() {
        busy = true
        error = nil
        let engine = model.engine
        let edit = BadgeEdit(remove: Array(removing), add: adding)
        Task.detached {
            do {
                try engine.editBadges(edit: edit)
                await MainActor.run {
                    busy = false
                    removing = []; adding = []
                    version = ""
                    reload()
                }
            } catch {
                await MainActor.run {
                    busy = false
                    self.error = error.message
                    version = ""
                    reload()
                }
            }
        }
    }
}
