package io.kojira.nosnya

import android.graphics.Bitmap
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import coil3.ImageLoader
import coil3.annotation.ExperimentalCoilApi
import coil3.decode.DataSource
import coil3.decode.ImageSource
import coil3.disk.DiskCache
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.key.Keyer
import coil3.request.Options
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import okio.Buffer

/** The first frame of a video as a picture (iOS VideoPoster). */
data class VideoFrame(val url: String)

class VideoFrameKeyer : Keyer<VideoFrame> {
    override fun key(data: VideoFrame, options: Options): String = "poster|${data.url}"
}

/** Reads a few ranges of the video, not all of it, and keeps the frame with the pictures on disk. */
@OptIn(ExperimentalCoilApi::class)
class VideoFrameFetcher(private val data: VideoFrame, private val options: Options, private val disk: DiskCache?) : Fetcher {
    private val key = "poster|${data.url}"

    override suspend fun fetch(): FetchResult = withContext(Dispatchers.IO) {
        kept() ?: gate.withPermit {
            val jpeg = read() ?: throw IOException("no frame in the video")
            keep(jpeg)
            SourceFetchResult(ImageSource(Buffer().write(jpeg), options.fileSystem), "image/jpeg", DataSource.NETWORK)
        }
    }

    private fun kept(): FetchResult? {
        val snapshot = disk?.openSnapshot(key) ?: return null
        return SourceFetchResult(ImageSource(snapshot.data, disk.fileSystem, key, snapshot), "image/jpeg", DataSource.DISK)
    }

    private fun read(): ByteArray? {
        val reader = MediaMetadataRetriever()
        return try {
            reader.setDataSource(VideoRanges(data.url))
            val frame = reader.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, FRAME_PX, FRAME_PX) ?: return null
            ByteArrayOutputStream().also { frame.compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray()
        } catch (_: RuntimeException) {
            // not a video, or not reachable
            null
        } finally {
            reader.release()
        }
    }

    private fun keep(jpeg: ByteArray) {
        val editor = disk?.openEditor(key) ?: return
        try {
            disk.fileSystem.write(editor.metadata) {}
            disk.fileSystem.write(editor.data) { write(jpeg) }
            editor.commit()
        } catch (_: IOException) {
            editor.abort()
        }
    }

    class Factory : Fetcher.Factory<VideoFrame> {
        override fun create(data: VideoFrame, options: Options, imageLoader: ImageLoader): Fetcher = VideoFrameFetcher(data, options, imageLoader.diskCache)
    }

    private companion object {
        const val FRAME_PX = 720
        /** videos read at a time */
        val gate = Semaphore(3)
    }
}

/**
 * A video on a server, read only where the system asks. (Given the address instead,
 * MediaMetadataRetriever loads tens of megabytes ahead.) Gives up on a server without
 * ranges, and after [MOST] bytes.
 */
private class VideoRanges(private val url: String) : MediaDataSource() {
    /** pieces by their number, the last used ones */
    private val pieces = object : LinkedHashMap<Long, ByteArray>(8, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<Long, ByteArray>) = size > 8
    }
    private var size = -1L
    private var loaded = 0L

    @Synchronized
    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (size == 0) return 0
        val piece = piece(position / PIECE) ?: return -1
        val from = (position % PIECE).toInt()
        if (from >= piece.size) return -1
        val n = minOf(size, piece.size - from)
        piece.copyInto(buffer, offset, from, from + n)
        return n
    }

    @Synchronized
    override fun getSize(): Long {
        if (size < 0) piece(0)
        return size
    }

    override fun close() {}

    private fun piece(i: Long): ByteArray? {
        pieces[i]?.let { return it }
        val start = i * PIECE
        if (size in 0..start) return null
        if (loaded >= MOST) throw IOException("read enough of the video")
        val request = Request.Builder().url(url).header("Range", "bytes=$start-${start + PIECE - 1}").build()
        return client.newCall(request).execute().use { r ->
            val total = r.header("Content-Range")?.substringAfterLast('/')?.toLongOrNull()
            if (r.code != 206 || total == null) throw IOException("the server sends no ranges")
            size = total
            r.body!!.bytes()
        }.also {
            loaded += it.size
            pieces[i] = it
        }
    }

    private companion object {
        const val PIECE = 128L * 1024
        const val MOST = 6L * 1024 * 1024
        val client by lazy { OkHttpClient.Builder().addInterceptor(userAgent).callTimeout(20, TimeUnit.SECONDS).build() }
    }
}
