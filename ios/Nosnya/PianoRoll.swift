import SwiftUI

struct PianoRoll: View {
    let step: Int
    let tracks: [StudioTrack]
    let selected: Int
    let hidden: Set<Int>
    let bars: Int
    @GestureState private var preview: StudioNote?
    private var track: StudioTrack { tracks[selected] }
    let bar: Int
    /// lowest row in semitones from C0; the roll shows `rows` semitones up from it
    @Binding var lowest: Int
    let tap: (Int, String) -> Void
    let stretch: (StudioNote) -> Void

    static let rows = 12
    static let defaultLowest = 48
    /// C1 at the bottom up to B8 at the top (the studio's pitches)
    static let lowestRange = 12...(8 * 12 + 11 - (rows - 1))

    /// semitone shown in `row`, counted from the top
    private func semitone(_ row: Int) -> Int { lowest + Self.rows - 1 - row }

    /// The shown bar's notes (visible tracks) above and below the shown rows.
    private var outside: (above: Int?, below: Int?) {
        let first = bar * StudioTime.bar
        let shown = tracks.indices.filter { !hidden.contains($0) }.flatMap { tracks[$0].notes }
            .filter { $0.start < first + StudioTime.bar && $0.end > first }.compactMap { pianoSemitone($0.pitch) }
        return (shown.filter { $0 > semitone(0) }.min(), shown.filter { $0 < lowest }.max())
    }

    var body: some View {
        GeometryReader { geo in
            let height = geo.size.height / CGFloat(Self.rows)
            let width = max(1, (geo.size.width - 30) / CGFloat(StudioTime.bar))
            let first = bar * StudioTime.bar
            let outside = outside
            ZStack(alignment: .topLeading) {
                ForEach(0..<Self.rows, id: \.self) { row in
                    let note = semitone(row)
                    let black = [1, 3, 6, 8, 10].contains(note % 12)
                    HStack(spacing: 0) {
                        rowLabel(row, note: note, outside: outside).frame(width: 30, height: height)
                        ForEach(0..<(StudioTime.bar / step), id: \.self) { col in
                            Rectangle().fill(Color.secondary.opacity((col * step % StudioTime.beat == 0 ? 0.24 : 0.09) + (black ? 0.12 : 0)))
                                .border(Color.secondary.opacity(0.16)).frame(width: width * CGFloat(step), height: height)
                        }
                    }
                    // a stronger line under each C: where an octave starts
                    .overlay(alignment: .bottom) {
                        if note % 12 == 0 { Rectangle().fill(Color.secondary.opacity(0.6)).frame(height: 1.5) }
                    }
                    .offset(y: CGFloat(row) * height)
                }
                Canvas { context, _ in
                    // Give simultaneous voices stable bands, even when a note spans several ticks.
                    let visible = tracks.indices.filter { !hidden.contains($0) }
                    let notes = visible.map { i in
                        var voice = tracks[i]
                        if i == selected, let preview { voice.replace(preview.start..<preview.end, with: [preview]) }
                        return voice.notes.filter { $0.start < first + StudioTime.bar && $0.end > first }
                    }
                    for (lane, i) in visible.enumerated() {
                        for n in notes[lane] {
                            guard let semi = pianoSemitone(n.pitch), case let row = semitone(0) - semi, (0..<Self.rows).contains(row) else { continue }
                            let overlaps = notes.indices.contains { other in
                                other != lane && notes[other].contains { $0.pitch == n.pitch && $0.start < n.end && $0.end > n.start }
                            }
                            let band = height / CGFloat(overlaps ? visible.count : 1)
                            let rect = CGRect(x: 30 + CGFloat(max(0, n.start - first)) * width,
                                              y: CGFloat(row) * height + (overlaps ? CGFloat(lane) * band : 0) + 0.5,
                                              width: CGFloat(min(n.end, first + StudioTime.bar) - max(first, n.start)) * width - 1,
                                              height: max(1, band - 1))
                            let color = layerColors[i % layerColors.count].opacity(selected == i ? 1 : 0.5)
                            context.fill(Path(roundedRect: rect, cornerRadius: min(4, band / 3)), with: .color(color))
                            if selected == i && n.end <= first + StudioTime.bar {
                                let h = min(12, rect.height * 0.65)
                                context.fill(Path(CGRect(x: rect.maxX - 5, y: rect.midY - h / 2, width: 2, height: h)), with: .color(.white))
                            }
                        }
                    }
                }
            }
            // Offsets move the rows visually without increasing the stack's hit area.
            .frame(width: geo.size.width, height: height * CGFloat(Self.rows), alignment: .topLeading)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0)
                .updating($preview) { gesture, state, _ in
                    state = resized(gesture, width: width, height: height)
                }
                .onEnded { gesture in
                    // the ▲ / ▼ marks in the label column: bring the nearest note outside into view
                    if gesture.startLocation.x < 30, abs(gesture.translation.width) < 10, abs(gesture.translation.height) < 10 {
                        let row = Int(gesture.startLocation.y / height)
                        if row == 0, let above = outside.above { lowest = min(Self.lowestRange.upperBound, above - (Self.rows - 1)) }
                        if row == Self.rows - 1, let below = outside.below { lowest = max(Self.lowestRange.lowerBound, below) }
                        return
                    }
                    guard !hidden.contains(selected), track.lockedJSON == nil else { return }
                    if let note = resized(gesture, width: width, height: height) {
                        stretch(note)
                    } else if abs(gesture.translation.width) < 10, abs(gesture.translation.height) < 10,
                              let (tick, pitch) = cell(at: gesture.startLocation, width: width, height: height) {
                        tap(tick, pitch)
                    }
                })
        }
    }

    // Preview and commit use the same snapped end. Gesture cancellation drops only the preview.
    private func resized(_ gesture: DragGesture.Value, width: CGFloat, height: CGFloat) -> StudioNote? {
        let dx = abs(gesture.translation.width)
        guard !hidden.contains(selected), track.lockedJSON == nil, dx >= 10, dx > abs(gesture.translation.height),
              let (tick, pitch) = cell(at: gesture.startLocation, width: width, height: height),
              var note = track.notes.first(where: { $0.pitch == pitch && tick >= max($0.start, $0.end - step) && tick < $0.end }) else { return nil }
        let end = bar * StudioTime.bar + Int(((gesture.location.x - 30) / (width * CGFloat(step))).rounded()) * step
        let length = max(step - note.start % step, min(end - note.start, bars * StudioTime.bar - note.start, StudioTime.maxStep))
        guard length != note.length else { return nil }
        note.length = length
        return note
    }

    private func cell(at point: CGPoint, width: CGFloat, height: CGFloat) -> (Int, String)? {
        let x = (point.x - 30) / width, y = point.y / height
        guard (0..<CGFloat(StudioTime.bar)).contains(x), (0..<CGFloat(Self.rows)).contains(y) else { return nil }
        return (bar * StudioTime.bar + Int(x), pianoNoteName(semitone(Int(y))))
    }

    /// Note name with octave; C rows bold. The top and bottom rows carry ▲ / ▼
    /// when the shown bar has notes beyond them.
    @ViewBuilder private func rowLabel(_ row: Int, note: Int, outside: (above: Int?, below: Int?)) -> some View {
        let mark = row == 0 && outside.above != nil ? "chevron.up" : row == Self.rows - 1 && outside.below != nil ? "chevron.down" : nil
        VStack(spacing: 0) {
            if let mark, row == 0 { Image(systemName: mark).font(.caption2.weight(.heavy)) }
            Text(verbatim: pianoNoteName(note)).font(.caption2.monospaced().weight(note % 12 == 0 || mark != nil ? .bold : .regular))
                .lineLimit(1).minimumScaleFactor(0.6)
            if let mark, row != 0 { Image(systemName: mark).font(.caption2.weight(.heavy)) }
        }
        .foregroundStyle(mark != nil ? Color.white : Color.primary)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(mark != nil ? Color.accentColor : Color.clear, in: RoundedRectangle(cornerRadius: 4))
    }
}

private let pianoPitchClasses = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]

/// "C#4" for 49 (semitones from C0)
func pianoNoteName(_ semitone: Int) -> String {
    pianoPitchClasses[((semitone % 12) + 12) % 12] + String(semitone / 12)
}

/// 49 for "C#4"; nil for anything else
func pianoSemitone(_ name: String) -> Int? {
    let letters = name.prefix { !$0.isNumber && $0 != "-" }
    guard let pc = pianoPitchClasses.firstIndex(of: String(letters)), let octave = Int(name.dropFirst(letters.count)) else { return nil }
    return octave * 12 + pc
}
