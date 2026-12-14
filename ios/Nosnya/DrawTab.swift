import SwiftUI

private enum DrawingSection: String {
    case new, collab, palettes, mine
}

struct CreativeTab: View {
    @State private var path = NavigationPath()

    var body: some View {
        NavigationStack(path: $path) {
            DrawingGallery(path: $path)
            .navigationTitle("創作")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { SignalButton() }
            }
            .profileNavigation(path: $path)
        }
    }
}

struct NewWorkButton: View {
    let label: LocalizedStringKey
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "plus").font(.system(size: 24, weight: .bold)).foregroundStyle(.white)
                .frame(width: 58, height: 58)
                .background(Circle().fill(Theme.accent))
                .shadow(color: Theme.accent.opacity(0.45), radius: 10, y: 4)
        }
        .padding(.trailing, 18).padding(.bottom, 18)
        .accessibilityLabel(Text(label))
    }
}

/// Segmented pickers show only one Image per segment, so symbol pairs are drawn into a single template image.
private struct SegmentIcon: View {
    let symbols: [String]
    let label: LocalizedStringKey

    init(symbol: String, label: LocalizedStringKey) { self.init(symbols: [symbol], label: label) }
    init(symbols: [String], label: LocalizedStringKey) { self.symbols = symbols; self.label = label }

    var body: some View {
        Image(uiImage: Self.image(symbols)).accessibilityLabel(Text(label))
    }

    private static func image(_ names: [String]) -> UIImage {
        let config = UIImage.SymbolConfiguration(textStyle: .body)
        let parts = names.compactMap { UIImage(systemName: $0, withConfiguration: config) }
        let gap: CGFloat = 3
        let width = parts.reduce(0) { $0 + $1.size.width } + gap * CGFloat(max(parts.count - 1, 0))
        let height = parts.map(\.size.height).max() ?? 0
        let image = UIGraphicsImageRenderer(size: CGSize(width: width, height: height)).image { _ in
            var x: CGFloat = 0
            for part in parts {
                part.draw(at: CGPoint(x: x, y: (height - part.size.height) / 2))
                x += part.size.width + gap
            }
        }
        return image.withRenderingMode(.alwaysTemplate)
    }
}

private enum WorkFilter: String {
    case all, art, music, mixed
    func includes(art: Bool, song: Bool) -> Bool {
        switch self {
        case .all: true
        case .art: art
        case .music: song
        case .mixed: art && song
        }
    }
}

/// Title search plus tag chips shared by the creative gallery and the scene picker.
/// A work matches when its title contains the text and it has every selected tag.
struct WorkQuery: Equatable {
    var text = ""
    var tags: [String] = []
    var isEmpty: Bool { text.trimmingCharacters(in: .whitespaces).isEmpty && tags.isEmpty }

    func matches(title: String, tags workTags: [String]) -> Bool {
        let words = text.split(whereSeparator: \.isWhitespace)
        return tags.allSatisfy(workTags.contains) && words.allSatisfy { title.localizedCaseInsensitiveContains($0) }
    }

    /// Most used tags first (ties alphabetical), at most 12.
    static func frequent(_ lists: [[String]]) -> [String] {
        var counts: [String: Int] = [:]
        for list in lists { for tag in Set(list) { counts[tag, default: 0] += 1 } }
        return counts.sorted { $0.value == $1.value ? $0.key < $1.key : $0.value > $1.value }.prefix(12).map(\.key)
    }
}

struct WorkQueryBar: View {
    @Binding var query: WorkQuery
    let suggestions: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("題名で探す", text: $query.text).textInputAutocapitalization(.never).autocorrectionDisabled()
                if !query.isEmpty {
                    Button { query = WorkQuery() } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                        .accessibilityLabel("絞り込みを解除")
                }
            }
            .padding(.horizontal, 10).padding(.vertical, 7)
            .background(Color.secondary.opacity(0.14), in: RoundedRectangle(cornerRadius: 10))
            let chips = query.tags + suggestions.filter { !query.tags.contains($0) }
            if !chips.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(chips, id: \.self) { tag in
                            let on = query.tags.contains(tag)
                            Button {
                                if on { query.tags.removeAll { $0 == tag } } else { query.tags.append(tag) }
                            } label: {
                                Text("#" + tag).font(.footnote).lineLimit(1)
                                    .padding(.horizontal, 10).padding(.vertical, 5)
                                    .foregroundStyle(on ? Color.white : Color.primary)
                                    .background(on ? Theme.accent : Color.secondary.opacity(0.16), in: Capsule())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(L("タグ %@", tag))
                            .accessibilityAddTraits(on ? .isSelected : [])
                        }
                    }
                }
            }
        }
    }
}

private struct GalleryWork: Identifiable {
    let id: String
    let created: UInt64
    let drawing: DrawingRow?
    let music: StudioVersion?
    /// avatar of the song's author
    let musicPicture: String?
    /// Number of drawings shown as scenes of a song (0 for a drawing).
    let scenes: Int
    let open: Bool
    let mine: Bool
    /// Tags of the drawing and the song together.
    var tags: [String] { Array(Set((drawing?.tags ?? []) + (music?.tags ?? []))) }
    var title: String { [drawing?.title, music?.title].compactMap { $0 }.joined(separator: " ") }

    static func load(_ engine: Engine, owner: String, request: Bool) -> [Self] {
        let rows = engine.drawings(section: "new", limit: 120) + engine.drawings(section: "mine", limit: 120)
        let ids = engine.scoreIds()
        if request { engine.requestMixSources(ids: ids + rows.map(\.id)) }
        var seen = Set<String>()
        var works = [Self]()
        for row in rows where seen.insert(row.address).inserted {
            let song = engine.mixSource(id: row.id).flatMap { engine.scoreHistory(id: $0).last }
            let open = engine.canAddToDrawing(address: row.address) && row.pubkey != owner
            works.append(Self(id: row.id, created: row.createdAt, drawing: row, music: song, musicPicture: song.flatMap { engine.authorPicture(pubkey: $0.owner) }, scenes: 0, open: open, mine: row.pubkey == owner))
        }
        for id in ids {
            let history = engine.scoreHistory(id: id)
            guard let first = history.first, let song = history.last else { continue }
            let scenes = engine.scoreScenes(id: id)
            let drawing = scenes.first.flatMap { $0.available ? engine.pinnedDrawing(id: $0.art) : nil }
            let open = first.allowed && engine.scoreOpen(owner: first.owner, identifier: first.identifier)
            works.append(Self(id: id, created: song.createdAt, drawing: drawing, music: song, musicPicture: engine.authorPicture(pubkey: song.owner), scenes: scenes.count, open: open, mine: song.owner == owner))
        }
        return works.sorted { $0.created == $1.created ? $0.id < $1.id : $0.created > $1.created }
    }
}

private struct DrawingGallery: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.openProfile) private var openProfile
    @Binding var path: NavigationPath
    @State private var section = DrawingSection.new
    @State private var filter = WorkFilter.all
    @State private var query = WorkQuery()
    @State private var choose = false
    @State private var starting = false
    @State private var drafts: [(id: String, date: Date)] = []
    @State private var scores: [StudioDraft] = []
    @State private var edit: StudioDraft?
    @State private var rows: [GalleryWork] = []
    @State private var version: UInt64 = 0
    @State private var requested = false
    private var owner: String { model.engine.myPubkey() ?? "" }
    private let grid = [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)]

    var body: some View {
        VStack(spacing: 0) {
            Picker("創作", selection: $section) {
                SegmentIcon(symbol: "clock", label: "新着").tag(DrawingSection.new)
                SegmentIcon(symbol: "person.2", label: "コラボ").tag(DrawingSection.collab)
                SegmentIcon(symbol: "paintpalette", label: "パレット").tag(DrawingSection.palettes)
                SegmentIcon(symbol: "person", label: "自分").tag(DrawingSection.mine)
            }.pickerStyle(.segmented).padding(.horizontal, 14).padding(.vertical, 8)
            if section == .palettes {
                PublicPaletteGallery(owner: owner) { starting = true }.id(owner)
            } else {
                Picker("作品の種類", selection: $filter) {
                    SegmentIcon(symbol: "square.grid.2x2", label: "すべて").tag(WorkFilter.all)
                    SegmentIcon(symbol: "paintbrush", label: "絵").tag(WorkFilter.art)
                    SegmentIcon(symbol: "music.note", label: "音楽").tag(WorkFilter.music)
                    SegmentIcon(symbols: ["paintbrush", "music.note"], label: "絵＋音楽").tag(WorkFilter.mixed)
                }.pickerStyle(.segmented).padding(.horizontal, 14).padding(.bottom, 8)
                WorkQueryBar(query: $query, suggestions: WorkQuery.frequent(scoped.map(\.tags)))
                    .padding(.horizontal, 14).padding(.bottom, 8)
                gallery
            }
        }
        .overlay(alignment: .bottomTrailing) {
            NewWorkButton(label: "新しい作品") { choose = true }
                .confirmationDialog("新しい作品", isPresented: $choose) {
                    Button("新しい絵を描く") { starting = true }
                    Button("作曲") { edit = StudioDraft(score: StudioScore()) }.disabled(owner.isEmpty)
                }
        }
        .sheet(isPresented: $starting) { NewDrawingSheet { kind in starting = false; path.append(kind) } }
        .fullScreenCover(item: $edit, onDismiss: refresh) { draft in NavigationStack { StudioEditor(owner: owner, draft: draft) } }
        .navigationDestination(for: NewDrawingRoute.self) { r in DrawEditor(doc: DrawDocument(pixelGrid: r.pixel ? r.grid : nil)).id(r.id) }
        .navigationDestination(for: DraftRoute.self) { r in DrawEditor(doc: DrawDocument.draft(r.id)) }
        .navigationDestination(for: AddRoute.self) { r in DrawEditor(doc: DrawDocument(addingTo: r.parent, base: r.base)).id(r.id) }
        .onAppear { MemLog.shared.mark("draw"); refresh() }
        .onDisappear { model.engine.closeDrawings() }
        .onChange(of: owner) { _, _ in rows = []; refresh() }
        .onChange(of: model.tick) { _, _ in version = model.engine.creativeVersion() }
        .task(id: "\(owner):\(version):\(requested)") {
            let engine = model.engine, user = owner, request = requested
            if !request { try? await Task.sleep(for: .milliseconds(220)) }
            guard !Task.isCancelled else { return }
            let result = await Task.detached { GalleryWork.load(engine, owner: user, request: request) }.value
            guard !Task.isCancelled, owner == user else { return }
            rows = result
            if request { requested = false }
        }
    }

    private func refresh() {
        drafts = DrawDrafts.list(); scores = owner.isEmpty ? [] : StudioDraft.load(owner)
        model.engine.openDrawings(); model.engine.requestScores(); requested = true
        version = model.engine.creativeVersion()
    }

    private var mineDrafts: [MineDraft] {
        (drafts.map { MineDraft.art(id: $0.id, modified: $0.date) } + scores.map(MineDraft.song))
            .sorted { $0.modified == $1.modified ? $0.id < $1.id : $0.modified > $1.modified }
    }

    /// Works of the current section and kind, before the search and tag query.
    private var scoped: [GalleryWork] {
        rows.filter { row in
            (section != .mine || row.mine) && (section != .collab || row.open) && filter.includes(art: row.drawing != nil, song: row.music != nil)
        }
    }

    /// Drafts have no published tags; a song draft matches its tag input.
    private func draftMatches(_ item: MineDraft) -> Bool {
        guard !query.isEmpty else { return true }
        switch item {
        case .art: return false
        case .song(let draft): return query.matches(title: draft.score.title, tags: normalizeCreativeTags(text: draft.score.tagText))
        }
    }

    private var gallery: some View {
        let visible = scoped.filter { query.matches(title: $0.title, tags: $0.tags) }
        let shownDrafts = section == .mine ? mineDrafts.filter(draftMatches) : []
        return ScrollView {
            LazyVGrid(columns: grid, spacing: 14) {
                if section == .mine {
                    ForEach(shownDrafts) { item in
                        switch item {
                        case .art(let id, _):
                            if filter.includes(art: true, song: DrawDrafts.meta(id)?.song != nil) {
                                NavigationLink(value: DraftRoute(id: id)) {
                                    VStack { DraftThumb(id: id); Label("下書き", systemImage: DrawPosted.contains(id) ? "checkmark.circle.fill" : "pencil") }
                                }.contextMenu { Button("描きかけを消す", role: .destructive) { DrawDrafts.delete(id); drafts = DrawDrafts.list() } }
                            }
                        case .song(let draft):
                            if filter.includes(art: !draft.score.scenes.isEmpty, song: true) {
                                Button { edit = draft } label: {
                                    VStack { SongDraftThumb(title: draft.score.title); Label("下書き", systemImage: "music.note") }
                                }.contextMenu {
                                    Button("削除", role: .destructive) {
                                        do { try draft.remove(owner); scores.removeAll { $0.id == draft.id } }
                                        catch { model.toast = L("削除できませんでした") }
                                    }
                                }
                            }
                        }
                    }
                }
                ForEach(visible) { row in
                    NavigationLink {
                        // Pushed views take the stack's environment, not this content's; pass the action on.
                        Group {
                            if let drawing = row.drawing, row.id == drawing.id {
                                DrawingView(pubkey: drawing.pubkey, identifier: drawing.identifier)
                            } else { StudioDetail(id: row.id) }
                        }.environment(\.openProfile, openProfile)
                    } label: {
                        VStack(alignment: .leading, spacing: 5) {
                            if let drawing = row.drawing {
                                DrawingCell(row: drawing, showsAuthor: true).overlay(alignment: .topTrailing) {
                                    if row.scenes > 1 {
                                        Label(String(row.scenes), systemImage: "photo.stack").font(.caption2.bold())
                                            .padding(.horizontal, 6).padding(.vertical, 3)
                                            .background(.ultraThinMaterial, in: Capsule()).padding(6)
                                            .accessibilityLabel(L("シーン %@ 枚", row.scenes))
                                    }
                                }
                            }
                            if let song = row.music {
                                Label(song.title, systemImage: "music.note").font(.headline)
                                    // keeps opening the work where the author's taller tap area reaches up
                                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle()).zIndex(1)
                                AuthorLine(name: song.author, pubkey: song.owner, picture: row.musicPicture).font(.caption).foregroundStyle(.secondary)
                            }
                        }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    }.buttonStyle(.plain)
                }
            }.padding(.horizontal, 14)
            if visible.isEmpty && shownDrafts.isEmpty {
                Text("作品がありません").foregroundStyle(.secondary).padding()
            }
        }.contentMargins(.bottom, 90, for: .scrollContent).refreshable { refresh() }
    }
}

/// Drawing and song drafts share one newest-first list in the 自分 section.
private enum MineDraft: Identifiable {
    case art(id: String, modified: Date)
    case song(StudioDraft)
    var id: String {
        switch self {
        case .art(let id, _): "art:" + id
        case .song(let draft): "song:" + draft.id.uuidString
        }
    }
    var modified: Date {
        switch self {
        case .art(_, let modified): modified
        case .song(let draft): draft.modified
        }
    }
}

private struct SongDraftThumb: View {
    let title: String
    var body: some View {
        RoundedRectangle(cornerRadius: 12).fill(Theme.accent.opacity(0.18))
            .aspectRatio(1, contentMode: .fit)
            .overlay {
                VStack(spacing: 8) {
                    Image(systemName: "music.note").font(.system(size: 40, weight: .semibold)).foregroundStyle(Theme.accent)
                    Text(title.isEmpty ? L("無題") : title).font(.headline).lineLimit(2).multilineTextAlignment(.center)
                }.padding(10)
            }
    }
}

struct NewDrawingRoute: Hashable { let pixel: Bool; let grid: Int; let id = UUID() }
struct DraftRoute: Hashable { let id: String }

struct DraftThumb: View {
    let id: String
    @State private var img: UIImage?
    var body: some View {
        RoundedRectangle(cornerRadius: 12).fill(Color.white)
            .aspectRatio(1, contentMode: .fit)
            .overlay { if let img { Image(uiImage: img).resizable().scaledToFit() } }
            .clipShape(RoundedRectangle(cornerRadius: 12))
            .task {
                let id = self.id
                img = await Task.detached { DrawDrafts.load(id).map { DrawRender.image($0, maxSide: 360) } }.value
            }
    }
}

/// First choice for a new drawing: vector or pixel art, and the size.
struct NewDrawingSheet: View {
    var onStart: (NewDrawingRoute) -> Void = { _ in }
    @Environment(\.dismiss) private var dismiss
    @State private var pixel = false
    @State private var grid = 32

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("", selection: $pixel) {
                        Label("ベクター", systemImage: "scribble").tag(false)
                        Label("ドット絵", systemImage: "square.grid.3x3").tag(true)
                    }
                    .pickerStyle(.inline).labelsHidden()
                } header: { Text("描き方") }
                if pixel {
                    Section("マスの数") {
                        Picker("", selection: $grid) {
                            ForEach([16, 24, 32, 48, 64], id: \.self) { Text("\($0) × \($0)").tag($0) }
                        }
                        .pickerStyle(.inline).labelsHidden()
                    }
                }
            }
            .navigationTitle("新しい絵")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("描く") { onStart(NewDrawingRoute(pixel: pixel, grid: grid)) } }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
