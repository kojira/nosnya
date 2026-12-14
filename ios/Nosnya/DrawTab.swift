import SwiftUI

private enum DrawingSection: String {
    case new, collab, palettes, mine
}

struct CreativeTab: View {
    @AppStorage("creative.compose") private var compose = false
    @State private var path = NavigationPath()

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if compose { SongStudio() } else { DrawingGallery(path: $path) }
            }
            .navigationTitle("創作")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Picker("創作", selection: $compose) {
                        Text("お絵描き").tag(false)
                        Text("作曲").tag(true)
                    }.pickerStyle(.segmented)
                }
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

private struct DrawingGallery: View {
    @EnvironmentObject var model: AppModel
    @Binding var path: NavigationPath
    @State private var section = DrawingSection.new
    @State private var starting = false
    @State private var drafts: [(id: String, date: Date)] = []
    @State private var rows: [DrawingRow] = []
    @State private var version = ""

    private let grid = [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)]

    var body: some View {
        VStack(spacing: 0) {
            Picker("", selection: $section) {
                Text("新着").tag(DrawingSection.new)
                Text("コラボ").tag(DrawingSection.collab)
                Text("パレット").tag(DrawingSection.palettes)
                Text("自分").tag(DrawingSection.mine)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 14).padding(.vertical, 8)
            if section == .palettes {
                let owner = model.engine.myPubkey() ?? ""
                PublicPaletteGallery(owner: owner) { starting = true }
                    .id(owner)
            } else {
                drawingGallery
            }
        }
        .overlay(alignment: .bottomTrailing) {
            NewWorkButton(label: "新しい絵を描く") { starting = true }
        }
        .sheet(isPresented: $starting) { NewDrawingSheet { kind in starting = false; path.append(kind) } }
        .navigationDestination(for: NewDrawingRoute.self) { r in DrawEditor(doc: DrawDocument(pixelGrid: r.pixel ? r.grid : nil)).id(r.id) }
        .navigationDestination(for: DraftRoute.self) { r in DrawEditor(doc: DrawDocument.draft(r.id)) }
        .navigationDestination(for: AddRoute.self) { r in DrawEditor(doc: DrawDocument(addingTo: r.parent, base: r.base)).id(r.id) }
        .onAppear { MemLog.shared.mark("draw"); drafts = DrawDrafts.list(); model.engine.openDrawings(); reload()
        }
        .onDisappear { model.engine.closeDrawings() }
        .onChange(of: path) { _, _ in drafts = DrawDrafts.list(); reload() }
        .onChange(of: section) { _, _ in version = ""; reload() }
        .onChange(of: model.tick) { _, _ in reload() }
    }

    private var drawingGallery: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if section == .mine && !drafts.isEmpty {
                    Text("描きかけ（この端末だけ）").font(.caption.bold()).foregroundStyle(.secondary)
                    LazyVGrid(columns: grid, spacing: 10) {
                        ForEach(drafts, id: \.id) { d in
                            NavigationLink(value: DraftRoute(id: d.id)) {
                                DraftThumb(id: d.id)
                                    .overlay(alignment: .topTrailing) {
                                        if DrawPosted.contains(d.id) {
                                            Image(systemName: "checkmark.circle.fill").foregroundStyle(.white, Theme.accent).padding(6)
                                        }
                                    }
                            }
                            .contextMenu { Button("描きかけを消す", role: .destructive) { DrawDrafts.delete(d.id); drafts = DrawDrafts.list() } }
                        }
                    }
                }
                if !rows.isEmpty {
                    if section == .mine { Text("投稿した絵").font(.caption.bold()).foregroundStyle(.secondary) }
                    LazyVGrid(columns: grid, spacing: 14) {
                        ForEach(rows, id: \.id) { r in
                            NavigationLink(value: DrawingRoute(pubkey: r.pubkey, identifier: r.identifier)) { DrawingCell(row: r) }
                                .buttonStyle(.plain)
                        }
                    }
                } else if !(section == .mine && !drafts.isEmpty) {
                    VStack(spacing: 12) {
                        Image(systemName: "paintbrush.pointed").font(.system(size: 44)).foregroundStyle(Theme.accent)
                        Text(emptyTitle).font(.headline).multilineTextAlignment(.center)
                        Text("右下の ＋ から描き始められます。描きかけは「自分」に残ります。")
                            .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.top, 80).padding(.horizontal, 16)
                }
            }
            .padding(.horizontal, 14).padding(.bottom, 90)
        }
        .refreshable { model.engine.openDrawings(); reload() }
    }

    private var emptyTitle: String {
        switch section {
        case .collab: return L("描き足しを募集している絵は、まだありません")
        default: return L("まだ絵がありません")
        }
    }

    private func reload() {
        guard section != .palettes else { return }
        let sectionKey = section.rawValue
        let v = model.engine.drawingsVersion() + sectionKey
        guard v != version else { return }
        version = v
        rows = model.engine.drawings(section: sectionKey, limit: 120)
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
