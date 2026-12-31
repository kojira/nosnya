package io.kojira.nosnya

import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Single-producer, single-consumer sample ring for song playback (iOS SongRing.c).
 * The mixing thread writes samples; the output thread reads them without locks or
 * allocation. Frames the output needed but could not get (before the producer
 * finished) are counted as missing.
 */
class SongRing(private val capacity: Int) {
    private val samples = FloatArray(capacity)
    // monotonic positions; the producer owns `written`, the output thread owns `read`
    private val written = AtomicLong(0)
    private val read = AtomicLong(0)
    private val missingFrames = AtomicLong(0)
    private val finished = AtomicBoolean(false)

    /** Producer: copies up to `count` samples from `source[offset]`; returns how many fit. */
    fun write(source: FloatArray, offset: Int, count: Int): Int {
        val w = written.get()
        val space = capacity - (w - read.get())
        val n = minOf(count.toLong(), space).toInt()
        for (i in 0 until n) samples[((w + i) % capacity).toInt()] = source[offset + i]
        written.set(w + n)
        return n
    }

    /** Producer: no more samples will be written. */
    fun finish() = finished.set(true)

    /** Output thread: fills `count` frames, padding with zeros when the ring is empty. */
    fun render(destination: FloatArray, count: Int) {
        // read `finished` first: if it was set, every sample is already published
        val done = finished.get()
        val r = read.get()
        val n = minOf(count.toLong(), written.get() - r).toInt()
        for (i in 0 until n) destination[i] = samples[((r + i) % capacity).toInt()]
        if (n < count) {
            destination.fill(0f, n, count)
            if (!done) missingFrames.addAndGet((count - n).toLong())
        }
        read.set(r + n)
    }

    /** song frames handed to the output so far */
    val played: Long get() = read.get()
    /** frames the output had to pad while more samples were still expected */
    val missing: Long get() = missingFrames.get()
    /** true once the producer finished and every written sample was rendered */
    val drained: Boolean get() = finished.get() && read.get() == written.get()
}
