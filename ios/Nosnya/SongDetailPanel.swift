import SwiftUI

/// Top of the song screen: levels and the whole score sharing the height left over,
/// the transport and the song's facts for the chosen version. Choosing another version
/// while playing keeps it playing.
struct SongDetailPanel: View {
    let version: StudioVersion
    /// the root version when this one builds on others (a fork)
    let origin: StudioVersion?
    let token: String
    /// shown under the facts (the original is missing)
    var note: String?
    @EnvironmentObject private var model: AppModel
    @ObservedObject private var player = SongPlayer.shared
    @State private var audio: SongAudio?
    @State private var roll = SongRollNotes(score: "")
    @State private var resting: UInt64 = 0
    @State private var lyrics: [LyricLine] = []
    private var playing: Bool { player.owner == token }
    private var frames: UInt64 { audio?.frameCount() ?? 0 }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            GeometryReader { g in
                // the levels get the larger share; the roll about two thirds of theirs
                let levels = max(0, (g.size.height - 10) / 1.65)
                VStack(spacing: 10) {
                    SpectrumView(active: playing, toggle: toggle).frame(height: levels)
                    SongRollOverview(roll: roll, active: playing) {
                        guard frames > 0 else { return 0 }
                        return Double(playing ? player.position(frames: frames) : resting) / Double(frames)
                    }
                    .frame(height: max(0, g.size.height - 10 - levels))
                }
            }
            SongTransport(frames: frames, playing: playing, resting: resting, seek: seek, toggle: toggle)
            SongLyricsLine(lines: lyrics, bpm: roll.bpm,
                           lyricist: version.lyricist != version.owner ? version.lyricistName : nil,
                           active: playing) { playing ? player.position(frames: frames) : resting }
            facts
        }
        .task(id: version.id) {
            let score = version.score
            let loaded = await Task.detached { (auditionScore(score: score), SongRollNotes(score: score), scoreLyrics(score: score)) }.value
            guard !Task.isCancelled else { return }
            let at = playing ? player.position(frames: frames) : resting
            audio = loaded.0; roll = loaded.1; lyrics = loaded.2
            let same = frames > 0 ? at % frames : 0
            resting = same
            // another version chosen while playing: carry on with it from the same place
            if playing { start(from: same) }
        }
    }

    private var facts: some View {
        VStack(alignment: .leading, spacing: 4) {
            AuthorName(version.author, pubkey: version.owner).font(.subheadline)
            HStack(spacing: 5) {
                Text(L("%@ BPM · %@ · %@ トラック", roll.bpm.formatted(), clock(Double(frames)), version.count))
                if isLooping { Image(systemName: "repeat").accessibilityLabel("ループ") }
            }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            if !version.tags.isEmpty {
                Text(version.tags.map { "#" + $0 }.joined(separator: " ")).font(.caption).foregroundStyle(Theme.accent).lineLimit(1)
            }
            if let origin {
                HStack(spacing: 4) {
                    Text(L("元の曲：%@", origin.title))
                    AuthorName(origin.author, pubkey: origin.owner)
                }.font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            if let note { Text(note).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
        }
        .lineLimit(1)
    }

    private var isLooping: Bool {
        ((try? JSONSerialization.jsonObject(with: Data(version.score.utf8))) as? [String: Any])?["loop"] as? Bool ?? false
    }

    private func clock(_ frame: Double) -> String {
        let n = Int((frame / 44100).rounded(.up))
        return String(format: "%d:%02d", n / 60, n % 60)
    }

    private func toggle() {
        if playing { resting = player.position(frames: frames); player.stop(); return }
        start(from: resting >= frames ? 0 : resting)
    }

    private func seek(_ frame: UInt64) {
        // `resting` may still read as its old value here
        let target = min(frame, frames > 0 ? frames - 1 : 0)
        resting = target
        if playing { start(from: target) }
    }

    private func start(from frame: UInt64) {
        guard let audio else { return }
        do { try player.play(audio, token: token, from: frame) }
        catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
    }
}

/// Reactions to a work (song or drawing version): chips, and ＋ to pick an emoji.
/// Counts join reactions naming the version and those naming the work's address.
struct WorkReactions: View {
    let id: String
    let author: String
    var compact = false
    /// chips in one row that scrolls sideways, the add button outside it
    var scrolls = false
    @EnvironmentObject private var model: AppModel
    @State private var reactions: [ReactionCount] = []
    @State private var version: UInt64 = 0

    var body: some View {
        HStack(alignment: .center, spacing: 6) {
            if compact {
                ForEach(reactions.prefix(4), id: \.key) { r in ReactionChip(r: r, noteId: id, author: author) }
            } else if scrolls {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(reactions.prefix(24), id: \.key) { r in ReactionChip(r: r, noteId: id, author: author) }
                    }
                }
                .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
            } else {
                ReactionChips(reactions: reactions, noteId: id, author: author)
            }
            if model.npub != nil, model.engine.signerKind() != "readonly" {
                Button { model.reactionTarget = ReactionTarget(noteId: id, author: author) } label: {
                    Image(systemName: "face.smiling").font(.system(size: compact ? 15 : 18)).foregroundStyle(.secondary)
                        .frame(minWidth: 32, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L("リアクションを付ける"))
            }
        }
        .onChange(of: model.tick) { _, _ in version = model.engine.reactionsVersion() }
        .task(id: "\(id):\(version)") {
            let engine = model.engine, target = id
            let found = await Task.detached { engine.workReactions(ids: [target])[target] ?? [] }.value
            guard !Task.isCancelled else { return }
            if found != reactions { reactions = found }
        }
    }
}
