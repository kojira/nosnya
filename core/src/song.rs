//! sfx-song v1: validate a bounded score, then mix fixed-size mono chunks on demand.
use serde_json::Value;
use std::sync::{Arc, Mutex};

const RATE: f64 = 44100.0;
const CHUNK: usize = 4096;

#[derive(uniffi::Record)]
pub struct SongInfo {
    pub title: String,
    pub author: String,
    pub bpm: f64,
    pub seconds: f64,
    pub tracks: u32,
    pub looping: bool,
    pub withdrawn: bool,
    pub audio: Option<Arc<SongAudio>>,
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
    let mut chars = value.as_str()?.trim().chars();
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
    (0..128)
        .contains(&midi)
        .then(|| 440.0 * 2.0_f64.powf(f64::from(midi - 69) / 12.0))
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
        beats += length.clamp(0.01, 32.0);
        if beats > 4800.0 {
            break;
        }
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
    })
}

pub fn parse(content: &str, slug: &str, author: String, deleted: bool) -> SongInfo {
    let value = if content.len() <= 128 * 1024 {
        serde_json::from_str::<Value>(content).ok()
    } else {
        None
    };
    let v = value.unwrap_or_default();
    let clean = |s: &str| {
        s.trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>()
    };
    let mut title = clean(v["title"].as_str().unwrap_or_default());
    if title.is_empty() {
        title = clean(slug);
    }
    let bpm = (v["bpm"].as_f64().unwrap_or(120.0).clamp(40.0, 300.0) * 10.0).round() / 10.0;
    let looping = v["loop"] == true;
    let withdrawn = deleted || v["tracks"].as_array().is_some_and(Vec::is_empty);
    let mut info = SongInfo {
        title,
        author,
        bpm,
        looping,
        withdrawn,
        tracks: 0,
        seconds: 0.0,
        audio: None,
    };
    if withdrawn || v.get("version").is_some_and(|n| n != 1) {
        return info;
    }
    let tracks: Vec<_> = v["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(4)
        .filter_map(|t| track(t, bpm))
        .collect();
    if let Some(frames) = tracks
        .iter()
        .filter_map(|t| t.steps.last().map(|s| s.end))
        .max()
    {
        info.tracks = tracks.len() as u32;
        info.seconds = frames as f64 / RATE;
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

impl Mixer {
    fn rewind(&mut self) {
        self.cursor = 0;
        for track in &mut self.tracks {
            track.index = 0;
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
            let progress = (self.cursor - start) as f64 / (s.end - start) as f64;
            let phase = ((self.cursor - start) as f64 * s.hz / RATE).fract();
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
                    self.filtered += 0.43 * (white - self.filtered);
                    sum += self.filtered * t.volume * (0.0001 / t.volume).powf(progress);
                    continue;
                }
            };
            sum += wave * t.volume * (1.0 - progress);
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
            &serde_json::json!({"bpm": 10, "tracks": vec![t; 5]}).to_string(),
            "",
            String::new(),
            false,
        );
        assert_eq!((s.bpm, s.tracks, s.seconds), (40.0, 4, 7200.0));
        assert!(s.audio.unwrap().next_chunk().iter().all(|x| x.abs() <= 1.0));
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
        assert!(samples[11025] > 0.0);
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
}
