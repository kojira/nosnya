// Which published songs the studio can open for editing (ios/Nosnya/StudioScore.swift), on the Mac host.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}

/// Stand-ins for the generated core bindings.
struct StudioVersion {
    var score: String
    var id = "id", owner = "owner", identifier = "sfx-song/x", title = "t"
    var signed = "{}", count: UInt32 = 1, allowed = true, detached = false, tags: [String] = [], lyricist = "owner"
}
/// Same rule as the core: equal-temperament Hz to 0.01 that names the same note again.
func studioPitchName(hz: Double) -> String? {
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
    let midi = Int((69 + 12 * log2(hz / 440)).rounded())
    guard (0..<128).contains(midi), (440 * pow(2, Double(midi - 69) / 12) * 100).rounded() / 100 == hz else { return nil }
    return names[midi % 12] + String(midi / 12 - 1)
}
func song(_ steps: String, wave: String = "square", bpm: String = "120") -> [StudioVersion] {
    [StudioVersion(score: #"{"version":1,"title":"t","bpm":\#(bpm),"tracks":[{"wave":"\#(wave)","volume":0.15,"steps":\#(steps)}]}"#)]
}

let grid = StudioScore.open(song(#"[[440,0.25],[0,0.75],[261.63,1]]"#, bpm: "97.5"), fork: false)
check(grid?.tracks.first?.notes.map(\.pitch) == ["A4", "C4"], "Hz on the grid opens with note names")
check(grid?.bpm == 97.5, "fractional bpm kept")
check(StudioScore.open(song(#"[["A4",0.25],[0,0.75]]"#), fork: false) != nil, "older note-name songs still open")
check(StudioScore.open(song(#"[[440,0.3]]"#), fork: false) == nil, "a length off the 1/12-beat grid cannot be edited")
check(StudioScore.open(song(#"[[165,1]]"#), fork: false) == nil, "a pitch between notes cannot be edited")
check(StudioScore.open(song(#"[[16.35,1]]"#), fork: false) == nil, "a pitch below the piano roll cannot be edited")
let noise = StudioScore.open(song(#"[[1,0.5],[0,0.5]]"#, wave: "noise"), fork: false)
check(noise?.tracks.first?.notes.map(\.pitch) == ["C4"], "noise hits sit on the C4 row")
var four = song(#"[[440,1]]"#)
four[0].score = four[0].score.replacingOccurrences(of: #""tracks":["#, with: #""tracks":[{"wave":"sine","volume":0.1,"steps":[[440,1]]},{"wave":"sine","volume":0.1,"steps":[[440,1]]},{"wave":"sine","volume":0.1,"steps":[[440,1]]},"#)
four[0].count = 4
let fork = StudioScore.open(four, fork: true)
check(fork?.tracks.count == 5 && fork?.locked == 4, "a 4-track song can be forked; parent tracks are locked")
var lost = song(#"[[440,1]]"#)
lost[0].detached = true
check(StudioScore.open(lost, fork: true) == nil, "an unverified fork cannot be forked")

var sung = song(#"[[440,4]]"#)
sung[0].score = sung[0].score.replacingOccurrences(of: #""tracks":"#, with: #""lyrics":[[0,"la"],[2.5,""]],"tracks":"#)
check(StudioScore.open(sung, fork: false)?.lyrics == [StudioLyric(beat: 0, text: "la"), StudioLyric(beat: 2.5, text: "")], "own lyrics open for editing")
sung[0].lyricist = "someone else"
check(StudioScore.open(sung, fork: false)?.lyrics.isEmpty == true, "lyrics shown from a version below are not copied")
check(StudioScore.open(sung, fork: true)?.lyrics.isEmpty == true, "a fork starts without lyrics")
var words = StudioScore.open(song(#"[[440,4]]"#), fork: true)!
check(!words.hasNewContent, "an empty fork has nothing to publish")
words.lyrics = [StudioLyric(beat: 0, text: "hello")]
check(words.hasNewContent && words.lyricsPublishable, "a fork may publish lyrics alone")
let wire = words.wire().flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
check((wire?["tracks"] as? [Any])?.count == 1 && (wire?["lyrics"] as? [[Any]])?.count == 1, "the empty added track is left out; lyrics are sent")
words.lyrics = [StudioLyric(beat: 2, text: "a"), StudioLyric(beat: 1, text: "b")]
check(!words.lyricsPublishable, "beats must rise")
words.lyrics = [StudioLyric(beat: 5, text: "a")]
check(!words.lyricsPublishable, "not past the song")
words.lyrics = [StudioLyric(beat: 0, text: "a\nb")]
check(!words.lyricsPublishable, "no line breaks")

if failures > 0 { print("\(failures) failure(s)"); exit(1) }
print("studio score: ok")
