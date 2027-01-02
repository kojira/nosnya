import SwiftUI
import UniformTypeIdentifiers

/// Our emoji over a screen that is a sheet itself.
struct EmojiListSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack { EmojiListView(close: { dismiss() }) }
    }
}

/// Our custom emoji: those added one by one, and the sets we use.
struct EmojiListView: View {
    /// as a sheet: closes it
    var close: (() -> Void)?
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    /// as read when the first change was made here
    @State private var list: EmojiList?
    @State private var emojis: [CustomEmoji] = []
    @State private var sets: [EmojiSetInfo] = []
    @State private var editMode: EditMode = .inactive
    @State private var making = false
    @State private var makingSet = false
    @State private var large: LargeEmoji?
    @StateObject private var saving = EmojiSaving()

    private var changed: Bool {
        guard let list else { return false }
        return emojis != list.emojis || sets.map(\.address) != list.sets.map(\.address)
    }
    private var canEdit: Bool { list?.canEdit == true }

    var body: some View {
        List {
            EmojiSaveStatus(saving: saving)
            if let list {
                Section {
                    ForEach(emojis, id: \.self) { e in
                        Button { large = LargeEmoji(emojis: [e]) } label: { EmojiRow(emoji: e) }.buttonStyle(.plain)
                    }
                    .onDelete(perform: canEdit ? { emojis.remove(atOffsets: $0) } : nil)
                    .onMove(perform: canEdit ? { emojis.move(fromOffsets: $0, toOffset: $1) } : nil)
                    if canEdit {
                        Button { making = true } label: { Label(L("絵文字を作る"), systemImage: "plus") }.disabled(changed)
                    }
                } header: {
                    Text(L("絵文字"))
                } footer: {
                    if canEdit { Label(L("だれでも見られます"), systemImage: "globe") }
                }
                Section(L("セット")) {
                    ForEach(sets, id: \.address) { s in row(s) }
                        .onDelete(perform: canEdit ? { sets.remove(atOffsets: $0) } : nil)
                        .onMove(perform: canEdit ? { sets.move(fromOffsets: $0, toOffset: $1) } : nil)
                    if canEdit {
                        Button { makingSet = true } label: { Label(L("セットを作る"), systemImage: "plus") }.disabled(changed)
                    }
                }
                if !list.unused.isEmpty {
                    Section(L("一覧にない自分のセット")) {
                        ForEach(list.unused, id: \.address) { s in row(s) }
                    }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .disabled(saving.busy)
        .environment(\.editMode, $editMode)
        .navigationTitle(L("カスタム絵文字"))
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(changed || saving.busy)
        .interactiveDismissDisabled(changed || saving.busy)
        .toolbar {
            if changed {
                ToolbarItem(placement: .topBarLeading) { Button(L("変更を破棄"), action: discard).disabled(saving.busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if saving.busy { ProgressView() } else { Button(L("保存"), action: save).bold() }
                }
            } else if let close {
                ToolbarItem(placement: .cancellationAction) { Button(L("閉じる"), action: close).disabled(saving.busy) }
            }
            // "Save" ends it too
            if canEdit, !changed, emojis.count + sets.count > 1 {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { withAnimation { editMode = editMode == .active ? .inactive : .active } } label: {
                        Image(systemName: editMode == .active ? "checkmark" : "arrow.up.arrow.down")
                    }
                    .disabled(saving.busy)
                    .accessibilityLabel(editMode == .active ? L("完了") : L("並べ替え"))
                }
            }
        }
        .task {
            await read()
            let engine = model.engine
            await Task.detached { engine.refreshEmojiList() }.value
            await read()
        }
        .onCoreChange { Task { await read() } }
        .sheet(isPresented: $making) {
            if let list { EmojiMaker(pubkey: list.pubkey, set: nil).environmentObject(model).environmentObject(settings) }
        }
        .sheet(isPresented: $makingSet) {
            if let list { EmojiSetMaker(pubkey: list.pubkey).environmentObject(model).environmentObject(settings) }
        }
        .fullScreenCover(item: $large) { EmojiViewer(shown: $0).environmentObject(model).environmentObject(settings) }
    }

    private func row(_ s: EmojiSetInfo) -> some View {
        NavigationLink { EmojiSetView(target: EmojiSetTarget(address: s.address)) } label: { EmojiSetRow(info: s) }
            // the changes here would be lost from sight
            .disabled(changed)
    }

    private func read() async {
        let engine = model.engine
        let now = await Task.detached { engine.emojiList() }.value
        // what was changed here stays as it is until saved or discarded
        guard !changed, !saving.busy, let now, now != list else { return }
        show(now)
    }

    private func show(_ now: EmojiList) {
        list = now
        emojis = now.emojis
        sets = now.sets
    }

    private func discard() {
        if let list { show(list) }
        saving.error = nil
        editMode = .inactive
        Task { await read() }
    }

    private func save() {
        guard let list else { return }
        let engine = model.engine
        let changes = emojiChanges(old: list.emojis, new: emojis) + emojiSetChanges(old: list.sets.map(\.address), new: sets.map(\.address))
        saving.run({
            try engine.editEmojiList(pubkey: list.pubkey, changes: changes)
            return engine.emojiList()
        }) { now in
            editMode = .inactive
            if let now { show(now) }
        }
    }
}

struct EmojiRow: View {
    let emoji: CustomEmoji

    var body: some View {
        HStack(spacing: 12) {
            RemoteImage(url: emoji.url, size: 32, whole: true, alpha: true) { Image(systemName: "photo").foregroundStyle(.tertiary) }
            Text(verbatim: ":\(emoji.shortcode):").lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(emoji.shortcode)
        .accessibilityAddTraits(.isButton)
    }
}

private struct EmojiSetRow: View {
    let info: EmojiSetInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(info.title).lineLimit(1)
                if info.mine { Image(systemName: "pencil").font(.caption).foregroundStyle(.secondary).accessibilityLabel(L("自分のセット")) }
                Spacer(minLength: 4)
                if info.found && !info.deleted { Text(verbatim: "\(info.count)").font(.caption.monospacedDigit()).foregroundStyle(.secondary) }
            }
            if info.deleted {
                Text(L("このセットは消されています")).font(.caption).foregroundStyle(.secondary)
            } else if !info.found {
                Text(L("セットが見つかりません")).font(.caption).foregroundStyle(.secondary)
            } else if !info.preview.isEmpty {
                HStack(spacing: 6) {
                    ForEach(info.preview.prefix(6), id: \.self) { e in
                        RemoteImage(url: e.url, size: 24, whole: true, alpha: true) { Color.clear }
                    }
                }
                .accessibilityHidden(true)
            }
        }
    }
}

/// Makes a set and puts it on our list: two events, one after the other.
struct EmojiSetMaker: View {
    let pubkey: String
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    /// made already, when only the list is left to do
    @State private var made: String?
    @FocusState private var typing: Bool
    @StateObject private var saving = EmojiSaving()

    private var trimmed: String { title.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            Form {
                EmojiSaveStatus(saving: saving)
                if made != nil { Label(L("セットは作りました。一覧への追加が残っています"), systemImage: "checkmark").font(.footnote) }
                Section {
                    TextField(L("セットの名前"), text: $title).focused($typing).disabled(made != nil)
                } footer: {
                    Label(L("だれでも見られます"), systemImage: "globe")
                }
            }
            .disabled(saving.busy)
            .navigationTitle(L("セットを作る"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(made == nil ? L("キャンセル") : L("閉じる")) { dismiss() }.disabled(saving.busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if saving.busy { ProgressView() } else { Button(made == nil ? L("作る") : L("一覧に追加"), action: make).disabled(trimmed.isEmpty) }
                }
            }
            .interactiveDismissDisabled(saving.busy || !trimmed.isEmpty)
            .onAppear { typing = true }
        }
    }

    private func make() {
        let (engine, pubkey, name) = (model.engine, pubkey, trimmed)
        if let made {
            saving.run({ try engine.editEmojiList(pubkey: pubkey, changes: [.addSet(address: made)]) }) { dismiss() }
        } else {
            saving.run({ try engine.saveEmojiSet(pubkey: pubkey, address: nil, title: name, changes: []) }) { address in
                made = address
                make()
            }
        }
    }
}

/// Name, contents and order of a set we made.
struct EmojiSetEditor: View {
    let pubkey: String
    let set: EmojiSet
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var title: String
    @State private var emojis: [CustomEmoji]
    @State private var choosing = false
    @StateObject private var saving = EmojiSaving()

    init(pubkey: String, set: EmojiSet) {
        self.pubkey = pubkey
        self.set = set
        _title = State(initialValue: set.info.title)
        _emojis = State(initialValue: set.emojis)
    }

    private var trimmed: String { title.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var changed: Bool { trimmed != set.info.title || emojis != set.emojis }

    var body: some View {
        NavigationStack {
            List {
                EmojiSaveStatus(saving: saving)
                Section { TextField(L("セットの名前"), text: $title) }
                Section {
                    Button { choosing = true } label: { Label(L("自分の絵文字から足す"), systemImage: "plus") }
                    ForEach(emojis, id: \.self) { EmojiRow(emoji: $0) }
                        .onDelete { emojis.remove(atOffsets: $0) }
                        .onMove { emojis.move(fromOffsets: $0, toOffset: $1) }
                }
            }
            .environment(\.editMode, .constant(.active))
            .disabled(saving.busy)
            .navigationTitle(L("セットを直す"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() }.disabled(saving.busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if saving.busy { ProgressView() } else { Button(L("保存"), action: save).disabled(!changed || trimmed.isEmpty) }
                }
            }
            .interactiveDismissDisabled(saving.busy || changed)
            .sheet(isPresented: $choosing) { EmojiChooser(chosen: $emojis).environmentObject(model) }
        }
    }

    private func save() {
        let (engine, pubkey, address) = (model.engine, pubkey, set.info.address)
        let name = trimmed == set.info.title ? nil : trimmed
        let changes = emojiChanges(old: set.emojis, new: emojis)
        saving.run({ try engine.saveEmojiSet(pubkey: pubkey, address: address, title: name, changes: changes) }) { _ in dismiss() }
    }
}

/// Adds emoji we have already to a set.
private struct EmojiChooser: View {
    @Binding var chosen: [CustomEmoji]
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var mine: [CustomEmoji] = []

    var body: some View {
        // a name is used once in a set
        let names = Set(chosen.map(\.shortcode))
        let left = mine.filter { !names.contains($0.shortcode) }
        NavigationStack {
            ScrollView {
                if left.isEmpty {
                    Text(L("足せる絵文字がありません")).font(.footnote).foregroundStyle(.secondary).padding(40)
                } else {
                    EmojiGrid(emojis: left) { chosen.append($0) }.padding(16)
                }
            }
            .navigationTitle(L("自分の絵文字から足す"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L("完了")) { dismiss() } } }
            .onAppear {
                // as the set has them, without the set they come from
                var seen = Set<CustomEmoji>()
                mine = model.engine.myEmojis().map { CustomEmoji(shortcode: $0.shortcode, url: $0.url, set: chosen.first?.set ?? "") }.filter { seen.insert($0).inserted }
            }
        }
    }
}

/// Under a picture with transparent parts: neither white nor black gets lost on it.
private struct CheckerBoard: View {
    var body: some View {
        Canvas { ctx, size in
            let side: CGFloat = 10
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Color(white: 0.8)))
            for y in 0..<Int((size.height / side).rounded(.up)) {
                for x in 0..<Int((size.width / side).rounded(.up)) where (x + y) % 2 == 1 {
                    ctx.fill(Path(CGRect(x: CGFloat(x) * side, y: CGFloat(y) * side, width: side, height: side)), with: .color(Color(white: 0.65)))
                }
            }
        }
    }
}

/// Makes one emoji: a picture, a name, then it goes onto our list or into a set of ours.
struct EmojiMaker: View {
    let pubkey: String
    /// address of the set; nil for our list
    let set: String?
    /// its picture is the emoji's; otherwise one is chosen here
    var drawing: Drawing?
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var keepPaper = false
    /// as it will be uploaded
    @State private var file: Data?
    @State private var preview: UIImage?
    /// where pictures were uploaded; kept when saving fails, so that none is sent twice
    @State private var uploaded: [Data: String] = [:]
    @State private var reading = false
    @State private var reads = 0
    @State private var choosingFile = false
    @State private var problem: String?
    @StateObject private var saving = EmojiSaving()

    private nonisolated static let side = 256
    private nonisolated static let maxFile = 50 * 1024 * 1024

    var body: some View {
        NavigationStack {
            Form {
                EmojiSaveStatus(saving: saving)
                if drawing != nil {
                    Section {
                        picture.background { CheckerBoard() }.frame(maxWidth: .infinity)
                            .accessibilityElement().accessibilityLabel(L("絵文字の画像"))
                            .listRowBackground(Color.clear)
                    }
                    Section { Toggle(L("紙の色も残す"), isOn: $keepPaper) }
                } else { Section {
                    Menu {
                        Button(action: pickPhoto) { Label(L("写真から"), systemImage: "photo") }
                        Button { choosingFile = true } label: { Label(L("ファイルから"), systemImage: "folder") }
                    } label: {
                        picture.frame(maxWidth: .infinity)
                    }
                    .accessibilityLabel(L("絵文字の画像を選ぶ"))
                    .listRowBackground(Color.clear)
                } }
                Section {
                    HStack(spacing: 2) {
                        Text(verbatim: ":").foregroundStyle(.secondary)
                        TextField("neko_1", text: $name)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.asciiCapable)
                            .accessibilityLabel(L("名前"))
                        Text(verbatim: ":").foregroundStyle(.secondary)
                    }
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        if let problem, !name.isEmpty { Text(AppLanguage.coreMessage(problem)).foregroundStyle(.red) }
                        Label(L("画像と名前は、だれでも見られます"), systemImage: "globe")
                    }
                }
            }
            .disabled(saving.busy)
            .navigationTitle(L("絵文字を作る"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() }.disabled(saving.busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if saving.busy { ProgressView() } else { Button(L("保存"), action: save).disabled(file == nil || reading || name.isEmpty || problem != nil) }
                }
            }
            .interactiveDismissDisabled(saving.busy || file != nil || !name.isEmpty)
            .onChange(of: name) { check() }
            .onChange(of: keepPaper) { takeDrawing() }
            .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.png, .gif, .webP, .jpeg, .heic]) { result in
                guard case let .success(url) = result else { return }
                take(name: url.deletingPathExtension().lastPathComponent) {
                    let open = url.startAccessingSecurityScopedResource()
                    defer { if open { url.stopAccessingSecurityScopedResource() } }
                    guard let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= Self.maxFile else {
                        throw NosnyaError.Msg("画像が大きすぎます")
                    }
                    return try Data(contentsOf: url)
                }
            }
            .onAppear {
                if file == nil { takeDrawing() }
                #if DEBUG
                // UI test hook: a picture as if chosen from the files
                if let path = UserDefaults.standard.string(forKey: "testEmojiFile"), file == nil {
                    take(name: nil) { try Data(contentsOf: URL(fileURLWithPath: path)) }
                }
                #endif
            }
        }
    }

    @ViewBuilder private var picture: some View {
        if reading {
            ProgressView().frame(height: 120)
        } else if let preview {
            Group {
                if preview.images != nil { AnimatedImage(image: preview) } else { Image(uiImage: preview).resizable().scaledToFit() }
            }
            .frame(width: 120, height: 120)
        } else {
            RoundedRectangle(cornerRadius: 24).fill(Color(.tertiarySystemFill)).frame(width: 120, height: 120)
                .overlay(Image(systemName: "photo.badge.plus").font(.largeTitle).foregroundStyle(Theme.accent))
        }
    }

    private func check() { problem = name.isEmpty ? nil : model.engine.emojiNameProblem(name: name, set: set) }

    private func pickPhoto() {
        PhotoPicker.pickImage { raw, _ in
            take(name: nil) {
                guard let raw else { throw NosnyaError.Msg("この画像は読めません") }
                return raw
            }
        }
    }

    private func takeDrawing() {
        guard let drawing else { return }
        let (paper, nothing) = (keepPaper, L("見えるものが描かれていません"))
        take(name: nil, prepare: { try emojiPicture(data: $0).data }) {
            guard let png = DrawRender.emoji(drawing, keepPaper: paper) else { throw NosnyaError.Msg(nothing) }
            return png
        }
    }

    /// Reads and prepares a picture; the one before stays when this one cannot be used.
    private func take(name suggested: String?, prepare: @escaping @Sendable (Data) throws -> Data = { try Self.prepare($0) }, _ read: @escaping @Sendable () throws -> Data) {
        reading = true
        saving.error = nil
        reads += 1
        let asked = reads
        Task {
            let made = await Task.detached(priority: .userInitiated) { Result { try prepare(read()) } }.value
            // another one was asked for meanwhile
            guard asked == reads else { return }
            reading = false
            switch made {
            case .success(let data):
                file = data
                preview = ImageLoader.picture(data, maxPixel: 360)
                if name.isEmpty, let suggested {
                    name = String(suggested.replacing(/[^A-Za-z0-9_]+/, with: "_").prefix(64))
                }
            case .failure(let e): saving.error = e.message
            }
        }
    }

    /// The file to upload, without metadata. A moving one stays as it is; a large
    /// still one is made small, and keeps its transparent parts.
    private nonisolated static func prepare(_ raw: Data) throws -> Data {
        let picture = try emojiPicture(data: raw)
        guard picture.redraw else { return picture.data }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        guard let source = CGImageSourceCreateWithData(raw as CFData, nil),
              let small = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { throw NosnyaError.Msg("この画像は読めません") }
        // in sRGB: the colour profile is not sent
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = false
        format.preferredRange = .standard
        let size = CGSize(width: small.width, height: small.height)
        let png = UIGraphicsImageRenderer(size: size, format: format).pngData { _ in UIImage(cgImage: small).draw(in: CGRect(origin: .zero, size: size)) }
        guard let webp = ImageCompressor.compress(png, type: .png, level: .original)?.0 else { throw NosnyaError.Msg("この画像は読めません") }
        return try emojiPicture(data: webp).data
    }

    private func save() {
        guard let file else { return }
        let (engine, server, pubkey, set, name) = (model.engine, settings.blossomServer, pubkey, set, name)
        guard let uploaded = uploaded[file] else {
            saving.run({ try engine.uploadEmoji(pubkey: pubkey, data: file, server: server) }) { url in
                uploaded[file] = url
                save()
            }
            return
        }
        saving.run({
            let add = EmojiChange.add(shortcode: name, url: uploaded)
            if let set {
                _ = try engine.saveEmojiSet(pubkey: pubkey, address: set, title: nil, changes: [add])
            } else {
                try engine.editEmojiList(pubkey: pubkey, changes: [add])
            }
        }) { dismiss() }
    }
}
