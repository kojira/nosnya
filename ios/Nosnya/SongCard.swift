import SwiftUI
import AVFoundation

/// One transport for all cards. A mixing thread keeps about half a second ahead,
/// and the render thread pulls from it, so main-thread stalls cannot cut the sound.
@MainActor final class SongPlayer: ObservableObject {
    static let shared = SongPlayer()
    @Published private(set) var owner: String?
    /// Levels of what is playing, for the song screen.
    let spectrum = SongSpectrum()
    private var engine: AVAudioEngine?
    private var stream: SongStream?
    private var audio: SongAudio?
    private var mixing = false
    private var generation = 0

    func progress(frames: UInt64) -> Double {
        guard frames > 0 else { return 0 }
        return Double(position(frames: frames)) / Double(frames)
    }

    /// Frame within one pass of a song `frames` long (a loop wraps around).
    func position(frames: UInt64) -> UInt64 {
        guard frames > 0, let stream else { return 0 }
        return stream.position % frames
    }

    /// Continues the current song from `frame`, under the same owner.
    func seek(to frame: UInt64) throws {
        guard let audio, let owner else { return }
        try play(audio, token: owner, from: frame, mixWithOthers: mixing)
    }

    func stop() {
        generation &+= 1
        owner = nil
        stream?.cancel()
        engine?.mainMixerNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
        stream = nil
        audio = nil
        spectrum.clear()
    }

    /// `from`: song frame to start at (0 = the beginning).
    func play(_ song: SongAudio, token: String, from frame: UInt64 = 0, mixWithOthers: Bool = false) throws {
        stop()
        try AVAudioSession.sharedInstance().setCategory(.playback, options: mixWithOthers ? [.mixWithOthers] : [])
        if frame == 0 { song.rewind() } else { song.seek(frame: frame) }
        guard let stream = SongStream(origin: min(frame, song.frameCount()), next: { song.nextChunk() }) else { return }
        let engine = AVAudioEngine()
        let format = AVAudioFormat(standardFormatWithSampleRate: 44100, channels: 1)!
        let source = Self.source(stream, format: format)
        engine.attach(source)
        engine.connect(source, to: engine.mainMixerNode, format: format)
        spectrum.listen(to: engine.mainMixerNode)
        try engine.start()
        self.engine = engine
        self.stream = stream
        self.audio = song
        mixing = mixWithOthers
        owner = token
        let ticket = generation
        stream.start { [weak self] in
            Task { @MainActor in
                // A late end of an earlier song must not stop the current one.
                guard let self, self.generation == ticket else { return }
                self.stop()
            }
        }
    }

    /// Render thread: copy from the ring only (no locks, allocation or Rust calls).
    /// Built outside the main actor so the block carries no main-actor isolation.
    private nonisolated static func source(_ stream: SongStream, format: AVAudioFormat) -> AVAudioSourceNode {
        AVAudioSourceNode(format: format) { _, _, count, list in
            if let data = UnsafeMutableAudioBufferListPointer(list).first?.mData?.assumingMemoryBound(to: Float.self) {
                song_ring_render(stream.ring, data, count)
            }
            return noErr
        }
    }
}

struct SongCard: View {
    var fixedID: String?
    var pubkey = ""
    var identifier = ""
    var relays: [String] = []
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @Environment(\.openNote) private var openNote
    @Environment(\.openProfile) private var openProfile
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var currentID: String?
    @State private var info: SongInfo?
    @State private var waited = false
    @State private var studio = false
    private var playing: Bool { player.owner == token }

    var body: some View {
        HStack(spacing: 10) {
            if let audio = info?.audio {
                Button {
                    if playing { player.stop() }
                    else {
                        do { try player.play(audio, token: token) }
                        catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
                    }
                } label: {
                    Image(systemName: playing ? "stop.circle.fill" : "play.circle.fill")
                        .font(.system(size: 36)).foregroundStyle(Theme.accent).frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
            } else {
                Image(systemName: "music.note").frame(width: 44).foregroundStyle(.secondary)
            }
            if info?.audio != nil {
                Button { studio = true } label: { Image(systemName: "music.note.list") }
                    .buttonStyle(.borderless).accessibilityLabel("作曲")
            }
            VStack(alignment: .leading, spacing: 3) {
                Text("sfx-song").font(.caption2.bold()).foregroundStyle(.secondary)
                if let info {
                    Text(info.title).font(.subheadline.bold()).lineLimit(2).contentShape(Rectangle()).zIndex(1)
                    if info.pubkey.isEmpty { Text(info.author).font(.caption).lineLimit(1) }
                    else { AuthorName(info.author, pubkey: info.pubkey).font(.caption).lineLimit(1) }
                    if let audio = info.audio {
                        HStack(spacing: 5) {
                            Text(L("%@ BPM · %@ · %@ トラック", info.bpm.formatted(), duration(info.seconds), info.tracks))
                            if info.looping { Image(systemName: "repeat").accessibilityLabel("ループ") }
                        }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        if playing {
                            SongLyricsLine(lines: info.lyrics, bpm: info.bpm,
                                           lyricist: info.lyricist != info.pubkey ? info.lyricistName : nil,
                                           active: true) { player.position(frames: audio.frameCount()) }
                        } else if !info.lyrics.isEmpty {
                            HStack(spacing: 3) {
                                Image(systemName: "text.quote")
                                Text(info.lyricist != info.pubkey && !info.lyricistName.isEmpty ? L("歌詞：%@", info.lyricistName) : L("歌詞つき"))
                            }.font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                        }
                    } else {
                        Text(info.withdrawn ? L("取り下げられています") : L("再生できません")).font(.caption)
                    }
                } else {
                    Text(waited ? L("曲が見つかりません") : L("曲を読み込み中")).font(.caption)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { if fixedID == nil, let currentID { openNote(currentID) } }
        }
        .sheet(isPresented: $studio) {
            if let currentID {
                NavigationStack { StudioDetail(id: currentID).toolbar { Button("完了") { studio = false } } }
                    // Close the sheet first, then push the profile in the screen below.
                    .environment(\.openProfile, OpenProfileAction { pk in
                        studio = false
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { openProfile(pk) }
                    })
            }
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
        .foregroundStyle(.primary)
        .fixedSize(horizontal: false, vertical: true)
        .onAppear {
            if fixedID == nil { model.engine.openSong(token: token, pubkey: pubkey, identifier: identifier, relays: relays) }
            reload()
        }
        .onChange(of: model.tick) { _, _ in reload() }
        .onChange(of: phase) { _, p in if p != .active && playing { player.stop() } }
        .onDisappear {
            if playing { player.stop() }
            if fixedID == nil { model.engine.closeSong(token: token) }
        }
        .task {
            try? await Task.sleep(for: .seconds(10))
            if !Task.isCancelled { waited = true }
        }
    }

    private func duration(_ seconds: Double) -> String {
        let n = Int(seconds.rounded(.up))
        return String(format: "%d:%02d", n / 60, n % 60)
    }

    private func reload() {
        guard let id = fixedID ?? model.engine.latestSong(pubkey: pubkey, identifier: identifier) else { return }
        if id != currentID || (info?.withdrawn == false && !model.engine.deletedAmong(ids: [id]).isEmpty) {
            if playing { player.stop() }
            currentID = id
            info = model.engine.songInfo(id: id)
        }
    }
}
