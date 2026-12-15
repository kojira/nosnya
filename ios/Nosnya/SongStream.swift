import Foundation

/// Mixes a song ahead of time on its own thread into a lock-free ring that the
/// audio render thread reads. Neither side waits on the main thread, so UI work
/// (stroke-order playback, timeline refresh) cannot starve the audio.
final class SongStream: @unchecked Sendable {
    /// About 0.5 s at 44.1 kHz: several chunks of headroom for the producer.
    static let capacity: UInt32 = 22050
    let ring: OpaquePointer
    private let next: () -> [Float]
    /// Guards `cancelled` and each call of `next`, so after `cancel()` returns the
    /// song is never advanced again (a replay may already have rewound it).
    private let lock = NSLock()
    private var cancelled = false
    private var pending: [Float] = []
    private var offset = 0

    /// Song frame the stream starts at (after a seek).
    let origin: UInt64

    /// `next` returns the following samples, or an empty array after the last one.
    init?(origin: UInt64 = 0, next: @escaping () -> [Float]) {
        guard let ring = song_ring_create(Self.capacity) else { return nil }
        self.ring = ring
        self.origin = origin
        self.next = next
        fill()
    }

    deinit { song_ring_destroy(ring) }

    /// Starts the producer. `ended` runs on the producer thread once a
    /// non-looping song has been fully rendered.
    func start(ended: @escaping @Sendable () -> Void) {
        let thread = Thread { [self] in
            while !isCancelled {
                if !fill() {
                    while !isCancelled && !song_ring_drained(ring) { usleep(5_000) }
                    if !isCancelled { ended() }
                    return
                }
                usleep(5_000)
            }
        }
        thread.qualityOfService = .userInteractive
        thread.name = "song.mix"
        thread.start()
    }

    func cancel() { lock.withLock { cancelled = true } }

    var played: UInt64 { song_ring_played(ring) }
    /// Song frame being rendered: `origin` plus the frames played (loops not wrapped).
    var position: UInt64 { origin + played }
    var missing: UInt64 { song_ring_missing(ring) }

    private var isCancelled: Bool { lock.withLock { cancelled } }

    /// Tops up the ring; false once the song has no more samples.
    @discardableResult private func fill() -> Bool {
        while true {
            if offset == pending.count {
                guard let samples = lock.withLock({ cancelled ? nil : next() }) else { return true }
                pending = samples
                offset = 0
                if pending.isEmpty {
                    song_ring_finish(ring)
                    return false
                }
            }
            let written = pending.withUnsafeBufferPointer {
                Int(song_ring_write(ring, $0.baseAddress! + offset, UInt32($0.count - offset)))
            }
            offset += written
            if offset < pending.count { return true }
        }
    }
}
