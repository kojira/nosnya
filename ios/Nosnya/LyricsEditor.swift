import SwiftUI

/// Timed lyrics for a score (JP-08). Write or paste the lyrics, one line per row
/// (an empty row clears the lyrics there), then play the song and tap
/// "Next line" as each line starts. Beats snap to a quarter beat and can be
/// nudged by a quarter beat afterwards. Rows without a time are not kept.
struct LyricsEditor: View {
    @Binding var lyrics: [StudioLyric]
    let score: StudioScore
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var model: AppModel
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var text = ""
    @State private var beats: [Double?] = []
    @State private var cursor = 0
    @State private var audio: SongAudio?
    @State private var message: String?
    private var playing: Bool { player.owner == token }
    private var lines: [String] {
        var rows = text.components(separatedBy: "\n")
        while rows.last?.isEmpty == true { rows.removeLast() }
        return rows
    }
    private var lastBeat: Double { Double(score.bars * 4) }

    var body: some View {
        NavigationStack {
            VStack(spacing: 8) {
                TextEditor(text: $text)
                    .font(.callout).frame(minHeight: 90, maxHeight: 150)
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(.separator)))
                    .overlay(alignment: .topLeading) {
                        if text.isEmpty {
                            Text("歌詞を1行ずつ書くか貼り付けます").foregroundStyle(.tertiary).padding(8).allowsHitTesting(false)
                        }
                    }
                controls
                List {
                    ForEach(Array(lines.enumerated()), id: \.offset) { i, line in row(i, line) }
                }
                .listStyle(.plain)
                Text(message ?? L("曲を流しながら、各行の始まりで「次の行」をタップします。時刻のない行は保存されません。"))
                    .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .navigationTitle("歌詞").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("完了") { commit(); dismiss() } }
            }
        }
        .onAppear(perform: load)
        .onChange(of: text) { _, _ in fit() }
        .onDisappear { if playing { player.stop() } }
    }

    private var controls: some View {
        HStack(spacing: 10) {
            Button { playing ? player.stop() : play(from: 0) } label: {
                Image(systemName: playing ? "stop.circle.fill" : "play.circle.fill").font(.title)
            }.accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
            Button("最初から") { cursor = 0; beats = beats.map { _ in nil }; play(from: 0) }
                .disabled(lines.isEmpty)
            Spacer()
            Button { mark() } label: { Label("次の行", systemImage: "arrow.down.to.line").frame(minHeight: 36) }
                .buttonStyle(.borderedProminent).tint(Theme.accent)
                .disabled(!playing || cursor >= lines.count)
        }
    }

    private func row(_ i: Int, _ line: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(Theme.accent).opacity(i == cursor ? 1 : 0)
            Text(line.isEmpty ? L("（消す）") : line).foregroundStyle(line.isEmpty ? .secondary : .primary).lineLimit(1)
            Spacer()
            if let beat = beats[safe: i] ?? nil {
                Button { nudge(i, -0.25) } label: { Image(systemName: "minus.circle") }.buttonStyle(.borderless)
                    .accessibilityLabel(L("早くする"))
                Text(position(beat)).font(.caption.monospacedDigit()).frame(minWidth: 64)
                Button { nudge(i, 0.25) } label: { Image(systemName: "plus.circle") }.buttonStyle(.borderless)
                    .accessibilityLabel(L("遅くする"))
            } else {
                Text("—").foregroundStyle(.tertiary).frame(minWidth: 64)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { cursor = i }
    }

    /// "bar:beat", both counted from 1 (a quarter beat shows as .25).
    private func position(_ beat: Double) -> String {
        let bar = Int(beat / 4) + 1
        return L("%@小節 %@拍", bar, (beat.truncatingRemainder(dividingBy: 4) + 1).formatted())
    }

    private func load() {
        text = lyrics.map(\.text).joined(separator: "\n")
        beats = lyrics.map(\.beat)
        cursor = 0
        let full = 0..<(score.bars * StudioTime.bar)
        audio = score.wire(preview: full).flatMap { auditionScore(score: $0) }
    }

    /// Keep one time per row when rows are added or removed.
    private func fit() {
        let n = lines.count
        beats = Array(beats.prefix(n)) + Array(repeating: nil, count: max(0, n - beats.count))
        cursor = min(cursor, n)
    }

    private func play(from frame: UInt64) {
        guard let audio else { return }
        do { try player.play(audio, token: token, from: frame, mixWithOthers: true) }
        catch { message = L("曲を再生できません：%@", error.localizedDescription) }
    }

    /// The line at the cursor starts now (a quarter beat grid, after the line before).
    private func mark() {
        guard let audio, cursor < lines.count else { return }
        let frame = player.position(frames: audio.frameCount())
        var beat = (Double(frame) / 44100 * score.bpm / 60 * 4).rounded() / 4
        if let before = beats.prefix(cursor).compactMap({ $0 }).last { beat = max(beat, before + 0.25) }
        guard beat <= lastBeat else { message = L("曲の終わりを過ぎています"); return }
        beats[cursor] = beat
        // later rows timed before this one are timed again
        for j in beats.indices where j > cursor { if let b = beats[j], b <= beat { beats[j] = nil } }
        cursor += 1
    }

    private func nudge(_ i: Int, _ by: Double) {
        guard let beat = beats[i] else { return }
        let low = beats.prefix(i).compactMap { $0 }.last.map { $0 + 0.25 } ?? 0
        let high = beats.suffix(from: i + 1).compactMap { $0 }.first.map { $0 - 0.25 } ?? lastBeat
        beats[i] = min(max(beat + by, low), high)
    }

    private func commit() {
        let limit = StudioScore.maxLyricCharacters
        lyrics = zip(lines, beats).compactMap { line, beat in
            beat.map { StudioLyric(beat: $0, text: String(line.filter { !$0.isNewline }.prefix(limit))) }
        }
        .prefix(StudioScore.maxLyrics).map { $0 }
    }
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
