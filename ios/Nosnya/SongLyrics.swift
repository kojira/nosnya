import SwiftUI

/// The lyrics line at a beat (JP-08): the last line starting at or before it.
/// An empty line clears the lyrics; nothing shows before the first line.
func lyricLine(_ lines: [LyricLine], at beat: Double) -> String {
    lines.last { $0.beat <= beat + 1e-9 }?.text ?? ""
}

/// The current lyrics line of a song while it plays, or where it rests.
/// `frame` is the position within one pass, so a loop starts the lyrics again.
struct SongLyricsLine: View {
    let lines: [LyricLine]
    let bpm: Double
    var lyricist: String?
    let active: Bool
    let frame: () -> UInt64

    var body: some View {
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                TimelineView(.periodic(from: .now, by: active ? 0.1 : 1)) { _ in
                    let beat = Double(frame()) / 44100 * bpm / 60
                    Text(lyricLine(lines, at: beat).isEmpty ? " " : lyricLine(lines, at: beat))
                        .font(.callout.weight(.semibold)).lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .animation(.easeOut(duration: 0.15), value: lyricLine(lines, at: beat))
                }
                if let lyricist, !lyricist.isEmpty {
                    Text(L("歌詞：%@", lyricist)).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .accessibilityElement(children: .combine)
        }
    }
}
