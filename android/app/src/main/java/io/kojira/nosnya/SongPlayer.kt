package io.kojira.nosnya

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import android.os.Process
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.nosnya_core.SongAudio

/**
 * Streams a song from the core into an AudioTrack (iOS SongStream): the "song.mix"
 * thread tops up the ring from `SongAudio.nextChunk`, the "song.out" thread copies
 * from the ring into the track. No synthesis on the main thread.
 */
private class SongStream(private val song: SongAudio, val origin: Long, private val spectrum: SongSpectrum, private val ended: () -> Unit) {
    val ring = SongRing(CAPACITY)
    /** guards `cancelled` and each call of `nextChunk`, so after `cancel()` the song is never advanced again */
    private val lock = Any()
    @Volatile private var cancelled = false
    private var pending = FloatArray(0)
    private var offset = 0
    private val track: AudioTrack = AudioTrack.Builder()
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
        .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setSampleRate(RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
        .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT), BLOCK * 4 * 2))
        .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
        .setTransferMode(AudioTrack.MODE_STREAM)
        .build()

    /** song frame being rendered: `origin` plus the frames handed to the output (loops not wrapped) */
    val position: Long get() = origin + ring.played

    fun start() {
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
            // prefill before the output starts, so the first blocks are not padding
            var more = fill()
            if (cancelled) track.release() else startOutput()
            while (!cancelled && more) {
                Thread.sleep(5)
                more = fill()
            }
        }, "song.mix").start()
    }

    private fun startOutput() {
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val block = FloatArray(BLOCK)
            runCatching { track.play() }
            var sent = 0L
            while (!cancelled) {
                if (ring.drained) {
                    // let the track play out what it holds (at most a second), then report the end
                    val until = System.currentTimeMillis() + 1000
                    while (!cancelled && (track.playbackHeadPosition.toLong() and 0xFFFFFFFFL) < sent && System.currentTimeMillis() < until) Thread.sleep(5)
                    if (!cancelled) ended()
                    break
                }
                ring.render(block, BLOCK)
                spectrum.take(block, BLOCK)
                val n = track.write(block, 0, BLOCK, AudioTrack.WRITE_BLOCKING)
                if (n > 0) sent += n
            }
            runCatching { track.flush() }
            track.release()
        }, "song.out").start()
    }

    fun cancel() {
        synchronized(lock) { cancelled = true }
        // silent at once; emptying the buffer frees a blocked write, the output thread releases the track
        runCatching { track.pause(); track.flush() }
    }

    /** tops up the ring; false once the song has no more samples */
    private fun fill(): Boolean {
        while (true) {
            if (offset == pending.size) {
                val samples = synchronized(lock) { if (cancelled) null else song.nextChunk() } ?: return true
                pending = samples.toFloatArray()
                offset = 0
                if (pending.isEmpty()) {
                    ring.finish()
                    return false
                }
            }
            offset += ring.write(pending, offset, pending.size - offset)
            if (offset < pending.size) return true
        }
    }

    companion object {
        const val RATE = 44100
        /** about 0.5 s: several chunks of headroom for the producer */
        const val CAPACITY = 22050
        /** frames per write to the track */
        const val BLOCK = 256
    }
}

/** The one song player of the app (iOS SongPlayer): who plays (`owner`), where, and the levels. */
object SongPlayer {
    var owner by mutableStateOf<String?>(null)
        private set
    val spectrum = SongSpectrum()
    private var stream: SongStream? = null
    private var audio: SongAudio? = null
    private var generation = 0
    private val main = Handler(Looper.getMainLooper())

    /** frame within one pass of a song `frames` long (a loop wraps around) */
    fun position(frames: ULong): Long {
        val s = stream ?: return 0
        if (frames == 0uL) return 0
        return s.position % frames.toLong()
    }

    fun progress(frames: ULong): Double = if (frames == 0uL) 0.0 else position(frames).toDouble() / frames.toDouble()

    /** frames the output had to pad while more samples were still expected */
    val missing: Long get() = stream?.ring?.missing ?: 0

    /** continues the current song from `frame`, under the same owner */
    fun seek(frame: Long) {
        val a = audio ?: return
        val o = owner ?: return
        play(a, o, frame)
    }

    fun stop() {
        generation += 1
        owner = null
        stream?.cancel()
        stream = null
        audio = null
        spectrum.clear()
    }

    /** `from`: song frame to start at (0 = the beginning). Seeking runs on the mixing side of the stream. */
    fun play(song: SongAudio, token: String, from: Long = 0) {
        stop()
        val ticket = generation
        val origin = minOf(from.toULong(), song.frameCount())
        val s = SongStream(song, origin.toLong(), spectrum) {
            // a late end of an earlier song must not stop the current one
            main.post { if (generation == ticket) stop() }
        }
        if (from == 0L) song.rewind() else song.seek(origin)
        stream = s
        audio = song
        owner = token
        s.start()
    }
}
