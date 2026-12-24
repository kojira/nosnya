import SwiftUI

extension MadeBadge: Identifiable {}

/// The badges we made: make one, change one, or give one to people.
/// With `person` it is the choice of a badge for them (opened from their profile).
struct MadeBadgesView: View {
    var person: Profile?
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.displayScale) private var scale
    @Environment(\.dismiss) private var dismiss
    @State private var made = MadeBadges(items: [], loading: true)
    @State private var version = ""
    @State private var making = false
    @State private var changing: MadeBadge?
    @State private var giving: MadeBadge?
    /// waiting for "贈りますか？" (with `person`)
    @State private var asking: MadeBadge?
    @State private var busy = false
    @State private var error: String?

    private static let size: CGFloat = 64

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if busy && model.engine.signerKind() == "remote" { SigningBanner().padding(.horizontal, -14) }
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 8, alignment: .top)], spacing: 14) {
                    ForEach(made.items) { b in cell(b) }
                    Button { making = true } label: {
                        VStack(spacing: 8) {
                            Image(systemName: "plus").font(.title2)
                                .frame(width: Self.size, height: Self.size)
                                .background(RoundedRectangle(cornerRadius: Self.size / 5).strokeBorder(Color(.separator), style: StrokeStyle(lineWidth: 1, dash: [4])))
                            Text(L("作る")).font(.caption2)
                        }
                        .foregroundStyle(Theme.accent)
                        .frame(maxWidth: .infinity)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(L("バッジを作る"))
                    .accessibilityAddTraits(.isButton)
                }
                if made.loading { ProgressView().frame(maxWidth: .infinity) }
            }
            .padding(16)
            .disabled(busy)
        }
        .navigationTitle(person == nil ? L("作ったバッジ") : L("バッジを贈る"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            if person != nil {
                ToolbarItem(placement: .cancellationAction) { Button(L("閉じる")) { dismiss() }.disabled(busy) }
            }
        }
        .interactiveDismissDisabled(busy)
        .onAppear {
            model.engine.openMadeBadges()
            reload()
        }
        .onCoreChange { reload() }
        .sheet(isPresented: $making) { BadgeEditor(badge: nil).environmentObject(model).environmentObject(settings) }
        .sheet(item: $changing) { BadgeEditor(badge: $0).environmentObject(model).environmentObject(settings) }
        .sheet(item: $giving) { GiveBadgeSheet(badge: $0).environmentObject(model).environmentObject(settings) }
        .alert(L("このバッジを贈りますか？"), isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), presenting: asking) { b in
            Button(L("贈る")) { give(b) }
            Button(L("キャンセル"), role: .cancel) {}
        } message: { b in
            Text(L("「%@」を %@ さんに贈ります。だれでも見られ、あとから取り消せません。", b.name, person?.name ?? ""))
        }
    }

    @ViewBuilder private func cell(_ b: MadeBadge) -> some View {
        if let person {
            let has = b.given.contains(person.pubkey)
            Button { asking = b } label: { label(b, given: has) }
                .buttonStyle(.plain)
                .accessibilityLabel(L("バッジ: %@", b.name))
                .accessibilityValue(has ? L("贈り済み") : "")
                .disabled(has)
        } else {
            Menu {
                Button { giving = b } label: { Label(L("贈る"), systemImage: "gift") }
                Button { changing = b } label: { Label(L("直す"), systemImage: "pencil") }
            } label: { label(b, given: false) }
                .buttonStyle(.plain)
                .accessibilityLabel(L("バッジ: %@", b.name))
        }
    }

    private func label(_ b: MadeBadge, given: Bool) -> some View {
        VStack(spacing: 8) {
            BadgePicture(urls: [b.thumb, b.image], size: Self.size)
                .opacity(given ? 0.4 : 1)
            VStack(spacing: 2) {
                Text(b.name).foregroundStyle(given ? Color.secondary : Color.primary).lineLimit(2).multilineTextAlignment(.center)
                if given { Label(L("贈り済み"), systemImage: "checkmark").foregroundStyle(.secondary) }
            }
            .font(.caption2)
        }
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
    }

    private func reload() {
        let v = model.engine.madeBadgesVersion()
        guard v != version else { return }
        version = v
        let n = model.engine.madeBadges(px: UInt32(Self.size * scale))
        if n != made { made = n }
    }

    private func give(_ b: MadeBadge) {
        guard let person else { return }
        busy = true
        error = nil
        let engine = model.engine
        Task.detached {
            let r = Result { try engine.giveBadge(id: b.id, people: [person.pubkey]) }
            await MainActor.run {
                busy = false
                switch r {
                case .success: model.toast = L("贈りました"); dismiss()
                case .failure(let e): error = e.message; reload()
                }
            }
        }
    }
}

/// Choose people for one badge, then give it to all of them at once.
private struct GiveBadgeSheet: View {
    let badge: MadeBadge
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var people: [Profile] = []
    @State private var given: Set<String> = []
    @State private var searching = false
    @State private var asking = false
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                if busy && model.engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                HStack(spacing: 12) {
                    BadgePicture(urls: [badge.thumb, badge.image], size: 48).accessibilityHidden(true)
                    Text(badge.name).font(.headline).lineLimit(2)
                }
                .listRowSeparator(.hidden)
                ForEach(people, id: \.pubkey) { p in
                    HStack {
                        PersonRowLabel(pubkey: p.pubkey, name: p.name, original: nil, picture: p.picture, nip05: p.nip05, nip05State: p.nip05State, about: "")
                        Spacer(minLength: 4)
                        Button { people.removeAll { $0.pubkey == p.pubkey } } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(L("%@ を外す", p.name))
                    }
                }
                Button { searching = true } label: { Label(L("人を選ぶ"), systemImage: "person.badge.plus") }
            }
            .listStyle(.plain)
            .disabled(busy)
            .navigationTitle(L("バッジを贈る"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() }.disabled(busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button(L("贈る")) { asking = true }.disabled(people.isEmpty) }
                }
            }
            .interactiveDismissDisabled(busy)
            .onAppear(perform: reload)
            .onCoreChange { reload() }
            .sheet(isPresented: $searching) {
                FollowSearchSheet(following: given.union(people.map(\.pubkey)), title: L("贈る人を選ぶ"),
                                  taken: { given.contains($0) ? L("贈り済み") : L("選択中") }) { p in
                    if !people.contains(where: { $0.pubkey == p.pubkey }) { people.append(p) }
                }
                .environmentObject(model).environmentObject(settings)
            }
            .alert(L("このバッジを贈りますか？"), isPresented: $asking) {
                Button(L("贈る"), action: give)
                Button(L("キャンセル"), role: .cancel) {}
            } message: {
                Text(L("「%@」を %@ 人に贈ります。だれでも見られ、あとから取り消せません。", badge.name, people.count))
            }
        }
    }

    private func reload() {
        let now = Set(model.engine.madeBadges(px: 1).items.first { $0.id == badge.id }?.given ?? [])
        if now != given { given = now }
    }

    /// The people stay chosen when it was refused or could not be sent.
    private func give() {
        busy = true
        error = nil
        let engine = model.engine
        let to = people.map(\.pubkey)
        Task.detached {
            let r = Result { try engine.giveBadge(id: badge.id, people: to) }
            await MainActor.run {
                busy = false
                switch r {
                case .success(let n): model.toast = L("%@ 人に贈りました", n); dismiss()
                case .failure(let e): error = e.message; reload()
                }
            }
        }
    }
}

/// A picture for the crop screen.
private struct BadgeSource: Identifiable {
    let id = UUID()
    let image: CGImage
}

/// Make a badge, or change the picture, name or description of one.
private struct BadgeEditor: View {
    let badge: MadeBadge?
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var about = ""
    /// the new picture, square
    @State private var picture: UIImage?
    /// what of it is uploaded already (kept when a later step fails)
    @State private var imageURL: String?
    @State private var thumbURL: String?
    @State private var cropping: BadgeSource?
    @State private var choosingDrawing = false
    @State private var busy = false
    @State private var error: String?

    private static let side = 1024
    private static let thumbSide = 256

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var ready: Bool {
        guard !trimmed.isEmpty else { return false }
        guard let badge else { return picture != nil }
        return picture != nil || trimmed != badge.name || about != badge.description
    }

    var body: some View {
        NavigationStack {
            Form {
                if busy && model.engine.signerKind() == "remote" { SigningBanner().listRowInsets(EdgeInsets()) }
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                Section {
                    Menu {
                        Button(action: pickPhoto) { Label(L("写真から"), systemImage: "photo") }
                        Button { choosingDrawing = true } label: { Label(L("描いた絵から"), systemImage: "paintbrush.pointed") }
                    } label: {
                        Group {
                            if let picture {
                                Image(uiImage: picture).resizable().scaledToFit().frame(width: 140, height: 140)
                            } else if let badge {
                                BadgePicture(urls: [badge.image, badge.thumb], size: 140)
                            } else {
                                RoundedRectangle(cornerRadius: 28).fill(Color(.tertiarySystemFill)).frame(width: 140, height: 140)
                                    .overlay(Image(systemName: "photo.badge.plus").font(.largeTitle).foregroundStyle(Theme.accent))
                            }
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .accessibilityLabel(L("バッジの絵を選ぶ"))
                    .listRowBackground(Color.clear)
                }
                Section {
                    TextField(L("名前"), text: $name)
                    TextField(L("説明"), text: $about, axis: .vertical).lineLimit(2...6)
                } footer: {
                    if badge != nil { Text(L("もらった人の画面でも変わります。")) }
                }
            }
            .disabled(busy)
            .navigationTitle(badge == nil ? L("バッジを作る") : L("バッジを直す"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() }.disabled(busy) }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else { Button(badge == nil ? L("作る") : L("保存"), action: save).disabled(!ready) }
                }
            }
            .interactiveDismissDisabled(busy || picture != nil)
            .onAppear {
                if let badge, name.isEmpty { name = badge.name; about = badge.description }
            }
            .sheet(isPresented: $choosingDrawing) {
                DrawnPicturePicker { d in
                    // after this sheet is gone, so the crop screen can open
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
                        cropping = DrawRender.image(d, maxSide: CGFloat(Self.side), pixelSharp: true).cgImage.map { BadgeSource(image: $0) }
                    }
                }
                .environmentObject(model)
            }
            .fullScreenCover(item: $cropping) { s in
                SquareCropView(photo: s.image) { cut in
                    picture = cut
                    imageURL = nil
                    thumbURL = nil
                }
            }
        }
    }

    private func pickPhoto() {
        PhotoPicker.pickImage { raw, _ in
            Task {
                let photo = await Task.detached(priority: .userInitiated) { raw.flatMap { AttachmentTray.thumbnail($0, px: 2560)?.cgImage } }.value
                if let photo { error = nil; cropping = BadgeSource(image: photo) } else { error = L("読み込めませんでした") }
            }
        }
    }

    /// Lossless in between, so the only loss is WebP's.
    nonisolated private static func webp(_ image: UIImage, side: Int) throws -> (Data, Int) {
        let side = min(side, image.cgImage?.width ?? side)
        let fmt = UIGraphicsImageRendererFormat()
        fmt.scale = 1
        fmt.opaque = false
        let png = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: fmt).pngData { _ in
            image.draw(in: CGRect(x: 0, y: 0, width: side, height: side))
        }
        guard let made = ImageCompressor.compress(png, type: .png, level: .original) else { throw NosnyaError.Msg("画像を変換できませんでした") }
        return (made.0, side)
    }

    private func save() {
        busy = true
        error = nil
        let (engine, server) = (model.engine, settings.blossomServer)
        let (id, newName, newAbout) = (badge?.id, trimmed == badge?.name ? nil : trimmed, about == badge?.description ? nil : about)
        let picture = picture
        var (big, small) = (imageURL, thumbURL)
        Task {
            do {
                var urls: BadgePictureUrls?
                if let picture {
                    let (side, thumbSide) = (Self.side, Self.thumbSide)
                    let (full, thumb) = try await Task.detached(priority: .userInitiated) {
                        (try Self.webp(picture, side: side), try Self.webp(picture, side: thumbSide))
                    }.value
                    if big == nil { big = try await Self.upload(full.0, engine, server); imageURL = big }
                    if small == nil { small = try await Self.upload(thumb.0, engine, server); thumbURL = small }
                    urls = BadgePictureUrls(image: big ?? "", imageSide: UInt32(full.1), thumb: small ?? "", thumbSide: UInt32(thumb.1))
                    _ = await ImageLoader.waitUntilServed(small ?? "")
                }
                let draft = BadgeDraft(id: id, name: newName, description: newAbout, picture: urls)
                _ = try await Task.detached { try engine.saveBadge(draft: draft) }.value
                busy = false
                dismiss()
            } catch {
                busy = false
                self.error = error.message
            }
        }
    }

    nonisolated private static func upload(_ data: Data, _ engine: Engine, _ server: String) async throws -> String {
        try await Task.detached(priority: .userInitiated) { try engine.uploadMedia(data: data, mime: "image/webp", server: server).url }.value
    }
}

/// The square part of a picture that becomes the badge.
private struct SquareCropView: View {
    let photo: CGImage
    let done: (UIImage) -> Void
    @StateObject private var doc: DrawDocument
    @Environment(\.dismiss) private var dismiss

    init(photo: CGImage, done: @escaping (UIImage) -> Void) {
        self.photo = photo
        self.done = done
        _doc = StateObject(wrappedValue: {
            let d = DrawDocument(photo: photo, previous: nil)
            d.setCropAspect(.square)
            return d
        }())
    }

    var body: some View {
        NavigationStack {
            PhotoCropRepresentable(doc: doc, image: UIImage(cgImage: photo))
                .ignoresSafeArea(edges: .bottom)
                .navigationTitle(L("切り抜き"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) { Button(L("完了"), action: finish) }
                }
                .toolbarBackground(Color(.systemBackground), for: .navigationBar)
                .toolbarBackground(.visible, for: .navigationBar)
        }
        .presentationBackground(Color(.systemBackground))
    }

    private func finish() {
        let r = doc.cropOrFull.rect
        let side = min(Int(min(r.width, r.height).rounded()), photo.width, photo.height)
        let x = min(max(0, Int(r.minX.rounded())), photo.width - side), y = min(max(0, Int(r.minY.rounded())), photo.height - side)
        if let cut = photo.cropping(to: CGRect(x: x, y: y, width: side, height: side)) { done(UIImage(cgImage: cut)) }
        dismiss()
    }
}

/// Our own drawings: posted ones and drafts.
private struct DrawnPicturePicker: View {
    let done: (Drawing) -> Void
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var posted: [DrawingRow] = []
    @State private var drafts: [String] = []

    var body: some View {
        NavigationStack {
            ScrollView {
                if posted.isEmpty && drafts.isEmpty {
                    Text(L("描いた絵はまだありません")).font(.footnote).foregroundStyle(.secondary).padding(.top, 40)
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 100), spacing: 10)], spacing: 10) {
                    ForEach(drafts, id: \.self) { id in
                        Button { choose(DrawDrafts.load(id)) } label: { DraftThumb(id: id) }.accessibilityLabel(L("下書き"))
                    }
                    ForEach(posted, id: \.id) { row in
                        Button { choose(drawDecode(content: row.content)) } label: { DrawingThumb(content: row.content) }
                            .accessibilityLabel(row.title.isEmpty ? L("無題") : row.title)
                    }
                }
                .buttonStyle(.plain)
                .padding(16)
            }
            .background(Color(.secondarySystemBackground))
            .navigationTitle(L("描いた絵"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(L("キャンセル")) { dismiss() } } }
            .onAppear {
                drafts = DrawDrafts.list().map(\.id)
                posted = model.engine.drawings(section: "mine", limit: 120)
            }
        }
    }

    private func choose(_ d: Drawing?) {
        guard let d else { return }
        dismiss()
        done(d)
    }
}
