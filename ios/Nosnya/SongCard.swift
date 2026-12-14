import SwiftUI
import AVFoundation

/// One transport for all cards. Queue only three short chunks, even for long songs.
@MainActor final class SongPlayer: ObservableObject {
    static let shared = SongPlayer()
    @Published private(set) var owner: String?
    private var engine: AVAudioEngine?
    private var node: AVAudioPlayerNode?
    private var generation = 0
    private var queued = 0

    func progress(frames: UInt64) -> Double {
        guard frames > 0, let node, let time = node.lastRenderTime,
              let t = node.playerTime(forNodeTime: time), t.sampleTime > 0 else { return 0 }
        return Double(UInt64(t.sampleTime) % frames) / Double(frames)
    }

    func stop() {
        generation &+= 1
        owner = nil
        node?.stop()
        engine?.stop()
        node = nil
        engine = nil
        queued = 0
    }

    func play(_ song: SongAudio, token: String, mixWithOthers: Bool = false) throws {
        stop()
        try AVAudioSession.sharedInstance().setCategory(.playback, options: mixWithOthers ? [.mixWithOthers] : [])
        let engine = AVAudioEngine()
        let node = AVAudioPlayerNode()
        let format = AVAudioFormat(standardFormatWithSampleRate: 44100, channels: 1)!
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
        try engine.start()
        self.engine = engine
        self.node = node
        owner = token
        song.rewind()
        for _ in 0..<3 { enqueue(song, on: node, format: format) }
        node.play()
    }

    private func enqueue(_ song: SongAudio, on node: AVAudioPlayerNode, format: AVAudioFormat) {
        let samples = song.nextChunk()
        guard !samples.isEmpty, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)),
              let data = buffer.floatChannelData else {
            if queued == 0 { stop() }
            return
        }
        buffer.frameLength = buffer.frameCapacity
        samples.withUnsafeBufferPointer { data[0].update(from: $0.baseAddress!, count: $0.count) }
        queued += 1
        let ticket = generation
        node.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            Task { @MainActor in
                // A delayed completion after switching songs must not restart the old one.
                guard let self, self.generation == ticket, let node = self.node else { return }
                self.queued -= 1
                self.enqueue(song, on: node, format: format)
            }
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
                    Text(info.title).font(.subheadline.bold()).lineLimit(2)
                    Text(info.author).font(.caption).lineLimit(1)
                    if info.audio != nil {
                        HStack(spacing: 5) {
                            Text(L("%@ BPM · %@ · %@ トラック", info.bpm.formatted(), duration(info.seconds), info.tracks))
                            if info.looping { Image(systemName: "repeat").accessibilityLabel("ループ") }
                        }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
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
            if let currentID { NavigationStack { StudioDetail(id: currentID).toolbar { Button("完了") { studio = false } } } }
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
