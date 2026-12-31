package io.kojira.nosnya

import android.os.SystemClock
import java.util.concurrent.Executors
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin

/**
 * Band levels (0..1, low notes first) of what the song player outputs (iOS SongSpectrum).
 * The output thread only copies samples; the FFT runs on its own thread, every
 * [INTERVAL] seconds.
 */
class SongSpectrum {
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "song.spectrum").apply { priority = Thread.MIN_PRIORITY } }
    private val lock = Any()
    /** per band: the last peak and when it was reached (seconds); bars fall from it slowly */
    private val peaks = FloatArray(BANDS)
    private val peakTimes = DoubleArray(BANDS)
    private var busy = false
    private var last = 0.0
    private val window = FloatArray(SIZE) { (0.5 - 0.5 * cos(2 * PI * it / SIZE)).toFloat() }

    /** band levels now: up at once, down slowly; zero while nothing plays */
    fun levels(now: Double = uptime()): FloatArray = synchronized(lock) { FloatArray(BANDS) { held(peaks[it], peakTimes[it], now) } }

    fun clear() = synchronized(lock) { peaks.fill(0f) }

    /** the last SIZE samples played (output thread only): blocks are smaller than one FFT */
    private val recent = FloatArray(SIZE)
    private var filled = 0

    /** Output thread: the samples just written (`count` from `source[0]`). Keeps the last SIZE of them. */
    fun take(source: FloatArray, count: Int) {
        val n = min(count, SIZE)
        System.arraycopy(recent, n, recent, 0, SIZE - n)
        System.arraycopy(source, count - n, recent, SIZE - n, n)
        filled = min(SIZE, filled + n)
        if (filled < SIZE) return
        val now = uptime()
        synchronized(lock) {
            if (busy || now - last < INTERVAL) return
            busy = true
            last = now
        }
        val samples = recent.copyOf()
        worker.execute {
            val bands = analyze(samples)
            val at = uptime()
            synchronized(lock) {
                for (b in 0 until BANDS) if (bands[b] >= held(peaks[b], peakTimes[b], at)) { peaks[b] = bands[b]; peakTimes[b] = at }
                busy = false
            }
        }
    }

    private fun analyze(input: FloatArray): FloatArray {
        val n = SIZE
        val half = n / 2
        val re = FloatArray(n)
        val im = FloatArray(n)
        for (i in input.indices) re[i] = input[i] * window[i]
        fft(re, im)
        val low = 40f
        val high = 16000f
        val hz = 44100f / n
        val out = FloatArray(BANDS)
        for (b in 0 until BANDS) {
            val from = low * (high / low).pow(b.toFloat() / BANDS)
            val to = low * (high / low).pow((b + 1).toFloat() / BANDS)
            val first = max(1, (from / hz).toInt())
            val lastBin = min(half - 1, max(first, (to / hz).toInt()))
            var peak = 0f
            for (k in first..lastBin) peak = max(peak, re[k] * re[k] + im[k] * im[k])
            // amplitude in dBFS, -60...0 dB to 0...1 (the Hann window halves the amplitude)
            val db = 10 * log10(peak + 1e-12f) - 20 * log10(n / 4f)
            out[b] = ((db + 60) / 60).coerceIn(0f, 1f)
        }
        return out
    }

    companion object {
        const val BANDS = 40
        private const val SIZE = 2048
        /**
         * seconds between analyses: the iOS mixer tap delivers 100 ms buffers (its shortest),
         * so levels step 10 times a second there. A rise then comes in one step, which is what
         * the sparks and the low-note hits of [SpectrumScene] react to; at 30 per second the
         * same rise is split over three frames and stays under their thresholds.
         */
        private const val INTERVAL = 0.1
        /** level lost per second after a peak */
        private const val FALL = 1.2f

        fun uptime(): Double = SystemClock.uptimeMillis() / 1000.0

        private fun held(peak: Float, since: Double, now: Double): Float = max(0f, peak - FALL * max(0.0, now - since).toFloat())

        /** in-place iterative radix-2 FFT */
        private fun fft(re: FloatArray, im: FloatArray) {
            val n = re.size
            var j = 0
            for (i in 1 until n) {
                var bit = n shr 1
                while (j and bit != 0) { j = j xor bit; bit = bit shr 1 }
                j = j xor bit
                if (i < j) { re[i] = re[j].also { re[j] = re[i] }; im[i] = im[j].also { im[j] = im[i] } }
            }
            var len = 2
            while (len <= n) {
                val ang = -2 * PI / len
                val wr = cos(ang).toFloat()
                val wi = sin(ang).toFloat()
                for (s in 0 until n step len) {
                    var cr = 1f
                    var ci = 0f
                    for (k in 0 until len / 2) {
                        val a = s + k
                        val b = a + len / 2
                        val tr = re[b] * cr - im[b] * ci
                        val ti = re[b] * ci + im[b] * cr
                        re[b] = re[a] - tr; im[b] = im[a] - ti
                        re[a] += tr; im[a] += ti
                        val nr = cr * wr - ci * wi
                        ci = cr * wi + ci * wr
                        cr = nr
                    }
                }
                len = len shl 1
            }
        }
    }
}
