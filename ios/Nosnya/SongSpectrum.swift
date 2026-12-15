import Accelerate
import AVFoundation

/// Band levels (0...1, low notes first) of what the song player outputs. The tap
/// only copies samples; the FFT runs on its own queue, at most about 30 times a second.
final class SongSpectrum: @unchecked Sendable {
    static let bands = 28
    private static let size = 2048
    private static let log2n = vDSP_Length(11)
    private let queue = DispatchQueue(label: "song.spectrum", qos: .utility)
    private let lock = NSLock()
    /// Per band: the last peak and when it was reached; bars fall from it slowly.
    private var peaks = [Float](repeating: 0, count: SongSpectrum.bands)
    private var peakTimes = [TimeInterval](repeating: 0, count: SongSpectrum.bands)
    /// Level lost per second after a peak.
    private static let fall: Float = 1.2
    /// Only touched on `queue`.
    private let setup = vDSP_create_fftsetup(SongSpectrum.log2n, FFTRadix(kFFTRadix2))
    private let window = vDSP.window(ofType: Float.self, usingSequence: .hanningDenormalized, count: SongSpectrum.size, isHalfWindow: false)
    private var busy = false
    private var last: TimeInterval = 0

    deinit { if let setup { vDSP_destroy_fftsetup(setup) } }

    /// Band levels at `now` (systemUptime): up at once, down slowly; zero while nothing plays.
    func levels(at now: TimeInterval) -> [Float] {
        lock.withLock { (0..<Self.bands).map { Self.held(peaks[$0], since: peakTimes[$0], now: now) } }
    }

    func clear() { lock.withLock { peaks = [Float](repeating: 0, count: Self.bands) } }

    private static func held(_ peak: Float, since: TimeInterval, now: TimeInterval) -> Float {
        max(0, peak - fall * Float(max(0, now - since)))
    }

    /// Taps `mixer` (removed when the player stops the engine). The block runs on
    /// the audio tap thread, so it belongs to this non-isolated class.
    func listen(to mixer: AVAudioMixerNode) {
        mixer.installTap(onBus: 0, bufferSize: AVAudioFrameCount(Self.size), format: nil) { [weak self] buffer, _ in
            self?.take(buffer)
        }
    }

    private func take(_ buffer: AVAudioPCMBuffer) {
        let now = ProcessInfo.processInfo.systemUptime
        guard let data = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return }
        let ready = lock.withLock { () -> Bool in
            guard !busy, now - last >= 1.0 / 30 else { return false }
            busy = true; last = now
            return true
        }
        guard ready else { return }
        let count = min(Int(buffer.frameLength), Self.size)
        let samples = Array(UnsafeBufferPointer(start: data + (Int(buffer.frameLength) - count), count: count))
        let rate = Float(buffer.format.sampleRate)
        queue.async { [weak self] in
            guard let self else { return }
            let bands = self.analyze(samples, rate: rate)
            let at = ProcessInfo.processInfo.systemUptime
            self.lock.withLock {
                for b in bands.indices where bands[b] >= Self.held(self.peaks[b], since: self.peakTimes[b], now: at) {
                    self.peaks[b] = bands[b]; self.peakTimes[b] = at
                }
                self.busy = false
            }
        }
    }

    private func analyze(_ input: [Float], rate: Float) -> [Float] {
        guard let setup else { return [Float](repeating: 0, count: Self.bands) }
        let n = Self.size, half = n / 2
        var samples = [Float](repeating: 0, count: n)
        samples.replaceSubrange(0..<input.count, with: input)
        vDSP.multiply(samples, window, result: &samples)
        var real = [Float](repeating: 0, count: half), imag = [Float](repeating: 0, count: half)
        var power = [Float](repeating: 0, count: half)
        real.withUnsafeMutableBufferPointer { re in
            imag.withUnsafeMutableBufferPointer { im in
                var split = DSPSplitComplex(realp: re.baseAddress!, imagp: im.baseAddress!)
                samples.withUnsafeBytes { raw in
                    vDSP_ctoz(raw.bindMemory(to: DSPComplex.self).baseAddress!, 2, &split, 1, vDSP_Length(half))
                }
                vDSP_fft_zrip(setup, &split, 1, Self.log2n, FFTDirection(FFT_FORWARD))
                im[0] = 0 // packed Nyquist term
                vDSP_zvmags(&split, 1, &power, 1, vDSP_Length(half))
            }
        }
        // bands spaced evenly in pitch from 40 Hz to 16 kHz
        let low: Float = 40, high: Float = 16000, hz = rate / Float(n)
        var out = [Float](repeating: 0, count: Self.bands)
        for b in 0..<Self.bands {
            let from = low * powf(high / low, Float(b) / Float(Self.bands))
            let to = low * powf(high / low, Float(b + 1) / Float(Self.bands))
            let first = max(1, Int(from / hz)), last = min(half - 1, max(first, Int(to / hz)))
            let peak = power[first...last].max() ?? 0
            // amplitude in dBFS (the window and FFT scale fold into the offset), -60...0 dB to 0...1
            let db = 10 * log10f(peak + 1e-12) - 20 * log10f(Float(n) / 2)
            out[b] = min(1, max(0, (db + 60) / 60))
        }
        return out
    }
}
