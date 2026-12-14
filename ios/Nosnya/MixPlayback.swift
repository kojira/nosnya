import SwiftUI

/// Only start audio from an explicit user gesture. Drive animation from the audio
/// render clock so interruption, buffering and loops cannot drift from the song.
struct MixPlayback: View {
    let art: String?
    let song: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var drawing: Drawing?
    @State private var steps = 0
    @State private var frames: UInt64 = 0
    @State private var animated = false
    @State private var author = ""
    @State private var music: StudioVersion?
    @State private var version: UInt64 = 0
    private var playing: Bool { player.owner == token }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let drawing, music != nil {
                SwiftUI.TimelineView(.animation(minimumInterval: 1 / 30, paused: !playing || !animated)) { _ in
                    let progress = playing && animated ? player.progress(frames: frames) : 1
                    let pos = progress * Double(steps)
                    DrawingFrame(drawing: drawing, upTo: Int(pos), partial: CGFloat(pos - floor(pos)))
                }
                .aspectRatio(CGFloat(drawing.width) / CGFloat(max(1, drawing.height)), contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                Label(author, systemImage: "paintbrush").font(.caption)
            }
            if let music {
                HStack {
                    if art != nil, drawing != nil {
                        Button(playing && animated ? L("停止") : L("描き順と再生")) { play(music, animate: true) }
                    }
                    Button(playing && !animated ? L("停止") : L("曲を再生")) { play(music, animate: false) }
                    Label(music.author, systemImage: "music.note").font(.caption).lineLimit(1)
                }.buttonStyle(.bordered)
            }
        }
        .onChange(of: model.tick) { _, _ in version = model.engine.creativeVersion() }
        .task(id: "\(version):\(art ?? ""):\(song)") {
            let engine = model.engine, source = art, id = song
            let result = await Task.detached { () -> (StudioVersion?, String, Drawing?) in
                let music = engine.scoreHistory(id: id).last
                guard let source else { return (music, "", nil) }
                guard let row = engine.pinnedDrawing(id: source), let drawing = engine.drawingMerged(address: row.address),
                      engine.pinnedDrawing(id: source) != nil else { return (nil, "", nil) }
                return (music, row.author, drawing)
            }.value
            guard !Task.isCancelled else { return }
            music = result.0; author = result.1; drawing = result.2
            steps = result.2.map { DrawRender.steps($0) } ?? 0
            if music == nil { stop() }
        }
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onDisappear { stop() }
    }
    private func stop() { if playing { player.stop() } }
    private func play(_ item: StudioVersion, animate: Bool) {
        if playing && animated == animate { stop(); return }
        guard let audio = auditionScore(score: item.score) else { return }
        animated = animate; frames = audio.frameCount()
        do { try player.play(audio, token: token) }
        catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
    }
}

struct StudioArtPreview: View {
    let id: String
    @EnvironmentObject private var model: AppModel
    @State private var image: UIImage?
    @State private var expanded = false
    var body: some View {
        Button { expanded = true } label: {
            if let image { Image(uiImage: image).resizable().scaledToFit().frame(width: 36, height: 32) }
            else { Image(systemName: "photo.badge.exclamationmark") }
        }.disabled(image == nil).accessibilityLabel("絵")
        .sheet(isPresented: $expanded) {
            if let image { Image(uiImage: image).resizable().scaledToFit() }
        }.task(id: id) {
            let engine = model.engine, source = id
            image = await Task.detached {
                guard let row = engine.pinnedDrawing(id: source), let drawing = engine.drawingMerged(address: row.address),
                      engine.pinnedDrawing(id: source) != nil else { return nil as UIImage? }
                return DrawRender.image(drawing, maxSide: 680)
            }.value
        }
    }
}
