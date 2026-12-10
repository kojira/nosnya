import SwiftUI

/// 🖌 tab: the drawing gallery (新着 / コラボ募集 / 自分) and the ＋ button
/// that starts a new drawing. The canvas comes in the next steps (spec:
/// docs/spec/drawing.html).
struct DrawTab: View {
    @EnvironmentObject var model: AppModel
    @State private var path = NavigationPath()
    @State private var section = 0
    @State private var starting = false
    @State private var drafts: [(id: String, date: Date)] = []

    var body: some View {
        NavigationStack(path: $path) {
            VStack(spacing: 0) {
                Picker("", selection: $section) {
                    Text("新着").tag(0)
                    Text("コラボ募集").tag(1)
                    Text("自分").tag(2)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 14).padding(.vertical, 8)
                ScrollView {
                    if section == 2 && !drafts.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("描きかけ（この端末だけ）").font(.caption.bold()).foregroundStyle(.secondary).padding(.horizontal, 14)
                            LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
                                ForEach(drafts, id: \.id) { d in
                                    NavigationLink(value: DraftRoute(id: d.id)) { DraftThumb(id: d.id) }
                                        .contextMenu { Button("描きかけを消す", role: .destructive) { DrawDrafts.delete(d.id); drafts = DrawDrafts.list() } }
                                }
                            }
                            .padding(.horizontal, 14)
                        }
                    } else {
                        VStack(spacing: 12) {
                            Image(systemName: "paintbrush.pointed").font(.system(size: 44)).foregroundStyle(Theme.accent)
                            Text(section == 2 ? "まだ絵がありません" : "みんなの絵は、投稿ができるようになったら並びます").font(.headline).multilineTextAlignment(.center)
                            Text("右下の ＋ から描き始められます。描きかけは「自分」に残ります。")
                                .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                        }
                        .padding(.top, 80).padding(.horizontal, 30)
                    }
                }
            }
            .overlay(alignment: .bottomTrailing) {
                Button { starting = true } label: {
                    Image(systemName: "plus").font(.system(size: 24, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 58, height: 58)
                        .background(Circle().fill(Theme.accent))
                        .shadow(color: Theme.accent.opacity(0.45), radius: 10, y: 4)
                }
                .padding(.trailing, 18).padding(.bottom, 18)
                .accessibilityLabel("新しい絵を描く")
            }
            .navigationTitle("お絵描き")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { SignalButton() } }
            .sheet(isPresented: $starting) { NewDrawingSheet { kind in starting = false; path.append(kind) } }
            .navigationDestination(for: NewDrawingRoute.self) { r in DrawEditor(doc: DrawDocument()) .id(r.id) }
            .navigationDestination(for: DraftRoute.self) { r in DrawEditor(doc: DrawDocument(id: r.id, drawing: DrawDrafts.load(r.id))) }
            .onAppear { MemLog.shared.mark("draw"); drafts = DrawDrafts.list() }
            .onChange(of: path) { _, _ in drafts = DrawDrafts.list() }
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
                if pixel {
                    Section { Text("ドット絵は次の版で描けるようになります。").font(.footnote).foregroundStyle(.secondary) }
                }
            }
            .navigationTitle("新しい絵")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("描く") { onStart(NewDrawingRoute(pixel: pixel, grid: grid)) }.disabled(pixel) }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
