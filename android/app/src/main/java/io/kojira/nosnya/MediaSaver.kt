package io.kojira.nosnya

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Environment
import android.os.StatFs
import android.provider.MediaStore
import android.widget.Toast
import androidx.annotation.OptIn
import androidx.compose.runtime.mutableStateMapOf
import androidx.core.content.contentValuesOf
import androidx.core.content.edit
import androidx.core.net.toUri
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultHttpDataSource
import coil3.SingletonImageLoader
import coil3.fetch.SourceFetchResult
import coil3.request.Options
import java.io.IOException
import java.io.OutputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okio.sink
import uniffi.nosnya_core.OpenedSvg

sealed interface SaveState {
    /** `progress`: 0 to 1, null while it is not known */
    data class Saving(val progress: Float?) : SaveState
    data object Done : SaveState
}

/**
 * Saves pictures and videos from the full-screen viewers to the photo library (Pictures/Nosnya,
 * Movies/Nosnya), the original file as it is. A save belongs to its URL, not to a screen: it goes
 * on when the viewer closes or shows another picture.
 */
object MediaSaver {
    private val states = mutableStateMapOf<String, SaveState>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    /** null: can be saved (again) */
    fun state(url: String): SaveState? = states[url]

    /** Main thread only. Does nothing while the same file is being saved or shows that it was. */
    fun save(context: Context, item: MediaItem, failedMessage: String) {
        val url = item.url
        if (url in states) return
        states[url] = SaveState.Saving(null)
        val app = context.applicationContext
        scope.launch {
            val saved = withContext(Dispatchers.IO) { runCatching { if (item.video) saveVideo(app, url) else savePicture(app, url) } }
            if (saved.isSuccess) {
                states[url] = SaveState.Done
                delay(DONE_MS)
            } else {
                // also when the viewer is gone
                Toast.makeText(app, failedMessage, Toast.LENGTH_SHORT).show()
            }
            states.remove(url)
        }
    }

    /** Takes the file the way pictures are shown: Coil's disk cache has the original, else its network fetcher gets it. */
    private suspend fun savePicture(context: Context, url: String) {
        // Coil would also read files of this app
        if (!url.startsWith("data:") && url.toUri().scheme?.lowercase() !in setOf("https", "http")) throw IOException("not a web address")
        val loader = SingletonImageLoader.get(context)
        val options = Options(context)
        val fetcher = loader.components.newFetcher(loader.components.map(url, options), options, loader)?.first
        val fetched = fetcher?.fetch() as? SourceFetchResult ?: throw IOException("no file")
        fetched.source.use { file ->
            val source = file.source()
            if (isSvg(source)) {
                val drawn = OpenedSvg().use { it.render(source.readByteArray(), SHARP_PX.toUInt()) }?.toBitmap()
                return writeBitmap(context, url, drawn ?: throw IOException("cannot draw the SVG"))
            }
            source.request(SavedFile.HEAD_BYTES.toLong())
            val head = source.buffer.snapshot(minOf(SavedFile.HEAD_BYTES.toLong(), source.buffer.size).toInt()).toByteArray()
            val type = SavedFile.type(head, fetched.mimeType)
            if (type == null) return writeBitmap(context, url, decode(ImageDecoder.createSource(file.file().toFile())))
            write(context, url, type) { out -> source.readAll(out.sink()) }
        }
    }

    /** Streams the file from the source ExoPlayer plays from, never all of it in memory. */
    @OptIn(UnstableApi::class)
    private fun saveVideo(context: Context, url: String) {
        val source = DefaultHttpDataSource.Factory().createDataSource()
        try {
            val length = source.open(DataSpec(url.toUri()))
            fun header(name: String) = source.responseHeaders.entries.firstOrNull { it.key.equals(name, ignoreCase = true) }?.value?.firstOrNull()
            if (isMissingFile(source.responseCode, header("X-Reason"))) throw IOException("the server does not have the file")
            val known = length != C.LENGTH_UNSET.toLong()
            if (known && (length > MAX_VIDEO_BYTES || length > StatFs(context.filesDir.path).availableBytes)) throw IOException("too large")
            val buffer = ByteArray(64 * 1024)
            var filled = 0
            while (filled < SavedFile.HEAD_BYTES) {
                val n = source.read(buffer, filled, buffer.size - filled)
                if (n == C.RESULT_END_OF_INPUT) break
                filled += n
            }
            val type = SavedFile.type(buffer.copyOf(minOf(filled, SavedFile.HEAD_BYTES)), header("Content-Type")) ?: throw IOException("not a video")
            write(context, url, type) { out ->
                var total = 0L
                var percent = -1
                var n = filled
                while (n != C.RESULT_END_OF_INPUT) {
                    total += n
                    if (total > MAX_VIDEO_BYTES) throw IOException("too large")
                    out.write(buffer, 0, n)
                    val now = if (known && length > 0) (total * 100 / length).toInt() else -1
                    if (now != percent) {
                        percent = now
                        states[url] = SaveState.Saving(if (now < 0) null else now / 100f)
                    }
                    n = source.read(buffer, 0, buffer.size)
                }
                if (known && total != length) throw IOException("cut off")
            }
        } finally {
            source.close()
        }
    }

    private fun decode(source: ImageDecoder.Source): Bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        if (info.size.width.toLong() * info.size.height > MAX_DECODED_PIXELS) throw IOException("too large")
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }

    private fun writeBitmap(context: Context, url: String, bitmap: Bitmap) {
        val (format, type) = if (bitmap.hasAlpha()) Bitmap.CompressFormat.PNG to SavedType("image/png", "png", video = false)
        else Bitmap.CompressFormat.JPEG to SavedType("image/jpeg", "jpg", video = false)
        write(context, url, type) { out -> if (!bitmap.compress(format, 95, out)) throw IOException("cannot convert") }
        bitmap.recycle()
    }

    /** A new entry of the photo library, hidden until `fill` has written all of it, deleted when that fails. */
    private fun write(context: Context, url: String, type: SavedType, fill: (OutputStream) -> Unit) {
        val resolver = context.contentResolver
        val volume = MediaStore.VOLUME_EXTERNAL_PRIMARY
        val collection = if (type.video) MediaStore.Video.Media.getContentUri(volume) else MediaStore.Images.Media.getContentUri(volume)
        val folder = (if (type.video) Environment.DIRECTORY_MOVIES else Environment.DIRECTORY_PICTURES) + "/Nosnya"
        fun insert(name: String): Uri? = resolver.insert(collection, contentValuesOf(
            MediaStore.MediaColumns.DISPLAY_NAME to "$name.${type.extension}",
            MediaStore.MediaColumns.MIME_TYPE to type.mime,
            MediaStore.MediaColumns.RELATIVE_PATH to folder,
            MediaStore.MediaColumns.IS_PENDING to 1,
        ))
        val name = SavedFile.name(url)
        // Android numbers files of the same name, but only up to about 30
        val uri = runCatching { insert(name) }.getOrNull() ?: insert("$name-${System.currentTimeMillis()}") ?: throw IOException("no new entry")
        try {
            noteUnfinished(context) { it + uri.toString() }
            (resolver.openOutputStream(uri) ?: throw IOException("cannot write")).use(fill)
            if (resolver.update(uri, contentValuesOf(MediaStore.MediaColumns.IS_PENDING to 0), null, null) != 1) throw IOException("the entry is gone")
        } catch (e: Throwable) {
            resolver.delete(uri, null, null)
            throw e
        } finally {
            noteUnfinished(context) { it - uri.toString() }
        }
    }

    /** Deletes what was half written when the app was ended. */
    fun deleteLeftovers(context: Context) {
        val left = unfinished(context)
        if (left.isEmpty()) return
        scope.launch(Dispatchers.IO) {
            left.forEach { uri -> runCatching { context.contentResolver.delete(uri.toUri(), null, null) } }
            noteUnfinished(context) { it - left }
        }
    }

    private fun prefs(context: Context) = context.getSharedPreferences("mediaSaver", Context.MODE_PRIVATE)
    private fun unfinished(context: Context): Set<String> = prefs(context).getStringSet(UNFINISHED, null).orEmpty().toSet()

    @Synchronized private fun noteUnfinished(context: Context, change: (Set<String>) -> Set<String>) =
        prefs(context).edit(commit = true) { putStringSet(UNFINISHED, change(unfinished(context))) }

    private const val UNFINISHED = "unfinished"
    private const val DONE_MS = 1500L
    private const val MAX_VIDEO_BYTES = 1L shl 30
    private const val MAX_DECODED_PIXELS = 64_000_000L
}
