package io.kojira.nosnya

import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** One photo or video waiting to be posted (iOS Attachment). It stays on the device until the post is sent. */
class Attachment(val uri: Uri, val mime: String?) {
    val isVideo: Boolean = mime?.startsWith("video/") == true
    /** the converted video, deleted once uploaded or removed */
    var videoFile by mutableStateOf<File?>(null)
    var seconds by mutableStateOf(0.0)
    var preview by mutableStateOf<Bitmap?>(null)
    /** photo edits (drawing, crop, stamps), applied again at upload size */
    var edits by mutableStateOf<PhotoEditDoc?>(null)
    /** photos of a post can be edited; GIFs (animation) and videos cannot */
    val editable: Boolean get() = !isVideo && mime != "image/gif"
    var url by mutableStateOf<String?>(null)
    var error by mutableStateOf<String?>(null)
    /** what it is doing now (軽くしています / アップロード中 / 確認中) */
    var status by mutableStateOf<String?>(null)
    /** read and converted: can be uploaded */
    val ready: Boolean get() = if (isVideo) videoFile != null else preview != null
    val busy: Boolean get() = url == null && error == null && (!ready || status != null)
    /** reading, converting or uploading it; stopped when it is taken out */
    internal var job: Job? = null
}

/**
 * Photos and videos for one composer (iOS AttachmentTray): picked in order, shown as
 * thumbnails, compressed and uploaded only when the post is sent, posted in the order
 * picked. A post never goes out with part of its photos.
 * Used on the main thread; what blocks runs in [away].
 */
class AttachmentTray {
    val items = mutableStateListOf<Attachment>()
    var sending by mutableStateOf(false)
        private set
    var uploadError by mutableStateOf<String?>(null)
    /** something could not be read (a failed upload is simply tried again by sending) */
    val hasFailed: Boolean get() = items.any { it.error != null && !it.ready }
    val busy: Boolean get() = sending || items.any { it.busy }
    /** an upload ended, or the items changed: the submission under way takes its next step */
    private val changed = Channel<Unit>(Channel.CONFLATED)

    /** Also while sending: the rest goes on. Taking out the last one stops the post. */
    fun remove(a: Attachment) {
        uploadError = null
        items.remove(a)
        drop(a)
        changed.trySend(Unit)
    }

    fun clear() {
        items.forEach(::drop)
        items.clear()
        uploadError = null
    }

    private fun drop(a: Attachment) {
        a.job?.cancel()
        a.videoFile?.delete()
    }

    /** The text to post: what was typed, then the photo URLs, one per line. */
    fun compose(text: String): String = (listOf(text.trim()) + items.mapNotNull { it.url }).filter { it.isNotEmpty() }.joinToString("\n")

    /**
     * Adds picked photos and videos (up to [MAX] in all), each in its place at once;
     * thumbnails are made and videos converted one at a time (iOS fill / fillVideo).
     */
    suspend fun add(uris: List<Uri>, context: Context) = coroutineScope {
        if (sending) return@coroutineScope
        val added = uris.take(MAX - items.size).map { Attachment(it, context.contentResolver.getType(it)) }
        items.addAll(added)
        for (a in added) a.job = launch { read(a, context) }
    }

    private suspend fun read(a: Attachment, context: Context) {
        if (a.isVideo) { fillVideo(a, context); return }
        val thumb = away { decoding.withLock { ImageCompressor.decode(context.contentResolver, a.uri, THUMB_PX) } }
        if (thumb == null) fail(a, context.getString(R.string.could_not_load)) else a.preview = thumb
    }

    private fun fail(a: Attachment, why: String) {
        a.error = why
        uploadError = why
    }

    /** Tries only this one again: reads it again, or uploads it again (the post still waits for "send"). */
    suspend fun retry(a: Attachment, model: AppModel, context: Context, labels: UploadLabels) = coroutineScope {
        if (a.error == null) return@coroutineScope
        uploadError = null
        a.error = null
        when {
            !a.ready -> a.job = launch { read(a, context) }
            sending -> changed.trySend(Unit)
            else -> start(a, model, context.contentResolver, labels)
        }
    }

    /** Takes the editor's result: the new thumbnail, and the photo uploads again with the edits. */
    fun apply(doc: PhotoEditDoc, image: Bitmap, to: Attachment) {
        if (sending) return
        to.edits = doc
        to.url = null
        to.error = null
        val k = THUMB_PX.toFloat() / maxOf(image.width, image.height)
        to.preview = if (k < 1) Bitmap.createScaledBitmap(image, maxOf(1, (image.width * k).toInt()), maxOf(1, (image.height * k).toInt()), true) else image
        uploadError = null
    }

    private suspend fun fillVideo(a: Attachment, context: Context) {
        a.status = context.getString(R.string.loading)
        try {
            converting.withLock {
                a.status = context.getString(R.string.compressing)
                val r = VideoCompressor.compress(context, a.uri)
                a.preview = r.poster
                a.seconds = r.seconds
                a.videoFile = r.file
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            fail(a, coreMessage(e))
        } finally {
            a.status = null
        }
    }

    /**
     * One image that uploads as soon as it is picked (profile icon / banner, iOS
     * AttachmentTray.replace): the previous one is dropped.
     */
    suspend fun replace(uri: Uri, model: AppModel, context: Context, labels: UploadLabels) {
        if (sending) return
        clear()
        add(listOf(uri), context)
        submit(model, context.contentResolver, labels) {}
    }

    /**
     * Uploads what is not uploaded yet, [UPLOADS] at a time, then calls `post`. When one
     * fails the others still finish and nothing is posted. Stops if the account changes
     * meanwhile, or when the caller is cancelled (the screen was closed).
     */
    suspend fun submit(model: AppModel, resolver: ContentResolver, labels: UploadLabels, post: () -> Unit) {
        if (busy || hasFailed) return
        val owner = model.engine.myPubkey()
        val hadItems = items.isNotEmpty()
        sending = true
        uploadError = null
        items.forEach { it.error = null }
        try {
            coroutineScope {
                while (true) {
                    if (owner != model.engine.myPubkey()) { coroutineContext.cancelChildren(); return@coroutineScope }
                    val running = items.count { it.status != null }
                    val waiting = items.filter { it.url == null && it.error == null && it.status == null }
                    if (running == 0 && waiting.isEmpty()) break
                    waiting.take(maxOf(0, UPLOADS - running)).forEach { start(it, model, resolver, labels) }
                    changed.receive()
                }
            }
            val complete = items.all { !it.url.isNullOrEmpty() } && (items.isNotEmpty() || !hadItems)
            if (complete && owner == model.engine.myPubkey()) post()
        } finally {
            sending = false
        }
    }

    private fun CoroutineScope.start(a: Attachment, model: AppModel, resolver: ContentResolver, labels: UploadLabels) {
        a.status = labels.uploading
        a.job = launch {
            try {
                upload(a, model, resolver, labels)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // stays with it and leaves the others alone
                fail(a, coreMessage(e))
            } finally {
                a.status = null
                changed.trySend(Unit)
            }
        }
    }

    private suspend fun upload(a: Attachment, model: AppModel, resolver: ContentResolver, labels: UploadLabels) {
        val level = Compression.of(model.settings.imageCompression)
        val file = a.videoFile
        val markup = a.edits?.markup
        val server = if (a.isVideo) model.animServer else model.blossomServer
        val url = away {
            // a video is held in memory while it is sent: one at a time
            if (file != null) return@away sendingVideo.withLock { model.engine.uploadMedia(file.readBytes(), "video/mp4", server).url }
            val (data, mime) = decoding.withLock { ImageCompressor.compress(resolver, a.uri, a.mime, level, markup) } ?: throw UploadException(labels.conversionFailed)
            model.engine.uploadMedia(data, mime, server).url
        }
        a.status = labels.checking
        away { waitUntilServed(url) }
        a.url = url
        file?.delete()
        a.videoFile = null
    }

    private class UploadException(message: String) : Exception(message)

    companion object {
        /** photos and videos in one post */
        const val MAX = 10
        /** uploads running at the same time */
        private const val UPLOADS = 2
        /** full photos are decoded, and videos converted or sent, one at a time however many are attached */
        private val decoding = Mutex()
        private val converting = Mutex()
        private val sendingVideo = Mutex()
        private const val THUMB_PX = 240
        /** the photo shown in the editor (iOS Attachment.large) */
        const val EDIT_PX = 1600

        /**
         * Blocking work that a cancelled caller does not wait for: an upload cannot be
         * stopped half way, and taking a photo out must not hold up the others.
         */
        private val background = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        private suspend fun <T> away(work: suspend () -> T): T {
            val result = background.async { work() }
            try { return result.await() } finally { result.cancel() }
        }

        /**
         * Some servers answer the upload before the file can be fetched: HEAD it
         * until it is there (at most 20 s), as iOS ImageLoader.waitUntilServed.
         */
        suspend fun waitUntilServed(url: String, seconds: Int = 20): Boolean = withContext(Dispatchers.IO) {
            val end = System.currentTimeMillis() + seconds * 1000L
            var wait = 500L
            while (System.currentTimeMillis() < end) {
                val ok = runCatching {
                    val c = URL(url).openConnection() as HttpURLConnection
                    c.requestMethod = "HEAD"
                    c.useCaches = false
                    c.connectTimeout = 5000
                    c.readTimeout = 5000
                    try { c.responseCode in 200..299 && !isMissingFile(c.responseCode, c.getHeaderField("X-Reason")) } finally { c.disconnect() }
                }.getOrDefault(false)
                if (ok) return@withContext true
                delay(wait)
                wait = minOf(wait * 2, 4000L)
            }
            false
        }
    }
}

/** Localized status lines for the tray (resolved in composition). */
class UploadLabels(val uploading: String, val checking: String, val conversionFailed: String)

/** The tray of one composer; what it holds goes when the composer goes. */
@Composable
fun rememberAttachmentTray(): AttachmentTray {
    val tray = remember { AttachmentTray() }
    DisposableEffect(tray) { onDispose { tray.clear() } }
    return tray
}
