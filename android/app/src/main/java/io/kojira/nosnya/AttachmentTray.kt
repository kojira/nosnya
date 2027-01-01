package io.kojira.nosnya

import android.app.Activity
import android.content.ContentResolver
import android.content.Context
import android.content.ContextWrapper
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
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
import kotlinx.coroutines.withTimeoutOrNull

/** One photo or video waiting to be posted (iOS Attachment). It stays on the device until the post is sent. */
class Attachment(private val source: Uri, mime: String?, private val pasted: File? = null, private var release: (() -> Unit)? = null) {
    /** where to read it: the photo picked, or our own copy of a pasted one (its source may be readable only for a moment) */
    val uri: Uri = pasted?.let(Uri::fromFile) ?: source
    var mime = mime
        private set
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
    @Volatile private var dropped = false

    /** Copies a pasted picture into the cache; false when it cannot be read or is too large. Blocks. */
    internal fun fetch(resolver: ContentResolver): Boolean {
        val file = pasted ?: return true
        if (file.exists()) return true
        file.parentFile?.mkdirs()
        // complete or not there at all: a copy that was given up may still be running
        val part = File(file.path + "-" + UUID.randomUUID())
        try {
            val whole = resolver.openInputStream(source)?.use { from -> part.outputStream().use { PastedImages.copy(from, it, PastedImages.MAX_BYTES) { dropped } } }
            if (whole != true) return false
            if (PastedImages.isGif(part.inputStream().use { s -> ByteArray(6).also { s.read(it) } })) mime = "image/gif"
            if (!part.renameTo(file)) return false
        } catch (_: Exception) {
            // the other app's provider can fail in any way
            return false
        } finally {
            part.delete()
            if (dropped) file.delete()
        }
        letGo()
        return true
    }

    /** It is not going to be posted, or it was: its files go. */
    internal fun drop() {
        dropped = true
        job?.cancel()
        videoFile?.delete()
        pasted?.delete()
        letGo()
    }

    /** the keyboard's permission to read the source, held until it is copied */
    @Synchronized private fun letGo() {
        release?.invoke()
        release = null
    }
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
    /** no cover was found for the song put in; shown for a moment */
    var coverMissing by mutableStateOf(false)
        private set
    private var coverSearch: Job? = null
    private val own = MainScope()
    /** something could not be read (a failed upload is simply tried again by sending) */
    val hasFailed: Boolean get() = items.any { it.error != null && !it.ready }
    /** pasted pictures whose kind is being asked for: they are about to appear in [items] */
    private var arriving by mutableIntStateOf(0)
    /** what the photo button needs too: room, and not sending */
    val canAdd: Boolean get() = !sending && items.size < MAX
    val busy: Boolean get() = sending || arriving > 0 || items.any { it.busy }
    /** an upload ended, or the items changed: the submission under way takes its next step */
    private val changed = Channel<Unit>(Channel.CONFLATED)

    /** Also while sending: the rest goes on. Taking out the last one stops the post. */
    fun remove(a: Attachment) {
        uploadError = null
        items.remove(a)
        a.drop()
        changed.trySend(Unit)
    }

    fun clear() {
        items.forEach { it.drop() }
        items.clear()
        uploadError = null
        forgetCover()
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

    /**
     * Adds pasted pictures like picked ones, from copies of our own. `declared`: the types the
     * clipboard or the keyboard names; `release`: called when the source is not needed any more.
     */
    suspend fun addPasted(uris: List<Uri>, declared: List<String>, context: Context, release: (() -> Unit)? = null) = coroutineScope {
        val resolver = context.contentResolver
        arriving++
        val added = try {
            val types = away { uris.map { runCatching { resolver.getType(it) }.getOrNull() } }
            val room = if (sending) 0 else MAX - items.size
            PastedImages.choose(types, declared, room).map { i -> Attachment(uris[i], types[i], File(pastedDir(context), UUID.randomUUID().toString()), release) }.also(items::addAll)
        } catch (e: CancellationException) {
            release?.invoke()
            throw e
        } finally {
            arriving--
        }
        if (added.isEmpty()) release?.invoke()
        for (a in added) a.job = launch { read(a, context) }
    }

    /**
     * Looks for the cover of a song and adds it when found. Posting, emptying or closing the
     * composer, another account or another song put in stops it (iOS findCover).
     */
    fun findCover(model: AppModel, context: Context, find: () -> ByteArray?) {
        forgetCover()
        val owner = model.engine.myPubkey()
        coverSearch = own.launch {
            val found = withTimeoutOrNull(COVER_MS) { away { find()?.takeIf(::isPicture) } }
            if (sending || owner != model.engine.myPubkey()) return@launch
            if (found != null) {
                // from here it is a picture of the post like any other
                coverSearch = null
                add(found, context)
                return@launch
            }
            coverMissing = true
            delay(5_000)
            coverMissing = false
        }
    }

    fun forgetCover() {
        coverSearch?.cancel()
        coverSearch = null
        coverMissing = false
    }

    private fun isPicture(bytes: ByteArray): Boolean {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        return size.outWidth > 0 && size.outHeight > 0
    }

    /** Adds a song's cover like a pasted picture, if there is still room for it. */
    private suspend fun add(cover: ByteArray, context: Context) = coroutineScope {
        arriving++
        val file = File(pastedDir(context), UUID.randomUUID().toString())
        try {
            val written = away {
                file.parentFile?.mkdirs()
                runCatching { file.writeBytes(cover) }.isSuccess
            }
            if (!written || !canAdd) { file.delete(); return@coroutineScope }
        } finally {
            arriving--
        }
        val a = Attachment(Uri.fromFile(file), "image/png", file)
        items.add(a)
        a.job = launch { read(a, context) }
    }

    /** After a rotation: what was being read when the old screen went is read again. */
    suspend fun resume(context: Context) = coroutineScope {
        for (a in items) if (!a.ready && a.error == null && a.job?.isActive != true) a.job = launch { read(a, context) }
    }

    private suspend fun read(a: Attachment, context: Context) {
        if (a.isVideo) { fillVideo(a, context); return }
        val thumb = away { if (a.fetch(context.contentResolver)) decoding.withLock { ImageCompressor.decode(context.contentResolver, a.uri, THUMB_PX) } else null }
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
        forgetCover()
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
        /** a music app that does not answer is not waited for longer */
        private const val COVER_MS = 20_000L

        private fun pastedDir(context: Context) = File(context.cacheDir, "pasted")

        /** At launch: copies left by a process that was ended while composing. */
        fun deleteLeftovers(context: Context) { pastedDir(context).deleteRecursively() }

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

/** The trays of the open composers; kept here so that they outlive a rotation. */
class ComposerTrays {
    private val trays = mutableMapOf<String, AttachmentTray>()
    fun get(key: String): AttachmentTray = trays.getOrPut(key) { AttachmentTray() }
    fun close(key: String) { trays.remove(key)?.clear() }
    fun closeAll() { trays.keys.toList().forEach(::close) }
}

/** The tray of one post being written: stays, like its text, when the screen is rotated, and goes when the composer goes. */
@Composable
fun rememberComposerTray(model: AppModel): AttachmentTray {
    val key = rememberSaveable { UUID.randomUUID().toString() }
    val tray = remember(key) { model.composerTrays.get(key) }
    val context = LocalContext.current
    DisposableEffect(key) { onDispose { if (!isRotating(context)) model.composerTrays.close(key) } }
    LaunchedEffect(tray) { tray.resume(context) }
    return tray
}

private tailrec fun isRotating(context: Context): Boolean = when (context) {
    is Activity -> context.isChangingConfigurations
    is ContextWrapper -> isRotating(context.baseContext)
    else -> false
}

/** The tray of one picture field; what it holds goes when the field goes. */
@Composable
fun rememberAttachmentTray(): AttachmentTray {
    val tray = remember { AttachmentTray() }
    DisposableEffect(tray) { onDispose { tray.clear() } }
    return tray
}
