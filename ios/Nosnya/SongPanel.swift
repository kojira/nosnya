import SwiftUI

/// Notes of an sfx-song score for the overview roll, in beats.
struct SongRollNotes {
    struct Note { let track: Int; let start: Double; let length: Double; let pitch: Double }
    var notes: [Note] = []
    var beats: Double = 0
    var bpm: Double = 120
    var low: Double = 60
    var high: Double = 72

    init(score: String) {
        guard let body = (try? JSONSerialization.jsonObject(with: Data(score.utf8))) as? [String: Any] else { return }
        bpm = min(300, max(40, body["bpm"] as? Double ?? 120))
        for (index, track) in ((body["tracks"] as? [[String: Any]]) ?? []).prefix(8).enumerated() {
            let noise = track["wave"] as? String == "noise"
            var beat = 0.0
            for case let step as [Any] in (track["steps"] as? [Any]) ?? [] where step.count == 2 {
                guard let length = (step[1] as? Double).map({ min(32, max(0.01, $0)) }) else { continue }
                if let pitch = Self.pitch(step[0]), pitch > 0 || noise {
                    notes.append(Note(track: index, start: beat, length: length, pitch: noise ? -1 : pitch))
                }
                beat += length
            }
            beats = max(beats, beat)
        }
        let pitches = notes.map(\.pitch).filter { $0 >= 0 }
        if let lo = pitches.min(), let hi = pitches.max() { low = lo - 1; high = max(hi + 1, lo + 12) }
    }

    /// MIDI number of a step's pitch (Hz or a note name); 0 for a rest.
    private static func pitch(_ value: Any) -> Double? {
        if let hz = value as? Double { return hz == 0 ? 0 : (hz > 0 ? 69 + 12 * log2(hz / 440) : nil) }
        guard let name = value as? String, let letter = name.first,
              let base = ["C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11][String(letter)] else { return nil }
        var rest = name.dropFirst(), semi = base
        if rest.first == "#" { semi += 1; rest = rest.dropFirst() } else if rest.first == "b" { semi -= 1; rest = rest.dropFirst() }
        return Int(rest).map { Double(12 * ($0 + 1) + semi) }
    }
}

/// Colour of a track in the roll.
private func trackColor(_ index: Int) -> Color {
    [Theme.accent, .orange, .teal, .pink, .green, .yellow, .blue, .red][index % 8]
}

/// Band levels of the playing song as bars, low notes on the left; low bars while stopped.
struct SpectrumBars: View {
    let active: Bool
    private let spectrum = SongPlayer.shared.spectrum

    var body: some View {
        SwiftUI.TimelineView(.animation(minimumInterval: 1 / 30, paused: !active)) { _ in
            let levels = active ? spectrum.levels(at: ProcessInfo.processInfo.systemUptime) : []
            Canvas { ctx, size in
                let count = SongSpectrum.bands, gap: CGFloat = 3
                let width = (size.width - gap * CGFloat(count - 1)) / CGFloat(count)
                let shading = GraphicsContext.Shading.linearGradient(
                    Gradient(colors: [Theme.accent.opacity(0.35), Theme.accent]),
                    startPoint: CGPoint(x: 0, y: size.height), endPoint: .zero)
                for b in 0..<count {
                    let level = CGFloat(b < levels.count ? levels[b] : 0)
                    let height = max(3, level * size.height)
                    let rect = CGRect(x: CGFloat(b) * (width + gap), y: size.height - height, width: width, height: height)
                    ctx.fill(Path(roundedRect: rect, cornerRadius: min(2, width / 2)), with: shading)
                }
            }
        }
        .frame(height: 64)
        .accessibilityElement()
        .accessibilityLabel(L("音の大きさの表示"))
        .accessibilityAddTraits(.isImage)
    }
}

/// The whole song as a small piano roll, coloured by track, with a line at `progress` (0...1).
struct SongRollOverview: View {
    let roll: SongRollNotes
    let active: Bool
    let progress: () -> Double

    var body: some View {
        SwiftUI.TimelineView(.animation(minimumInterval: 1 / 30, paused: !active)) { _ in
            let at = progress()
            Canvas { ctx, size in
                guard roll.beats > 0 else { return }
                let row = size.height / CGFloat(roll.high - roll.low + 1)
                for n in roll.notes {
                    let y = n.pitch < 0 ? size.height - row : size.height - CGFloat(n.pitch - roll.low + 1) * row
                    let rect = CGRect(x: CGFloat(n.start / roll.beats) * size.width, y: y,
                                      width: max(1, CGFloat(n.length / roll.beats) * size.width - 0.5), height: max(1.5, row))
                    ctx.fill(Path(rect), with: .color(trackColor(n.track).opacity(n.pitch < 0 ? 0.5 : 0.9)))
                }
                let x = CGFloat(at) * size.width
                ctx.fill(Path(CGRect(x: x - 0.75, y: 0, width: 1.5, height: size.height)), with: .color(.primary))
            }
        }
        .frame(height: 72)
        .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 6))
        .accessibilityHidden(true)
    }
}

/// Elapsed / total time, a seek slider and a large play / stop button.
struct SongTransport: View {
    let frames: UInt64
    let playing: Bool
    /// frame shown while stopped (where playback will start)
    let resting: UInt64
    let seek: (UInt64) -> Void
    let toggle: () -> Void
    @ObservedObject private var player = SongPlayer.shared
    @State private var dragging: Double?
    @State private var editing = false

    var body: some View {
        VStack(spacing: 8) {
            SwiftUI.TimelineView(.animation(minimumInterval: 0.2, paused: !playing)) { _ in
                let now = playing ? player.position(frames: frames) : resting
                let fraction = dragging ?? (frames > 0 ? Double(now) / Double(frames) : 0)
                VStack(spacing: 2) {
                    // a drag seeks when it ends; other changes (VoiceOver) seek at once
                    Slider(value: Binding(get: { fraction }, set: { v in
                        dragging = v
                        if !editing { finish() }
                    }), in: 0...1) { now in
                        editing = now
                        if !now { finish() }
                    }
                    .tint(Theme.accent)
                    .accessibilityLabel(L("再生位置"))
                    .accessibilityValue(L("%@ / %@", clock(fraction * Double(frames)), clock(Double(frames))))
                    HStack {
                        Text(clock(fraction * Double(frames)))
                        Spacer()
                        Text(clock(Double(frames)))
                    }.font(.caption.monospacedDigit()).foregroundStyle(.secondary).accessibilityHidden(true)
                }
            }
            Button(action: toggle) {
                Image(systemName: playing ? "stop.circle.fill" : "play.circle.fill")
                    .font(.system(size: 64)).foregroundStyle(Theme.accent)
            }
            .buttonStyle(.plain)
            .disabled(frames == 0)
            .accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
        }
    }

    private func finish() {
        guard let d = dragging else { return }
        dragging = nil
        seek(UInt64(d * Double(frames)))
    }

    private func clock(_ frame: Double) -> String {
        let n = Int(frame / 44100)
        return String(format: "%d:%02d", n / 60, n % 60)
    }
}
