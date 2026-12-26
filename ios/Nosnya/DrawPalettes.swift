import SwiftUI

// A working copy is independent of both the published revision and the drawing's pixel indices.
struct SavedPalette: Identifiable, Codable {
    var id = "palette-" + UUID().uuidString.lowercased()
    var name = ""
    var colors: [String] = []
    var source: String?
    var author: String?

    init(colors: [String]) { self.colors = colors }
    init(_ palette: PublicPalette) {
        id = palette.identifier
        name = palette.name
        colors = palette.colors
        source = palette.pubkey
        author = palette.author
    }
    func visible(to engine: Engine) -> Bool {
        guard let source else { return true }
        return !engine.paletteHidden(pubkey: source, name: name)
    }
    var key: String { (source ?? "local") + ":" + id }
    func copy() -> Self {
        var p = Self(colors: colors)
        p.name = name
        return p
    }
}

@MainActor
final class PaletteBook: ObservableObject {
    let owner: String
    private struct Library: Codable {
        var mine: [SavedPalette] = []
        var favorites: [SavedPalette] = []
        var active: SavedPalette?
    }
    private var storageKey: String { "drawing.palettes." + owner }
    @Published private var data = Library() {
        didSet {
            if let value = try? JSONEncoder().encode(data) {
                UserDefaults.standard.set(value, forKey: storageKey)
            }
        }
    }
    init(owner: String) {
        self.owner = owner
        refresh()
    }
    func refresh() {
        if let value = UserDefaults.standard.data(forKey: storageKey),
           let decoded = try? JSONDecoder().decode(Library.self, from: value) { data = decoded }
    }
    var mine: [SavedPalette] { data.mine }
    var favorites: [SavedPalette] { data.favorites }
    var active: SavedPalette? { data.active }
    func select(_ p: SavedPalette) { data.active = p }
    func save(_ p: SavedPalette) {
        var edit = p
        edit.author = nil
        edit.source = nil
        var next = data
        next.mine.removeAll { $0.id == edit.id }
        next.mine.insert(edit, at: 0)
        if next.active?.key == edit.key { next.active = edit }
        if let i = next.favorites.firstIndex(where: { $0.key == edit.key }) { next.favorites[i] = edit }
        data = next
    }
    func toggle(_ p: SavedPalette) {
        if let i = favorites.firstIndex(where: { $0.key == p.key }) { data.favorites.remove(at: i) }
        else { data.favorites.insert(p, at: 0) }
    }
    func remove(_ p: SavedPalette) {
        data.mine.removeAll { $0.key == p.key }
        data.favorites.removeAll { $0.key == p.key }
        if active?.key == p.key { data.active = nil }
    }
}

private struct PaletteStrip: View {
    let colors: [String]
    var body: some View {
        HStack(spacing: 0) {
            ForEach(Array(colors.prefix(32).enumerated()), id: \.offset) { _, color in
                Color(DrawRender.color(color))
            }
        }
        .frame(height: 30)
        .clipShape(RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).stroke(.secondary.opacity(0.3)))
        .accessibilityHidden(true)
    }
}

struct PublicPaletteGallery: View {
    @StateObject private var book: PaletteBook
    let startDrawing: () -> Void

    init(owner: String, startDrawing: @escaping () -> Void) {
        _book = StateObject(wrappedValue: PaletteBook(owner: owner))
        self.startDrawing = startDrawing
    }

    var body: some View {
        PaletteLibrary(book: book, startDrawing: startDrawing)
            .safeAreaInset(edge: .bottom) { Color.clear.frame(height: 80).allowsHitTesting(false) }
            .onAppear { book.refresh() }
    }
}

struct PaletteLibrary: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var book: PaletteBook
    let currentColor: String?
    let startDrawing: (() -> Void)?
    @State private var libraryPage = 0
    private var page: Int { startDrawing == nil ? libraryPage : 1 }

    init(book: PaletteBook, currentColor: String? = nil, startDrawing: (() -> Void)? = nil) {
        self.book = book
        self.currentColor = currentColor
        self.startDrawing = startDrawing
    }

    @State private var editing: SavedPalette?
    @State private var publicRows: [PublicPalette] = []
    @State private var version: UInt64 = 0
    @State private var message: String?
    @State private var sending = false
    @State private var removal: SavedPalette?
    @State private var confirm: SavedPalette?
    @State private var withdrawing = false
    @State private var sharing: PublicPalette?

    private var canPost: Bool { !book.owner.isEmpty && model.engine.signerKind() != "readonly" }
    private var rows: [SavedPalette] {
        switch page {
        case 1: return publicRows.map(SavedPalette.init)
        case 2: return book.favorites.filter { $0.visible(to: model.engine) }
        default: return book.mine
        }
    }
    var body: some View {
        List {
            if startDrawing == nil {
                Picker("パレット", selection: $libraryPage) {
                    Text("マイパレット").tag(0)
                    Text("みんなのパレット").tag(1)
                    Text("お気に入り").tag(2)
                }.pickerStyle(.segmented).listRowInsets(EdgeInsets())
            }
            if page == 0, let currentColor {
                Button { editing = SavedPalette(colors: [currentColor]) } label: {
                    Label("今の色から新規作成", systemImage: "plus")
                }
                Text("保存先はこの端末です。公開するまで共有されません。").font(.footnote).foregroundStyle(.secondary)
            }
            if sending { ProgressView() }
            if let message { Text(message).font(.footnote) }
            if rows.isEmpty { Text("パレットがありません").foregroundStyle(.secondary) }
            ForEach(rows, id: \.key) { row in paletteRow(row) }
        }
        .onChange(of: model.npub) { _, _ in if startDrawing == nil { dismiss() } }
        .onChange(of: page, initial: true) { _, _ in
            if page == 1 { model.engine.requestPalettes() }
            reload()
        }
        .onCoreChange {
            let v = model.engine.paletteVersion()
            if v != version { version = v; reload() }
        }
        .refreshable { model.engine.requestPalettes(); reload() }
        .sheet(item: $editing) { p in
            PaletteEditor(value: p, current: currentColor ?? p.colors.first ?? "#000000") { value in
                book.save(value)
                libraryPage = 0
            }
        }
        .sheet(item: $sharing) { p in PaletteShare(palette: p, owner: book.owner) }
        .alert("端末から削除しますか？", isPresented: Binding(
            get: { removal != nil }, set: { if !$0 { removal = nil } }
        ), presenting: removal) { p in
            Button("端末から削除", role: .destructive) { book.remove(p) }
            Button("キャンセル", role: .cancel) {}
        } message: { _ in Text("公開済みのパレットには影響しません。") }
        .alert(withdrawing ? L("公開を取り消しますか？") : L("パレットを公開しますか？"), isPresented: Binding(
            get: { confirm != nil }, set: { if !$0 { confirm = nil } }
        ), presenting: confirm) { p in
            Button(withdrawing ? L("公開を取り消す") : L("公開")) { publish(p, withdraw: withdrawing) }
            Button("キャンセル", role: .cancel) {}
        } message: { _ in
            Text(withdrawing ? L("すでに保存されたコピーは残る場合があります。") : L("名前と色が公開されます。タイムラインやチャットには投稿しません。"))
        }
    }

    private func reload() { publicRows = model.engine.publicPalettes() }

    private func paletteRow(_ p: SavedPalette) -> some View {
        let published = publicRows.first { $0.identifier == p.id && $0.pubkey == (p.source ?? book.owner) }
        let favorite = book.favorites.contains { $0.key == p.key }
        return VStack(alignment: .leading, spacing: 9) {
            HStack {
                Text(p.name).font(.headline).lineLimit(2)
                Spacer()
                Button { book.toggle(p) } label: { Image(systemName: favorite ? "star.fill" : "star") }
                    .accessibilityLabel("お気に入り")
                Menu {
                    if page == 0 {
                        Button("編集") { editing = p }
                        if canPost {
                            Button("公開") { withdrawing = false; confirm = p }
                        }
                        Button("端末から削除", role: .destructive) { removal = p }
                    }
                    Button("複製して編集") { editing = p.copy() }
                    if let published, canPost {
                        Button("公開版を共有") { sharing = published }
                        if published.pubkey == book.owner {
                            Button("公開を取り消す", role: .destructive) { withdrawing = true; confirm = p }
                        }
                    }
                } label: { Image(systemName: "ellipsis.circle").frame(width: 36, height: 36) }
            }
            if let author = p.author { Text(author).font(.caption).foregroundStyle(.secondary) }
            PaletteStrip(colors: p.colors)
            Button("このパレットを使う") {
                book.select(p)
                if let startDrawing { startDrawing() } else { dismiss() }
            }
        }.buttonStyle(.borderless)
    }

    private func publish(_ p: SavedPalette, withdraw: Bool) {
        guard !sending else { return }
        let engine = model.engine, owner = book.owner
        sending = true
        Task {
            defer { sending = false }
            do {
                _ = try await Task.detached {
                    try engine.publishPalette(owner: owner, identifier: p.id, name: p.name, colors: p.colors, withdraw: withdraw)
                }.value
                message = withdraw ? L("公開取り消しを送信しました") : L("公開を送信しました")
                reload()
            } catch { message = L("送信できませんでした") }
        }
    }
}

extension PublicPalette: Identifiable {
    public var id: String { pubkey + ":" + identifier }
}

private struct PaletteShare: View {
    let palette: PublicPalette
    let owner: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var failed = false
    @ProtectedChoice private var protected
    var body: some View {
        NavigationStack {
            List {
                Text(palette.name).font(.headline)
                PaletteStrip(colors: palette.colors)
                if protected { ProtectedChip(isOn: $protected) }
                if failed { Text("送信できませんでした") }
                Button("タイムラインに投稿") { post(nil) }
                Section("チャットに投稿") {
                    ForEach(model.engine.joinedChannels(), id: \.id) { ch in
                        Button(ch.name) { post(ch.id) }
                    }
                }
            }
            .navigationTitle("公開版を共有").navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("キャンセル") { dismiss() } }
        }
    }
    private func post(_ channel: String?) {
        let text = "nostr:" + palette.naddr
        guard model.engine.myPubkey() == owner else { failed = true; return }
        do {
            if let channel { _ = try model.engine.postMessage(channelId: channel, content: text, replyTo: nil, contentWarning: nil, protected: protected) }
            else { _ = try model.engine.postNote(content: text, replyTo: nil, contentWarning: nil, protected: protected) }
            dismiss()
        } catch { failed = true }
    }
}

private struct PaletteEditor: View {
    @State var value: SavedPalette
    let current: String
    let save: (SavedPalette) -> Void
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List {
                TextField("パレット名", text: $value.name)
                PaletteStrip(colors: value.colors)
                Button { value.colors.append(current) } label: {
                    HStack {
                        Label("今の色を追加", systemImage: "plus.circle")
                        Spacer()
                        Circle().fill(Color(DrawRender.color(current))).frame(width: 24, height: 24)
                            .overlay(Circle().stroke(.secondary))
                    }
                }.disabled(value.colors.count >= 256)
                ForEach(value.colors.indices, id: \.self) { i in
                    ColorPicker(value.colors[i], selection: Binding(get: {
                        Color(DrawRender.color(value.colors.indices.contains(i) ? value.colors[i] : "#000000"))
                    }, set: { c in
                        if value.colors.indices.contains(i) { value.colors[i] = ColorSheet.hex(UIColor(c)) }
                    }), supportsOpacity: false)
                }
                .onDelete { value.colors.remove(atOffsets: $0) }
                .onMove { value.colors.move(fromOffsets: $0, toOffset: $1) }
            }
            .navigationTitle("パレット").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("キャンセル") { dismiss() } }
                ToolbarItem(placement: .primaryAction) { EditButton() }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") { save(value); dismiss() }
                        .disabled(value.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || value.name.utf8.count > 256 || value.colors.isEmpty)
                }
            }
        }
    }
}

struct PaletteCard: View {
    let pubkey: String
    let identifier: String
    let relays: [String]
    @EnvironmentObject private var model: AppModel
    @State private var palette: PublicPalette?
    @State private var version: UInt64 = 0
    @State private var drawing = false
    @State private var route: NewDrawingRoute?
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let palette {
                Label(palette.name, systemImage: "paintpalette").font(.headline).lineLimit(2)
                Text(palette.author).font(.caption).lineLimit(1)
                PaletteStrip(colors: palette.colors)
                Button("このパレットを使う") {
                    drawing = true
                }.buttonStyle(.bordered)
            } else { Label("パレット", systemImage: "paintpalette").font(.caption) }
        }
        .padding(10).background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 12))
        .onAppear {
            model.engine.requestPalette(pubkey: pubkey, identifier: identifier, relays: relays)
            load()
        }
        .onCoreChange {
            let v = model.engine.paletteVersion()
            if v != version { version = v; load() }
        }
        .sheet(isPresented: $drawing, onDismiss: { route = nil }) {
            if let route {
                NavigationStack {
                    DrawEditor(doc: DrawDocument(pixelGrid: route.pixel ? route.grid : nil)).toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button("閉じる") { drawing = false } }
                    }
                }.presentationDetents([.large])
            } else {
                NewDrawingSheet { kind in
                    guard let palette else { drawing = false; return }
                    PaletteBook(owner: model.engine.myPubkey() ?? "").select(SavedPalette(palette))
                    route = kind
                }
            }
        }
    }
    private func load() { palette = model.engine.paletteAt(pubkey: pubkey, identifier: identifier) }
}
