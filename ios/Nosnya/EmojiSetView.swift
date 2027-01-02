import SwiftUI

/// Runs one save at a time away from the main thread. The core refuses it when the
/// account is no longer the one it was meant for.
@MainActor
final class EmojiSaving: ObservableObject {
    @Published private(set) var busy = false
    @Published var error: String?

    func run<T: Sendable>(_ save: @escaping @Sendable () throws -> T, done: @escaping (T) -> Void) {
        guard !busy else { return }
        busy = true
        error = nil
        Task {
            let result = await Task.detached(priority: .userInitiated) { Result { try save() } }.value
            busy = false
            switch result {
            case .success(let value): done(value)
            case .failure(let e): error = e.message
            }
        }
    }
}

/// What a save is waiting for, or why it failed.
struct EmojiSaveStatus: View {
    @ObservedObject var saving: EmojiSaving
    @EnvironmentObject private var model: AppModel

    var body: some View {
        if saving.busy && model.engine.signerKind() == "remote" { SigningBanner() }
        if let error = saving.error { Text(error).font(.footnote).foregroundStyle(.red) }
    }
}

struct EmojiSetTarget: Identifiable, Hashable {
    let address: String
    var relays: [String] = []
    var id: String { address }
}

/// A set opened from an emoji or a link.
struct EmojiSetSheet: View {
    let target: EmojiSetTarget
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            EmojiSetView(target: target)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button(L("閉じる")) { dismiss() } } }
        }
    }
}

extension EmojiSet: Identifiable {
    public var id: String { info.address }
}

/// The emoji of a set, and whether we use it.
struct EmojiSetView: View {
    let target: EmojiSetTarget
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var set: EmojiSet?
    @State private var waited = false
    @State private var large: LargeEmoji?
    @State private var changing: EmojiSet?
    @State private var making = false
    @State private var deleting = false
    @StateObject private var saving = EmojiSaving()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                EmojiSaveStatus(saving: saving)
                if let set, set.info.deleted {
                    missing(L("このセットは消されています"))
                    if set.info.used, canSave {
                        EmojiSetUseButton(info: set.info, saving: saving) { Task { await read() } }.frame(maxWidth: .infinity)
                    }
                } else if let set, set.info.found {
                    header(set.info)
                    EmojiGrid(emojis: set.emojis) { large = LargeEmoji(emojis: [$0]) }
                } else if waited {
                    missing(L("セットが見つかりません"))
                } else {
                    ProgressView().frame(maxWidth: .infinity).padding(40)
                }
            }
            .padding(16)
        }
        .navigationTitle(set?.info.title ?? L("絵文字セット"))
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await read()
            let (engine, target) = (model.engine, target)
            await Task.detached { engine.refreshEmojiSet(address: target.address, relays: target.relays) }.value
            await read()
            waited = true
        }
        .onCoreChange { Task { await read() } }
        .toolbar {
            if let set, editable {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button { making = true } label: { Label(L("絵文字を作る"), systemImage: "plus") }
                        Button { changing = set } label: { Label(L("直す"), systemImage: "pencil") }
                        Button(role: .destructive) { deleting = true } label: { Label(L("セットを消す"), systemImage: "trash") }
                    } label: { Image(systemName: "ellipsis.circle") }
                        .disabled(saving.busy)
                        .accessibilityLabel(L("セットを直す"))
                }
            }
        }
        .alert(L("このセットを消しますか？"), isPresented: $deleting) {
            Button(L("消す"), role: .destructive, action: delete)
            Button(L("キャンセル"), role: .cancel) {}
        } message: { Text(L("使っている人の一覧からも消えます。元に戻せません。")) }
        .sheet(item: $changing) { EmojiSetEditor(pubkey: $0.info.pubkey, set: $0).environmentObject(model).environmentObject(settings) }
        .sheet(isPresented: $making) {
            if let info = set?.info { EmojiMaker(pubkey: info.pubkey, set: info.address).environmentObject(model).environmentObject(settings) }
        }
        .fullScreenCover(item: $large) { EmojiViewer(shown: $0, inSet: true).environmentObject(model).environmentObject(settings) }
    }

    private func header(_ info: EmojiSetInfo) -> some View {
        // one under the other when the text is large
        let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout(spacing: 12))
        return layout {
            VStack(alignment: .leading, spacing: 2) {
                Text(info.author).font(.subheadline).lineLimit(1)
                Text(L("%@ 個", info.count)).font(.caption).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if canSave {
                EmojiSetUseButton(info: info, saving: saving) { Task { await read() } }
            }
        }
    }

    private var canSave: Bool { model.engine.myPubkey() != nil && model.engine.signerKind() != "readonly" }
    private var editable: Bool { canSave && set?.info.mine == true && set?.info.found == true && set?.info.deleted == false }

    private func delete() {
        guard let info = set?.info else { return }
        let engine = model.engine
        saving.run({ try engine.deleteEmojiSet(pubkey: info.pubkey, address: info.address) }) { Task { await read() } }
    }

    private func missing(_ text: String) -> some View {
        ContentUnavailableView(text, systemImage: "face.dashed")
    }

    private func read() async {
        let (engine, address) = (model.engine, target.address)
        let now = await Task.detached { engine.emojiSet(address: address) }.value
        if now != set { set = now }
    }
}

/// Puts a set on our list or takes it off. The set itself stays as it is.
struct EmojiSetUseButton: View {
    let info: EmojiSetInfo
    @ObservedObject var saving: EmojiSaving
    let done: () -> Void
    @EnvironmentObject private var model: AppModel

    var body: some View {
        Button(action: toggle) {
            if saving.busy {
                ProgressView()
            } else if info.used {
                Label(L("一覧から外す"), systemImage: "minus.circle")
            } else {
                Label(L("一覧に追加"), systemImage: "plus")
            }
        }
        .buttonStyle(.bordered)
        .disabled(saving.busy)
    }

    private func toggle() {
        guard let me = model.engine.myPubkey() else { return }
        let engine = model.engine
        let change: EmojiChange = info.used ? .removeSet(address: info.address) : .addSet(address: info.address)
        saving.run({ try engine.editEmojiList(pubkey: me, changes: [change]) }) { done() }
    }
}

/// Emoji side by side; only those on screen are loaded.
struct EmojiGrid: View {
    let emojis: [CustomEmoji]
    let tap: (CustomEmoji) -> Void

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 48), spacing: 8)], spacing: 8) {
            ForEach(emojis, id: \.self) { e in
                Button { tap(e) } label: {
                    RemoteImage(url: e.url, size: 40, whole: true, alpha: true) { Text(verbatim: e.shortcode).font(.caption2).lineLimit(2) }
                        .frame(width: 48, height: 48).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(e.shortcode)
            }
        }
    }
}
