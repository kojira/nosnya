import SwiftUI

/// Notes of an sfx-song score for the overview roll, in beats.
struct SongRollNotes {
    struct Note { let track: Int; let start: Double; let length: Double; let pitch: Double }
    /// tells one loaded score from another
    let id = UUID()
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

    /// Where a note sits in a picture of the whole song; noise runs along the bottom.
    func rect(_ n: Note, in size: CGSize) -> CGRect {
        guard beats > 0 else { return .zero }
        let row = size.height / CGFloat(high - low + 1)
        let y = n.pitch < 0 ? size.height - row : size.height - CGFloat(n.pitch - low + 1) * row
        return CGRect(x: CGFloat(n.start / beats) * size.width, y: y,
                      width: max(1, CGFloat(n.length / beats) * size.width - 0.5), height: max(1.5, row - 0.5))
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

/// The whole song as a piano roll, coloured by track, with a glowing line at `progress`
/// (0...1); notes under the line light up while they sound.
struct SongRollOverview: View {
    let roll: SongRollNotes
    let active: Bool
    let progress: () -> Double
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark, roll = roll, active = active
        let colors = (0..<8).map { Ink(trackColor($0), dark: dark) }
        let lineColor = Ink(dark ? .white : Theme.accent, dark: dark)
        SongPicture(rate: active ? 30 : 0, backdropKey: "\(roll.id) \(dark)", backdrop: { pen, size in
            for n in roll.notes {
                let rect = roll.rect(n, in: size)
                pen.fill(Path(roundedRect: rect, cornerRadius: min(1.5, rect.height / 2)),
                         with: .color(colors[n.track % 8].opacity(n.pitch < 0 ? 0.4 : 0.72)))
            }
        }) {
            let at = progress()
            return { pen, size in
                guard roll.beats > 0 else { return }
                let beat = at * roll.beats
                var lit: [(CGRect, Ink)] = []
                if active {
                    for n in roll.notes where n.start <= beat && beat < n.start + n.length {
                        let rect = roll.rect(n, in: size), color = colors[n.track % 8]
                        pen.fill(Path(roundedRect: rect, cornerRadius: min(1.5, rect.height / 2)), with: .color(color))
                        lit.append((rect, color))
                    }
                }
                let line = Path(CGRect(x: CGFloat(at) * size.width - 0.75, y: 0, width: 1.5, height: size.height))
                SpectrumDraw.glowing(pen, SpectrumPalette(dark: dark), radius: 5) { c, spread in
                    for (rect, color) in lit {
                        c.fill(Path(roundedRect: rect.insetBy(dx: -1, dy: -1), cornerRadius: 2), with: .color(color), spread: spread)
                    }
                    c.fill(line, with: .color(lineColor), spread: spread)
                }
            }
        }
        .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .accessibilityHidden(true)
    }
}

/// One row: a play / stop button at the left end, elapsed time, the seek slider, total time.
struct SongTransport: View {
    let frames: UInt64
    let playing: Bool
    /// frame shown while stopped (where playback will start)
    let resting: UInt64
    let seek: (UInt64) -> Void
    let toggle: () -> Void
    @ObservedObject private var player = SongPlayer.shared
    @State private var dragging: Double?
    @State private var drag = Drag()

    /// The drag as it is right now: inside the slider's callbacks `@State` still reads as
    /// it was when the view was drawn, and writes made there can be lost.
    private final class Drag {
        var editing = false
        var value: Double?
    }

    var body: some View {
        HStack(spacing: 10) {
            Button(action: toggle) {
                Image(systemName: playing ? "stop.fill" : "play.fill")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 38, height: 38)
                    .background(Theme.accent, in: Circle())
                    .frame(width: 44, height: 44)
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .disabled(frames == 0)
            .accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
            SwiftUI.TimelineView(.animation(minimumInterval: 0.2, paused: !playing)) { _ in
                let now = playing ? player.position(frames: frames) : resting
                let fraction = dragging ?? (frames > 0 ? Double(now) / Double(frames) : 0)
                HStack(spacing: 8) {
                    Text(clock(fraction * Double(frames))).accessibilityHidden(true)
                    // a drag seeks when it ends; other changes (VoiceOver) seek at once
                    Slider(value: Binding(get: { fraction }, set: { v in
                        dragging = v
                        drag.value = v
                        if !drag.editing { finish() }
                    }), in: 0...1) { now in
                        drag.editing = now
                        if !now { finish() }
                    }
                    .tint(Theme.accent)
                    .accessibilityLabel(L("再生位置"))
                    .accessibilityValue(L("%@ / %@", clock(fraction * Double(frames)), clock(Double(frames))))
                    Text(clock(Double(frames))).accessibilityHidden(true)
                }
                .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
        }
    }

    private func finish() {
        guard let d = drag.value else { return }
        drag.value = nil
        // after the slider's own update, so that the bar follows the song again
        Task { @MainActor in
            seek(UInt64(d * Double(frames)))
            if !drag.editing { dragging = nil }
        }
    }

    private func clock(_ frame: Double) -> String {
        let n = Int(frame / 44100)
        return String(format: "%d:%02d", n / 60, n % 60)
    }
}
