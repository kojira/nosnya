import SwiftUI

/// The whole song shrunk into the piano roll's place: every bar, every shown
/// track, from its lowest to its highest note. Nothing is entered here; a tap
/// reports the score tick and semitone under the finger.
struct SongOverview: View {
    let tracks: [StudioTrack]
    let selected: Int
    let hidden: Set<Int>
    let bars: Int
    let open: (_ tick: Int, _ semitone: Int) -> Void

    /// lowest and highest semitone drawn, a little beyond the notes and at least
    /// as many rows as the roll; an empty song shows around C4
    private var range: ClosedRange<Int> {
        let used = tracks.indices.filter { !hidden.contains($0) }.flatMap { tracks[$0].notes }.compactMap { pianoSemitone($0.pitch) }
        guard let low = used.min(), let high = used.max() else { return PianoRoll.defaultLowest...(PianoRoll.defaultLowest + PianoRoll.rows - 1) }
        let extra = max(2, PianoRoll.rows - (high - low + 1))
        return (low - extra / 2)...(high + extra - extra / 2)
    }

    var body: some View {
        GeometryReader { geo in
            let range = range
            let ticks = CGFloat(max(1, bars) * StudioTime.bar)
            let width = geo.size.width / ticks
            let height = geo.size.height / CGFloat(range.count)
            Canvas { context, size in
                for (row, semi) in range.reversed().enumerated() where [1, 3, 6, 8, 10].contains((semi % 12 + 12) % 12) {
                    context.fill(Path(CGRect(x: 0, y: CGFloat(row) * height, width: size.width, height: height)), with: .color(.secondary.opacity(0.1)))
                }
                for (row, semi) in range.reversed().enumerated() where semi % 12 == 0 {
                    context.fill(Path(CGRect(x: 0, y: CGFloat(row + 1) * height - 1, width: size.width, height: 1)), with: .color(.secondary.opacity(0.4)))
                }
                for b in 0...bars {
                    let x = min(size.width - 1, CGFloat(b * StudioTime.bar) * width)
                    context.fill(Path(CGRect(x: x - 0.5, y: 0, width: 1, height: size.height)), with: .color(.primary.opacity(0.45)))
                }
                // the selected track last, on top
                let order = tracks.indices.filter { !hidden.contains($0) && $0 != selected } + (hidden.contains(selected) ? [] : [selected])
                for i in order {
                    let color = layerColors[i % layerColors.count].opacity(i == selected ? 1 : 0.55)
                    for n in tracks[i].notes {
                        guard let semi = pianoSemitone(n.pitch), range.contains(semi) else { continue }
                        let rect = CGRect(x: CGFloat(n.start) * width, y: CGFloat(range.upperBound - semi) * height,
                                          width: max(1, CGFloat(n.length) * width - 0.5), height: max(1, height - 0.5))
                        context.fill(Path(rect), with: .color(color))
                    }
                }
            }
            .background(Color.secondary.opacity(0.06))
            .contentShape(Rectangle())
            .onTapGesture { point in
                let tick = min(Int(ticks) - 1, max(0, Int(point.x / width)))
                let semi = range.upperBound - min(range.count - 1, max(0, Int(point.y / height)))
                open(tick, semi)
            }
        }
    }
}
