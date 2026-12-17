import SwiftUI

/// One bar's worth of ticks from `start`, which can sit anywhere on the grid,
/// so the view can straddle two bars. A drag scrolls in the direction it starts:
/// sideways in time (unless it starts on a note's right edge, which resizes the
/// note), up and down by semitones.
struct PianoRoll: View {
    let step: Int
    let tracks: [StudioTrack]
    let selected: Int
    let hidden: Set<Int>
    let bars: Int
    /// tick at the left edge; follows a scrolling finger tick by tick, then snaps to the grid
    @Binding var start: Int
    /// lowest row in semitones from C0; the roll shows `rows` semitones up from it
    @Binding var lowest: Int
    let tap: (Int, String) -> Void
    let stretch: (StudioNote) -> Void
    @State private var drag: RollDrag?
    /// the drag above is shown only while a finger is down, so a cancelled one leaves nothing behind
    @GestureState private var pressing = false
    private var track: StudioTrack { tracks[selected] }
    private var editable: Bool { !hidden.contains(selected) && track.lockedJSON == nil }

    static let rows = 12
    static let defaultLowest = 48
    /// C1 at the bottom up to B8 at the top (the studio's pitches)
    static let lowestRange = 12...(8 * 12 + 11 - (rows - 1))
    /// width of the note names on the left
    static let labelWidth: CGFloat = 30

    /// the last bar's start: the view never goes past the song's end
    private var lastStart: Int { max(0, bars - 1) * StudioTime.bar }

    /// semitone shown in `row`, counted from the top
    private func semitone(_ row: Int) -> Int { lowest + Self.rows - 1 - row }

    /// The shown ticks' notes (visible tracks) above and below the shown rows.
    private func outside(_ origin: Double) -> (above: Int?, below: Int?) {
        let shown = tracks.indices.filter { !hidden.contains($0) }.flatMap { tracks[$0].notes }
            .filter { Double($0.start) < origin + Double(StudioTime.bar) && Double($0.end) > origin }.compactMap { pianoSemitone($0.pitch) }
        return (shown.filter { $0 > semitone(0) }.min(), shown.filter { $0 < lowest }.max())
    }

    var body: some View {
        GeometryReader { geo in
            let height = geo.size.height / CGFloat(Self.rows)
            let width = max(1, (geo.size.width - Self.labelWidth) / CGFloat(StudioTime.bar))
            let origin = Double(start)
            let outside = outside(origin)
            ZStack(alignment: .topLeading) {
                Canvas { context, size in draw(&context, size: size, origin: origin, width: width, height: height) }
                VStack(spacing: 0) {
                    ForEach(0..<Self.rows, id: \.self) { row in
                        rowLabel(row, note: semitone(row), outside: outside).frame(width: Self.labelWidth, height: height)
                    }
                }
            }
            .frame(width: geo.size.width, height: height * CGFloat(Self.rows), alignment: .topLeading)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0)
                .updating($pressing) { _, state, _ in state = true }
                .onChanged { changed($0, width: width, height: height) }
                .onEnded { ended($0, width: width, height: height, outside: outside) })
        }
    }

    private func draw(_ context: inout GraphicsContext, size: CGSize, origin: Double, width: CGFloat, height: CGFloat) {
        let left = Self.labelWidth, end = origin + Double(StudioTime.bar)
        func x(_ tick: Double) -> CGFloat { left + CGFloat(tick - origin) * width }
        // a stronger line under each C: where an octave starts (under the label here, over the cells below)
        for row in 0..<Self.rows where semitone(row) % 12 == 0 {
            context.fill(Path(CGRect(x: 0, y: CGFloat(row + 1) * height - 1.5, width: left, height: 1.5)), with: .color(.secondary.opacity(0.6)))
        }
        context.clip(to: Path(CGRect(x: left, y: 0, width: size.width - left, height: CGFloat(Self.rows) * height)))
        for row in 0..<Self.rows {
            let black = [1, 3, 6, 8, 10].contains(semitone(row) % 12)
            var tick = Int((origin / Double(step)).rounded(.down)) * step
            while Double(tick) < end {
                let cell = CGRect(x: x(Double(tick)), y: CGFloat(row) * height, width: width * CGFloat(step), height: height)
                context.fill(Path(cell), with: .color(.secondary.opacity((tick % StudioTime.beat == 0 ? 0.24 : 0.09) + (black ? 0.12 : 0))))
                context.stroke(Path(cell.insetBy(dx: 0.5, dy: 0.5)), with: .color(.secondary.opacity(0.16)), lineWidth: 1)
                tick += step
            }
        }
        for row in 0..<Self.rows where semitone(row) % 12 == 0 {
            context.fill(Path(CGRect(x: left, y: CGFloat(row + 1) * height - 1.5, width: size.width, height: 1.5)), with: .color(.secondary.opacity(0.6)))
        }
        // Give simultaneous voices stable bands, even when a note spans several ticks.
        let visible = tracks.indices.filter { !hidden.contains($0) }
        let preview = pressing ? drag?.note : nil
        let notes = visible.map { i in
            var voice = tracks[i]
            if i == selected, let preview { voice.replace(preview.start..<preview.end, with: [preview]) }
            return voice.notes.filter { Double($0.start) < end && Double($0.end) > origin }
        }
        for (lane, i) in visible.enumerated() {
            for n in notes[lane] {
                guard let semi = pianoSemitone(n.pitch), case let row = semitone(0) - semi, (0..<Self.rows).contains(row) else { continue }
                let overlaps = notes.indices.contains { other in
                    other != lane && notes[other].contains { $0.pitch == n.pitch && $0.start < n.end && $0.end > n.start }
                }
                let band = height / CGFloat(overlaps ? visible.count : 1)
                let from = max(origin, Double(n.start)), to = min(end, Double(n.end))
                let rect = CGRect(x: x(from), y: CGFloat(row) * height + (overlaps ? CGFloat(lane) * band : 0) + 0.5,
                                  width: CGFloat(to - from) * width - 1, height: max(1, band - 1))
                let color = layerColors[i % layerColors.count].opacity(selected == i ? 1 : 0.5)
                context.fill(Path(roundedRect: rect, cornerRadius: min(4, band / 3)), with: .color(color))
                if selected == i && Double(n.end) <= end {
                    let h = min(12, rect.height * 0.65)
                    context.fill(Path(CGRect(x: rect.maxX - 5, y: rect.midY - h / 2, width: 2, height: h)), with: .color(.white))
                }
            }
        }
        // where one bar ends and the next starts, when the view straddles them
        var boundary = (Int(origin) / StudioTime.bar + 1) * StudioTime.bar
        while Double(boundary) < end {
            context.fill(Path(CGRect(x: x(Double(boundary)) - 1, y: 0, width: 2, height: CGFloat(Self.rows) * height)), with: .color(.primary.opacity(0.75)))
            boundary += StudioTime.bar
        }
    }

    private func changed(_ gesture: DragGesture.Value, width: CGFloat, height: CGFloat) {
        var d = drag?.from == gesture.startLocation ? drag! : RollDrag(from: gesture.startLocation, start: start, lowest: lowest)
        // the direction is set by the first ~10 pt and kept
        if d.kind == .pending, hypot(gesture.translation.width, gesture.translation.height) >= 10 {
            d.kind = abs(gesture.translation.width) <= abs(gesture.translation.height) ? .pitch
                : handle(at: gesture.startLocation, width: width, height: height) != nil ? .stretch : .scroll
        }
        switch d.kind {
        case .pitch:
            // finger down shows higher notes, a row per semitone
            let shown = min(Self.lowestRange.upperBound, max(Self.lowestRange.lowerBound, d.lowest + Int((gesture.translation.height / height).rounded())))
            if shown != lowest { lowest = shown }
        case .scroll:
            let shown = min(lastStart, max(0, d.start - Int((gesture.translation.width / width).rounded())))
            if shown != start { start = shown }
        case .stretch: d.note = resized(gesture, width: width, height: height)
        case .pending: break
        }
        drag = d
    }

    private func ended(_ gesture: DragGesture.Value, width: CGFloat, height: CGFloat, outside: (above: Int?, below: Int?)) {
        let d = drag?.from == gesture.startLocation ? drag : nil
        drag = nil
        switch d?.kind ?? .pending {
        case .scroll:
            start = min(lastStart, max(0, Int((Double(start) / Double(step)).rounded()) * step))
        case .stretch:
            if let note = resized(gesture, width: width, height: height) { stretch(note) }
        case .pitch: break
        case .pending:
            guard abs(gesture.translation.width) < 10, abs(gesture.translation.height) < 10 else { return }
            // the ▲ / ▼ marks in the label column: bring the nearest note outside into view
            if gesture.startLocation.x < Self.labelWidth {
                let row = Int(gesture.startLocation.y / height)
                if row == 0, let above = outside.above { lowest = min(Self.lowestRange.upperBound, above - (Self.rows - 1)) }
                if row == Self.rows - 1, let below = outside.below { lowest = max(Self.lowestRange.lowerBound, below) }
                return
            }
            if editable, let (tick, pitch) = cell(at: gesture.startLocation, width: width, height: height) { tap(tick, pitch) }
        }
    }

    /// the selected track's note whose right end (its last grid step) is under `point`
    private func handle(at point: CGPoint, width: CGFloat, height: CGFloat) -> StudioNote? {
        guard editable, let (tick, pitch) = cell(at: point, width: width, height: height) else { return nil }
        return track.notes.first { $0.pitch == pitch && tick >= max($0.start, $0.end - step) && tick < $0.end }
    }

    // Preview and commit use the same snapped end.
    private func resized(_ gesture: DragGesture.Value, width: CGFloat, height: CGFloat) -> StudioNote? {
        guard var note = handle(at: gesture.startLocation, width: width, height: height) else { return nil }
        let tick = Double(start) + (gesture.location.x - Self.labelWidth) / width
        let end = Int((tick / Double(step)).rounded()) * step
        let length = max(step - note.start % step, min(end - note.start, bars * StudioTime.bar - note.start, StudioTime.maxStep))
        guard length != note.length else { return nil }
        note.length = length
        return note
    }

    /// score tick and pitch under `point`
    private func cell(at point: CGPoint, width: CGFloat, height: CGFloat) -> (Int, String)? {
        let x = (point.x - Self.labelWidth) / width, y = point.y / height
        guard (0..<CGFloat(StudioTime.bar)).contains(x), (0..<CGFloat(Self.rows)).contains(y) else { return nil }
        let tick = start + Int(x)
        guard tick < bars * StudioTime.bar else { return nil }
        return (tick, pianoNoteName(semitone(Int(y))))
    }

    /// Note name with octave; C rows bold. The top and bottom rows carry ▲ / ▼
    /// when the shown ticks have notes beyond them.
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

/// A finger on the roll: what it does is set by the direction it first moves.
private struct RollDrag {
    enum Kind { case pending, scroll, pitch, stretch }
    let from: CGPoint
    /// the roll's start and lowest row when the finger went down
    let start: Int
    let lowest: Int
    var kind = Kind.pending
    /// the resized note while stretching
    var note: StudioNote?

    init(from: CGPoint, start: Int, lowest: Int) { self.from = from; self.start = start; self.lowest = lowest }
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
