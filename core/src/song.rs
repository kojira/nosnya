//! sfx-song v1: validate a bounded score, then mix fixed-size mono chunks on demand.
use serde_json::Value;
use std::sync::{Arc, Mutex};

const RATE: f64 = 44100.0;
const CHUNK: usize = 4096;
/// Noise is white noise through a one-pole low-pass at 4 kHz (JP-03).
const NOISE_CUTOFF: f64 = 4000.0;
/// Readers play more than the 4 published tracks, up to this many (JP-03).
pub(crate) const MAX_TRACKS: usize = 8;

#[derive(uniffi::Record)]
pub struct SongInfo {
    pub title: String,
    pub author: String,
    /// hex pubkey of the author (empty for drafts auditioned locally)
    pub pubkey: String,
    pub bpm: f64,
    pub seconds: f64,
    pub tracks: u32,
    pub looping: bool,
    pub withdrawn: bool,
    pub audio: Option<Arc<SongAudio>>,
    /// Timed lyrics shown while it plays (JP-08), in beats from the start.
    pub lyrics: Vec<LyricLine>,
    /// hex pubkey of whoever wrote the lyrics (empty when there are none)
    pub lyricist: String,
    pub lyricist_name: String,
}

/// One line of timed lyrics (JP-08): shown from `beat` until the next line.
/// An empty `text` clears the lyrics.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub beat: f64,
    pub text: String,
}

/// JP-08 limits.
pub(crate) const MAX_LYRICS: usize = 500;
pub(crate) const MAX_LYRIC_CHARS: usize = 200;

/// Lyrics read leniently (JP-08): malformed lines are skipped, control characters
/// dropped, text cut at 200 characters, lines sorted by beat (the later of two
/// on the same beat wins), the first 500 kept, and lines past `beats` dropped.
pub(crate) fn lyrics(v: &Value, beats: f64) -> Vec<LyricLine> {
    let mut lines: Vec<LyricLine> = v["lyrics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let a = l.as_array().filter(|a| a.len() == 2)?;
            let beat = a[0].as_f64().filter(|b| b.is_finite() && *b >= 0.0)?;
            let text = a[1].as_str()?.chars().filter(|c| !c.is_control()).take(MAX_LYRIC_CHARS).collect();
            Some(LyricLine { beat, text })
        })
        .collect();
    lines.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut out: Vec<LyricLine> = vec![];
    for l in lines {
        match out.last_mut() {
            Some(last) if last.beat == l.beat => *last = l,
            _ => out.push(l),
        }
    }
    out.truncate(MAX_LYRICS);
    out.retain(|l| l.beat <= beats + 1e-9);
    out
}

/// Lyrics a publisher may write (JP-08): absent, or at most 500 lines of
/// `[beat, text]` with beats rising from 0 up to `beats` and text of at most
/// 200 characters without control characters.
pub(crate) fn publishable_lyrics(v: &Value, beats: f64) -> bool {
    let Some(lines) = v.get("lyrics") else { return true };
    let Some(lines) = lines.as_array() else { return false };
    let mut last = -1.0;
    lines.len() <= MAX_LYRICS
        && lines.iter().all(|l| {
            let Some(a) = l.as_array().filter(|a| a.len() == 2) else { return false };
            let (Some(beat), Some(text)) = (a[0].as_f64(), a[1].as_str()) else { return false };
            let rising = beat > last;
            last = beat;
            rising && beat >= 0.0 && beat <= beats + 1e-9 && text.chars().count() <= MAX_LYRIC_CHARS && !text.chars().any(char::is_control)
        })
}

#[derive(uniffi::Object)]
pub struct SongAudio(Mutex<Mixer>);

#[derive(Clone, Copy)]
enum Wave {
    Square,
    Triangle,
    Sine,
    Saw,
    Noise,
}

struct Step {
    hz: f64,
    end: u64,
}
struct Track {
    wave: Wave,
    volume: f64,
    steps: Vec<Step>,
    index: usize,
    beats: f64,
}
struct Mixer {
    tracks: Vec<Track>,
    frames: u64,
    cursor: u64,
    looping: bool,
    noise: u32,
    filtered: f64,
}

pub(crate) fn frequency(value: &Value) -> Option<f64> {
    if let Some(hz) = value.as_f64() {
        return Some(hz);
    }
    midi(value.as_str()?).map(tempered)
}

/// MIDI number of a note name such as `A4`, `C#5` or `Bb3` (0...127 only).
pub(crate) fn midi(name: &str) -> Option<i32> {
    let mut chars = name.trim().chars();
    let mut semi = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    match chars.clone().next()? {
        '#' => {
            semi += 1;
            chars.next();
        }
        'b' => {
            semi -= 1;
            chars.next();
        }
        _ => {}
    }
    let octave: i8 = chars.as_str().parse().ok()?;
    let midi = 12 * (i32::from(octave) + 1) + semi;
    (0..128).contains(&midi).then_some(midi)
}

/// Equal-temperament frequency of a MIDI number (A4 = 440 Hz), to 0.01 Hz as published.
pub(crate) fn tempered(midi: i32) -> f64 {
    (440.0 * 2.0_f64.powf(f64::from(midi - 69) / 12.0) * 100.0).round() / 100.0
}

/// The MIDI number whose published frequency is exactly `hz`.
pub(crate) fn tempered_midi(hz: f64) -> Option<i32> {
    if !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let midi = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
    ((0..128).contains(&midi) && tempered(midi) == hz).then_some(midi)
}

/// Sharp-spelled studio name (`C#4`) of a MIDI number.
pub(crate) fn studio_name(midi: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

/// Display title: the score's title without control characters, else the slug.
pub(crate) fn display_title(v: &Value, slug: &str) -> String {
    let clean = |s: &str| {
        s.trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>()
    };
    let title = clean(v["title"].as_str().unwrap_or_default());
    if title.is_empty() {
        clean(slug)
    } else {
        title
    }
}

/// Beats of the longest track, read the same lenient way as playback.
pub(crate) fn longest_beats(v: &Value) -> f64 {
    tracks_beats(v["tracks"].as_array().into_iter().flatten().take(MAX_TRACKS))
}

/// Beats of the longest of `tracks` (all of them, e.g. a layered fork).
pub(crate) fn tracks_beats<'a>(tracks: impl IntoIterator<Item = &'a Value>) -> f64 {
    tracks.into_iter().filter_map(|t| track(t, 120.0)).map(|t| t.beats).fold(0.0, f64::max)
}

fn track(v: &Value, bpm: f64) -> Option<Track> {
    let wave = match v["wave"].as_str() {
        Some("triangle") => Wave::Triangle,
        Some("sine") => Wave::Sine,
        Some("sawtooth") => Wave::Saw,
        Some("noise") => Wave::Noise,
        _ => Wave::Square,
    };
    let volume = v["volume"].as_f64().unwrap_or(0.15).clamp(0.01, 0.3);
    let mut steps = vec![];
    let mut beats = 0.0;
    for pair in v["steps"].as_array()?.iter().take(8192) {
        let (Some(mut hz), Some(length)) = (frequency(&pair[0]), pair[1].as_f64()) else {
            continue;
        };
        if matches!(wave, Wave::Noise) {
            hz = if hz > 0.0 { 1.0 } else { 0.0 };
        }
        if hz != 0.0 && !matches!(wave, Wave::Noise) && !(20.0..=8000.0).contains(&hz) {
            continue;
        }
        let next = beats + length.clamp(0.01, 32.0);
        if next > 4800.0 {
            break;
        }
        beats = next;
        steps.push(Step {
            hz,
            end: (beats * RATE * 60.0 / bpm).round() as u64,
        });
    }
    (!steps.is_empty()).then_some(Track {
        wave,
        volume,
        steps,
        index: 0,
        beats,
    })
}

pub fn parse(content: &str, slug: &str, author: String, deleted: bool) -> SongInfo {
    parse_tracks(content, slug, author, deleted, MAX_TRACKS)
}

/// Like parse(), for a fork layered over its parents (JP-04): up to `max_tracks`.
pub(crate) fn parse_tracks(content: &str, slug: &str, author: String, deleted: bool, max_tracks: usize) -> SongInfo {
    let value = if content.len() <= 128 * 1024 {
        serde_json::from_str::<Value>(content).ok()
    } else {
        None
    };
    let v = value.unwrap_or_default();
    let title = display_title(&v, slug);
    let bpm = v["bpm"].as_f64().unwrap_or(120.0).clamp(40.0, 300.0);
    let looping = v["loop"] == true;
    // A fork with no tracks but lyrics adds only lyrics; it is not withdrawn (JP-08).
    let lyrics_only = !lyrics(&v, f64::INFINITY).is_empty();
    let withdrawn = deleted || (v["tracks"].as_array().is_some_and(Vec::is_empty) && !lyrics_only);
    let mut info = SongInfo {
        title,
        author,
        pubkey: String::new(),
        bpm,
        looping,
        withdrawn,
        tracks: 0,
        seconds: 0.0,
        audio: None,
        lyrics: vec![],
        lyricist: String::new(),
        lyricist_name: String::new(),
    };
    if withdrawn || v.get("version").is_some_and(|n| n != 1) {
        return info;
    }
    let tracks: Vec<_> = v["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(max_tracks)
        .filter_map(|t| track(t, bpm))
        .collect();
    if let Some(frames) = tracks
        .iter()
        .filter_map(|t| t.steps.last().map(|s| s.end))
        .max()
    {
        info.tracks = tracks.len() as u32;
        info.seconds = frames as f64 / RATE;
        info.lyrics = lyrics(&v, tracks.iter().map(|t| t.beats).fold(0.0, f64::max));
        info.audio = Some(Arc::new(SongAudio(Mutex::new(Mixer {
            tracks,
            frames,
            cursor: 0,
            looping,
            noise: 1,
            filtered: 0.0,
        }))));
    }
    info
}

// Smooth both edges within the note, without shifting the beat or changing
// the existing decay. Keep at least half of even the shortest note intact.
fn edge_gain(offset: u64, frames: u64) -> f64 {
    let ramp = (frames / 4).min((RATE * 0.002) as u64);
    let distance = offset.min(frames - 1 - offset);
    if distance >= ramp {
        return 1.0;
    }
    let x = distance as f64 / ramp as f64;
    x * x * (3.0 - 2.0 * x)
}

impl Mixer {
    fn rewind(&mut self) {
        self.cursor = 0;
        for track in &mut self.tracks {
            track.index = 0;
        }
    }

    fn seek(&mut self, frame: u64) {
        self.cursor = frame.min(self.frames);
        for track in &mut self.tracks {
            track.index = track.steps.partition_point(|s| s.end <= self.cursor);
        }
    }

    fn sample(&mut self) -> f32 {
        let mut sum = 0.0;
        for t in &mut self.tracks {
            if t.steps.get(t.index).is_some_and(|s| self.cursor >= s.end) {
                t.index += 1;
            }
            let Some(s) = t.steps.get(t.index) else {
                continue;
            };
            if s.hz == 0.0 {
                continue;
            }
            let start = if t.index == 0 {
                0
            } else {
                t.steps[t.index - 1].end
            };
            let offset = self.cursor - start;
            let frames = s.end - start;
            let gain = t.volume * edge_gain(offset, frames);
            let progress = offset as f64 / frames as f64;
            let phase = (offset as f64 * s.hz / RATE).fract();
            let wave = match t.wave {
                Wave::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                Wave::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
                Wave::Saw => 2.0 * phase - 1.0,
                Wave::Sine => (phase * std::f64::consts::TAU).sin(),
                Wave::Noise => {
                    self.noise = self.noise.wrapping_mul(1664525).wrapping_add(1013904223);
                    let white = self.noise as f64 * 2.0 / u32::MAX as f64 - 1.0;
                    let alpha = 1.0 - (-std::f64::consts::TAU * NOISE_CUTOFF / RATE).exp();
                    self.filtered += alpha * (white - self.filtered);
                    sum += self.filtered * gain * (0.0001 / t.volume).powf(progress);
                    continue;
                }
            };
            sum += wave * gain * (1.0 - progress);
        }
        self.cursor += 1;
        sum.clamp(-1.0, 1.0) as f32
    }
}

#[uniffi::export]
impl SongAudio {
    pub fn frame_count(&self) -> u64 {
        self.0.lock().unwrap().frames
    }

    pub fn rewind(&self) {
        self.0.lock().unwrap().rewind();
    }

    /// Continue from `frame` (clamped to the end); the next chunk starts there.
    pub fn seek(&self, frame: u64) {
        self.0.lock().unwrap().seek(frame);
    }

    /// 44.1 kHz Float32 mono; empty after the last frame of a non-looping song.
    pub fn next_chunk(&self) -> Vec<f32> {
        let mut mixer = self.0.lock().unwrap();
        let mut out = Vec::with_capacity(CHUNK);
        while out.len() < CHUNK {
            if mixer.cursor == mixer.frames {
                if !mixer.looping {
                    break;
                }
                mixer.rewind();
            }
            out.push(mixer.sample());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_song_and_withdrawal() {
        for invalid in [
            "not JSON",
            r#"{"version":2,"tracks":[{"steps":[[440,1]]}]}"#,
            r#"{"tracks":[{"steps":[[99999,1]]}]}"#,
        ] {
            assert!(parse(invalid, "test", String::new(), false).audio.is_none());
        }
        let removed = parse(r#"{"tracks":[]}"#, "slug", String::new(), false);
        assert!(removed.withdrawn && removed.audio.is_none());
        assert_eq!(removed.title, "slug");
        let t = serde_json::json!({"volume": 30, "steps": vec![[440, 32]; 200]});
        let s = parse(
            &serde_json::json!({"bpm": 10, "tracks": vec![t; 9]}).to_string(),
            "",
            String::new(),
            false,
        );
        // Readers play more than 4 tracks, up to 8.
        assert_eq!((s.bpm, s.tracks, s.seconds), (40.0, 8, 7200.0));
        assert!(s.audio.unwrap().next_chunk().iter().all(|x| x.abs() <= 1.0));
    }

    #[test]
    fn lyrics_read_leniently() {
        let v = serde_json::json!({"lyrics": [
            [4, "b"], [0, "a\u{7}x"], [4, "b2"], ["1", "bad"], [-1, "neg"], [2], [3, 5],
            [6, "y".repeat(300)], [9, "past the end"]
        ]});
        let l = lyrics(&v, 8.0);
        assert_eq!(l.iter().map(|l| l.beat).collect::<Vec<_>>(), [0.0, 4.0, 6.0]);
        assert_eq!((l[0].text.as_str(), l[1].text.as_str(), l[2].text.chars().count()), ("ax", "b2", 200));
        let many = serde_json::json!({"lyrics": (0..600).map(|i| serde_json::json!([i, "x"])).collect::<Vec<_>>()});
        assert_eq!(lyrics(&many, 1e9).len(), 500);
        assert!(lyrics(&serde_json::json!({"lyrics": "no"}), 8.0).is_empty());
        // a song with tracks shows its lyrics while playing
        let s = parse(r#"{"bpm":120,"tracks":[{"steps":[[440,8]]}],"lyrics":[[0,"la"],[8,""],[9,"gone"]]}"#, "", String::new(), false);
        assert_eq!(s.lyrics.len(), 2);
        // no tracks but lyrics: a lyrics-only fork, not withdrawn (JP-08)
        let only = parse(r#"{"tracks":[],"lyrics":[[0,"la"]]}"#, "", String::new(), false);
        assert!(!only.withdrawn && only.audio.is_none());
    }

    #[test]
    fn publishers_keep_lyrics_in_range() {
        let ok = |l: serde_json::Value| publishable_lyrics(&serde_json::json!({"lyrics": l}), 8.0);
        assert!(publishable_lyrics(&serde_json::json!({}), 8.0));
        assert!(ok(serde_json::json!([[0, "a"], [4.5, ""], [8, "end"]])));
        assert!(!ok(serde_json::json!([[4, "a"], [0, "b"]])), "beats must rise");
        assert!(!ok(serde_json::json!([[0, "a"], [0, "b"]])), "one line per beat");
        assert!(!ok(serde_json::json!([[9, "a"]])), "past the song");
        assert!(!ok(serde_json::json!([[0, "a\nb"]])), "no line breaks");
        assert!(!ok(serde_json::json!([[0, "y".repeat(201)]])));
        assert!(!ok(serde_json::json!([[0, "a", 1]])));
        assert!(!ok(serde_json::json!((0..501).map(|i| serde_json::json!([i as f64 / 100.0, "x"])).collect::<Vec<_>>())));
    }

    #[test]
    fn nokakoi_song_reads_leniently() {
        // Hz pitches, fractional bpm, no title and no version, as nokakoi publishes them.
        let score = r#"{"bpm":97.5,"loop":true,"tracks":[
            {"wave":"square","volume":0.22,"steps":[[880,0.5],[0,0.5],[659.25,1],[99999,1],["C4",0.004],[1,"x"]]},
            {"wave":"organ","volume":"loud","steps":[[110,1.75]]},
            {"wave":"noise","volume":0.2,"steps":[[3,0.5],[0,0.5]]},
            {"wave":"sine","volume":0.1,"steps":[[5,1]]}]}"#;
        let s = parse(score, "test-drive", String::new(), false);
        assert_eq!((s.title.as_str(), s.bpm, s.tracks, s.looping), ("test-drive", 97.5, 3, true));
        // 0.5 + 0.5 + 1 + 0.01 beats; the out-of-range and malformed steps are skipped.
        assert!((s.seconds - 2.01 * 60.0 / 97.5).abs() < 1e-4);
        assert!(s.audio.unwrap().next_chunk().iter().any(|x| x.abs() > 0.01));
        // Over 128 KiB is not read.
        let big = format!(r#"{{"tracks":[{{"steps":[[440,1]]}}],"pad":"{}"}}"#, "x".repeat(128 * 1024));
        assert!(parse(&big, "", String::new(), false).audio.is_none());
        // Steps after 4800 beats are cut off; only the first 8192 steps are read.
        let long = serde_json::json!({"tracks":[{"steps": vec![[440, 32]; 200]}]});
        assert_eq!(longest_beats(&long), 4800.0);
        let many = serde_json::json!({"tracks":[{"steps": vec![[440.0, 0.01]; 9000]}]});
        assert!((longest_beats(&many) - 81.92).abs() < 1e-6);
    }

    #[test]
    fn noise_is_lowpassed_at_four_kilohertz() {
        let alpha = 1.0 - (-std::f64::consts::TAU * NOISE_CUTOFF / RATE).exp();
        assert!((alpha - 0.4344).abs() < 1e-3);
    }

    #[test]
    fn timing_rest_pitch_loop_and_rewind() {
        assert_eq!(frequency(&Value::from("A4")), Some(440.0));
        let s = parse(
            r#"{"bpm":120,"tracks":[{"steps":[[0,0.5],["A4",0.5]]},{"wave":"noise","steps":[[0,0.5]]}]}"#,
            "",
            String::new(),
            false,
        );
        let audio = s.audio.unwrap();
        let samples: Vec<_> = (0..7).flat_map(|_| audio.next_chunk()).collect();
        assert_eq!(samples.len(), 22050);
        assert!(samples[..11025].iter().all(|&v| v == 0.0));
        assert_eq!(samples[11025], 0.0);
        assert!(samples[11026] > 0.0);
        assert!(audio.next_chunk().is_empty());
        audio.rewind();
        assert_eq!(audio.next_chunk(), samples[..CHUNK]);
        let s = parse(
            r#"{"loop":true,"tracks":[{"wave":"noise","steps":[[1,0.01]]}]}"#,
            "",
            String::new(),
            false,
        );
        assert!(s.audio.unwrap().next_chunk()[3000..]
            .iter()
            .any(|v| v.abs() > 0.001));
    }

    #[test]
    fn smooth_triplet_note_rest_and_loop_edges() {
        for wave in ["square", "triangle", "sine", "sawtooth", "noise"] {
            let third = 1.0 / 3.0;
            let score = serde_json::json!({
                "loop": true, "bpm": 120,
                "tracks": [{"wave": wave, "steps": [
                    [440, third], [330, third], [0, third], [550, third]
                ]}]
            });
            let audio = parse(&score.to_string(), "", String::new(), false)
                .audio
                .unwrap();
            const STEP: usize = 7350; // One third of a beat at 120 BPM.
            assert_eq!(audio.frame_count(), (STEP * 4) as u64);
            let samples: Vec<_> = (0..8).flat_map(|_| audio.next_chunk()).collect();
            assert!(samples[2 * STEP..3 * STEP].iter().all(|&v| v == 0.0));
            for start in [0, STEP, 3 * STEP, 4 * STEP] {
                if start > 0 {
                    assert_eq!(samples[start - 1], 0.0);
                }
                assert_eq!(samples[start], 0.0);
                assert!(samples[start + 1].abs() < 0.0001, "{wave}");
                assert!(
                    samples[start..start + 512].iter().any(|x| x.abs() > 0.01),
                    "{wave}"
                );
            }
            assert_eq!(samples[2 * STEP - 1], 0.0);
        }
    }

    #[test]
    fn seek_plays_the_same_samples_as_playing_through() {
        let score = r#"{"version":1,"bpm":120,"loop":true,"tracks":[{"wave":"square","steps":[["A4",1],[0,0.5],["C5",1]]},{"wave":"triangle","steps":[["E4",2.5]]}]}"#;
        let audio = parse(score, "s", String::new(), false).audio.unwrap();
        let mut whole = vec![];
        while whole.len() < 70_000 {
            whole.extend(audio.next_chunk());
        }
        for frame in [0, 1, 22050, 22051, 33075, 55124] {
            audio.seek(frame);
            assert_eq!(audio.next_chunk()[..64], whole[frame as usize..frame as usize + 64], "frame {frame}");
        }
        audio.seek(u64::MAX);
        assert_eq!(audio.next_chunk()[..64], whole[..64]);
    }

    #[test]
    fn short_notes_keep_their_sustain() {
        // Shortest permitted step: 0.01 beat at 300 BPM.
        for frames in [88, 89, 7350] {
            assert_eq!(edge_gain(0, frames), 0.0);
            assert_eq!(edge_gain(frames - 1, frames), 0.0);
            for i in frames / 4..frames - frames / 4 {
                assert_eq!(edge_gain(i, frames), 1.0);
            }
        }
    }
}
