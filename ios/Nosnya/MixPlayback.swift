import SwiftUI

/// Only start audio from an explicit user gesture. Drive animation from the audio
/// render clock so interruption, buffering and loops cannot drift from the song.
struct MixPlayback: View {
    let scenes: [SongScene]
    let song: String
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var loaded: [LoadedScene] = []
    @State private var frames: UInt64 = 0
    @State private var barFrames: Double = 1
    @State private var animated = false
    @State private var music: StudioVersion?
    @State private var version: UInt64 = 0
    private var playing: Bool { player.owner == token }

    /// One drawing linked from either side, shown for the whole song.
    init(art: String?, song: String) {
        self.init(scenes: art.map { [SongScene(art: $0, bar: 0, available: true)] } ?? [], song: song)
    }
    init(scenes: [SongScene], song: String) {
        self.scenes = scenes
        self.song = song
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !loaded.isEmpty, music != nil {
                SwiftUI.TimelineView(.animation(minimumInterval: 1 / 30, paused: !playing)) { _ in
                    let frame = playing ? player.progress(frames: frames) * Double(frames) : 0
                    let index = playing ? sceneIndex(at: frame) : 0
                    let scene = loaded[index]
                    VStack(alignment: .leading, spacing: 6) {
                        ZStack {
                            sceneView(scene, index: index, frame: frame)
                                .id(index)
                                .transition(.opacity)
                        }
                        .animation(.easeInOut(duration: 0.3), value: index)
                        .aspectRatio(1, contentMode: .fit)
                        .background(Color.white)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                        .zIndex(1)
                        HStack {
                            if let drawing = scene.drawing {
                                AuthorName(name: drawing.author, pubkey: drawing.pubkey) { Label(drawing.author, systemImage: "paintbrush") }.font(.caption)
                            }
                            Spacer()
                            if loaded.count > 1 {
                                Text(L("シーン %@/%@", index + 1, loaded.count)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            if let music {
                HStack {
                    if loaded.contains(where: { $0.drawing != nil }) {
                        Button(playing && animated ? L("停止") : L("描き順と再生")) { play(music, animate: true) }
                    }
                    Button(playing && !animated ? L("停止") : L("曲を再生")) { play(music, animate: false) }
                    AuthorName(name: music.author, pubkey: music.owner) { Label(music.author, systemImage: "music.note") }.font(.caption).lineLimit(1)
                }.buttonStyle(.bordered)
            }
        }
        .showsPosts([song] + scenes.map(\.art))
        .onCoreChange { version = model.engine.creativeVersion() }
        .task(id: "\(version):\(scenes.map { "\($0.art)@\($0.bar)\($0.available)" }):\(song)") {
            let engine = model.engine, source = scenes, id = song
            let result = await Task.detached { () -> (StudioVersion?, [LoadedScene]) in
                let music = engine.scoreHistory(id: id).last
                let loaded = source.map { scene -> LoadedScene in
                    guard scene.available, let row = engine.pinnedDrawing(id: scene.art),
                          let drawing = engine.drawingMerged(address: row.address),
                          engine.pinnedDrawing(id: scene.art) != nil else { return LoadedScene(bar: Int(scene.bar), drawing: nil) }
                    return LoadedScene(bar: Int(scene.bar), drawing: (row.author, row.pubkey, drawing, DrawRender.steps(drawing)))
                }
                return (music, loaded)
            }.value
            guard !Task.isCancelled else { return }
            music = result.0; loaded = result.1
            if music == nil { stop() }
        }
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onDisappear { stop() }
    }

    @ViewBuilder private func sceneView(_ scene: LoadedScene, index: Int, frame: Double) -> some View {
        if let drawing = scene.drawing {
            let progress = playing && animated ? sceneProgress(index, frame: frame) : 1
            let pos = progress * Double(drawing.steps)
            DrawingFrame(drawing: drawing.content, upTo: Int(pos), partial: CGFloat(pos - floor(pos)))
        } else {
            Label("絵が見つかりません", systemImage: "photo.badge.exclamationmark")
                .font(.footnote).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity).background(Color(.secondarySystemBackground))
        }
    }

    /// The scene in force at `frame`; before the first scene's bar, the first one is shown.
    private func sceneIndex(at frame: Double) -> Int {
        let bar = Int(frame / barFrames)
        return loaded.lastIndex { $0.bar <= bar } ?? 0
    }
    /// Each scene draws in stroke order over its own bars, up to the next scene or the end of the song.
    private func sceneProgress(_ index: Int, frame: Double) -> Double {
        let start = Double(loaded[index].bar) * barFrames
        let end = index + 1 < loaded.count ? Double(loaded[index + 1].bar) * barFrames : Double(frames)
        guard end > start else { return 1 }
        return min(1, max(0, (frame - start) / (end - start)))
    }
    private func stop() { if playing { player.stop() } }
    private func play(_ item: StudioVersion, animate: Bool) {
        if playing && animated == animate { stop(); return }
        guard let audio = auditionScore(score: item.score) else { return }
        let body = (try? JSONSerialization.jsonObject(with: Data(item.score.utf8))) as? [String: Any]
        let bpm = (body?["bpm"] as? Double) ?? 120
        animated = animate; frames = audio.frameCount(); barFrames = 4 * 60 / bpm * 44100
        do { try player.play(audio, token: token) }
        catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
    }
}

private struct LoadedScene {
    let bar: Int
    let drawing: (author: String, pubkey: String, content: Drawing, steps: Int)?
}

/// Small finished image of a pinned drawing version, for the composer's scene strip.
struct SceneThumb: View {
    let id: String
    @EnvironmentObject private var model: AppModel
    @State private var image: UIImage?
    @State private var missing = false
    var body: some View {
        ZStack {
            Color.white
            if let image { Image(uiImage: image).resizable().interpolation(.none).scaledToFit() }
            else if missing { Image(systemName: "photo.badge.exclamationmark").foregroundStyle(.secondary) }
        }
        .task(id: id) {
            let engine = model.engine, source = id
            image = await Task.detached {
                guard let row = engine.pinnedDrawing(id: source), let drawing = engine.drawingMerged(address: row.address),
                      engine.pinnedDrawing(id: source) != nil else { return nil as UIImage? }
                return DrawRender.image(drawing, maxSide: 160, pixelSharp: true)
            }.value
            missing = image == nil
        }
    }
}
