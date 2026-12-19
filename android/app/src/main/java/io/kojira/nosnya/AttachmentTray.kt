package io.kojira.nosnya

import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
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
    /** what it is doing now (アップロード中 / 確認中) */
    var status by mutableStateOf<String?>(null)
    val busy: Boolean get() = status != null
}

/**
 * Photos for one composer (iOS AttachmentTray): picked in order, shown as
 * thumbnails, compressed and uploaded only when the post is sent, in the order
 * picked. A post never goes out with part of its photos.
 */
class AttachmentTray {
    val items = mutableStateListOf<Attachment>()
    var sending by mutableStateOf(false)
        private set
    var uploadError by mutableStateOf<String?>(null)
    val hasFailed: Boolean get() = items.any { it.error != null }
    val busy: Boolean get() = sending || items.any { it.busy }

    fun remove(a: Attachment) {
        if (sending) return
        uploadError = null
        items.remove(a)
        a.videoFile?.delete()
    }

    fun clear() {
        items.forEach { it.videoFile?.delete() }
        items.clear()
        uploadError = null
    }

    /** The text to post: what was typed, then the photo URLs, one per line. */
    fun compose(text: String): String = (listOf(text.trim()) + items.mapNotNull { it.url }).filter { it.isNotEmpty() }.joinToString("\n")

    /**
     * Adds picked photos and videos (up to 4 in all) and makes their thumbnails
     * off the main thread; videos are converted right away (iOS fillVideo).
     */
    suspend fun add(uris: List<Uri>, context: Context, couldNotLoad: String) {
        if (sending) return
        val resolver = context.contentResolver
        val added = uris.take(MAX - items.size).map { Attachment(it, resolver.getType(it)) }
        items.addAll(added)
        for (a in added) {
            if (a.isVideo) { fillVideo(a, context); continue }
            val thumb = withContext(Dispatchers.IO) { ImageCompressor.decode(resolver, a.uri, THUMB_PX) }
            if (thumb == null) a.error = couldNotLoad else a.preview = thumb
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
        a.status = context.getString(R.string.compressing)
        try {
            val r = VideoCompressor.compress(context, a.uri)
            if (a !in items) { r.file.delete(); return }
            a.preview = r.poster
            a.seconds = r.seconds
            a.videoFile = r.file
        } catch (e: Exception) {
            a.error = coreMessage(e)
        } finally {
            a.status = null
        }
    }

    /**
     * One image that uploads as soon as it is picked (profile icon / banner, iOS
     * AttachmentTray.replace): the previous one is dropped.
     */
    suspend fun replace(uri: Uri, model: AppModel, context: Context, labels: UploadLabels, couldNotLoad: String) {
        if (sending) return
        clear()
        add(listOf(uri), context, couldNotLoad)
        submit(model, context.contentResolver, labels) {}
    }

    /**
     * Uploads what is not uploaded yet, in order, then calls `post`. Stops if the
     * account changes meanwhile; on failure the message is in `uploadError`.
     */
    suspend fun submit(model: AppModel, resolver: ContentResolver, labels: UploadLabels, post: () -> Unit) {
        if (busy || hasFailed) return
        val owner = model.engine.myPubkey()
        sending = true
        uploadError = null
        try {
            for (a in items.toList()) {
                if (a.url != null) continue
                if (owner != model.engine.myPubkey()) return
                upload(a, model, resolver, labels)
            }
            if (owner == model.engine.myPubkey() && items.all { !it.url.isNullOrEmpty() }) post()
        } catch (e: Exception) {
            uploadError = coreMessage(e)
        } finally {
            sending = false
        }
    }

    private suspend fun upload(a: Attachment, model: AppModel, resolver: ContentResolver, labels: UploadLabels) {
        val settings = model.settings
        val level = Compression.of(settings.imageCompression)
        val file = a.videoFile
        val server = if (a.isVideo) model.animServer else model.blossomServer
        a.status = labels.uploading
        try {
            val url = withContext(Dispatchers.IO) {
                if (file != null) return@withContext model.engine.uploadMedia(file.readBytes(), "video/mp4", server).url
                val (data, mime) = ImageCompressor.compress(resolver, a.uri, a.mime, level, a.edits?.markup) ?: throw UploadException(labels.conversionFailed)
                model.engine.uploadMedia(data, mime, server).url
            }
            file?.delete()
            a.videoFile = null
            a.status = labels.checking
            waitUntilServed(url)
            a.url = url
        } catch (e: Exception) {
            a.error = coreMessage(e)
            throw e
        } finally {
            a.status = null
        }
    }

    private class UploadException(message: String) : Exception(message)

    companion object {
        const val MAX = 4
        private const val THUMB_PX = 240
        /** the photo shown in the editor (iOS Attachment.large) */
        const val EDIT_PX = 1600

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
                    try { c.responseCode in 200..299 } finally { c.disconnect() }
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
