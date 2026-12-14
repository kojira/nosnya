import Foundation

// SongStream under main-thread stalls: a paced thread pulls 256-frame render
// cycles like the audio device while the main thread blocks for 120 ms at a
// time. Every pulled sample must be the song's own, in order, with none missing.
// Run by scripts/check.sh via scripts/song-stream-test.sh.

func check(_ ok: Bool, _ message: String) {
    if !ok { print("FAILED: \(message)"); exit(1) }
}

/// Deterministic song: ramp values that reveal any skipped or repeated sample.
final class FakeSong: @unchecked Sendable {
    let frames: Int
    var cursor = 0
    let looping: Bool
    init(frames: Int, looping: Bool) { self.frames = frames; self.looping = looping }
    func sample(_ i: Int) -> Float { Float(i % frames % 1000 + 1) / 1000 }
    func nextChunk() -> [Float] {
        var out: [Float] = []
        while out.count < 4096 {
            if cursor == frames {
                if !looping { break }
                cursor = 0
            }
            out.append(sample(cursor)); cursor += 1
        }
        return out
    }
}

/// Pulls like a render thread (one 256-frame cycle per 5.8 ms) and records the output.
final class Puller: @unchecked Sendable {
    let stream: SongStream
    let lock = NSLock()
    var output: [Float] = []
    var done = false
    init(_ stream: SongStream) { self.stream = stream }
    func run(seconds: Double) {
        let thread = Thread { [self] in
            var buffer = [Float](repeating: 0, count: 256)
            let start = Date()
            var cycle = 0.0
            while Date().timeIntervalSince(start) < seconds {
                buffer.withUnsafeMutableBufferPointer { song_ring_render(stream.ring, $0.baseAddress!, 256) }
                lock.withLock { output += buffer }
                cycle += 1
                let next = start.addingTimeInterval(cycle * 256 / 44100)
                let wait = next.timeIntervalSinceNow
                if wait > 0 { usleep(useconds_t(wait * 1_000_000)) }
            }
            lock.withLock { done = true }
        }
        thread.qualityOfService = .userInteractive
        thread.start()
    }
}

func stallMain(until puller: Puller) {
    while !puller.lock.withLock({ puller.done }) {
        usleep(120_000) // main thread blocked, as during heavy drawing or timeline reloads
        RunLoop.main.run(until: Date().addingTimeInterval(0.03))
    }
}

// 1. Looping song, 4 s of pulls through repeated 120 ms main-thread stalls.
do {
    let song = FakeSong(frames: 30_000, looping: true)
    let stream = SongStream(next: { song.nextChunk() })!
    stream.start(ended: {})
    let puller = Puller(stream)
    puller.run(seconds: 4)
    stallMain(until: puller)
    stream.cancel()
    check(stream.missing == 0, "looping: \(stream.missing) frames missing")
    let out = puller.lock.withLock { puller.output }
    check(out.count > 150_000, "looping: only \(out.count) frames pulled")
    for (i, v) in out.enumerated() where v != song.sample(i) {
        check(false, "looping: sample \(i) is \(v), expected \(song.sample(i))")
    }
    check(stream.played == UInt64(out.count), "looping: played \(stream.played) != \(out.count)")
    print("looping: \(out.count) frames, 0 missing")
}

// 2. Short song ends once: exact samples, then silence that is not counted as missing.
do {
    let song = FakeSong(frames: 50_000, looping: false)
    let stream = SongStream(next: { song.nextChunk() })!
    let ended = DispatchSemaphore(value: 0)
    stream.start(ended: { ended.signal() })
    let puller = Puller(stream)
    puller.run(seconds: 2)
    stallMain(until: puller)
    check(ended.wait(timeout: .now() + 1) == .success, "ending: end not reported")
    check(stream.missing == 0, "ending: \(stream.missing) frames missing")
    check(stream.played == 50_000, "ending: played \(stream.played)")
    let out = puller.lock.withLock { puller.output }
    for i in 0..<50_000 where out[i] != song.sample(i) { check(false, "ending: sample \(i) wrong") }
    check(out[50_000...].allSatisfy { $0 == 0 }, "ending: sound after the end")
    print("ending: 50000 frames, then silence, 0 missing")
}

// 3. A producer that cannot keep up is reported as missing, not hidden as silence.
do {
    let stream = SongStream(next: { usleep(200_000); return [Float](repeating: 0.5, count: 4096) })!
    stream.start(ended: {})
    let puller = Puller(stream)
    puller.run(seconds: 1.5)
    stallMain(until: puller)
    stream.cancel()
    check(stream.missing > 0, "starved: missing frames not counted")
    print("starved: \(stream.missing) frames counted as missing")
}

// 4. After cancel the song is never advanced again (a replay may have rewound it).
do {
    let song = FakeSong(frames: 1_000_000, looping: false)
    let stream = SongStream(next: { song.nextChunk() })!
    stream.start(ended: {})
    usleep(50_000)
    stream.cancel()
    let cursor = song.cursor
    usleep(100_000)
    check(song.cursor == cursor, "cancel: song advanced after cancel")
    print("cancel: song not advanced after cancel")
}
print("OK")
