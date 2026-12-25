package io.kojira.nosnya

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.BadgeDraft
import uniffi.nosnya_core.BadgePictureUrls
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.MadeBadge
import uniffi.nosnya_core.Profile

/** What the badge editor shows. */
enum class BadgeStep { Form, Drawings, Crop }

/** Messages of our own, translated by [badgeMessage] like the core's. */
const val PICTURE_UNREADABLE = "読み込めませんでした"
const val PICTURE_NOT_CONVERTED = "画像を変換できませんでした"

/**
 * A badge being made or changed (`badge` null: a new one). Kept with its route in the AppModel,
 * so it and the save going on outlive a rotation; everything stays when a step fails.
 */
class BadgeMaking(private val model: AppModel, context: Context, val badge: MadeBadge?) {
    private val resolver = context.applicationContext.contentResolver
    private val scope = MainScope()
    var name by mutableStateOf(badge?.name ?: "")
    var about by mutableStateOf(badge?.description ?: "")
    var step by mutableStateOf(BadgeStep.Form)

    /** the new picture, square */
    var picture by mutableStateOf<Bitmap?>(null)
        private set

    /** the picture being cropped */
    var crop by mutableStateOf<PhotoEditDoc?>(null)
        private set
    var reading by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var saved by mutableStateOf(false)
        private set

    // what of the picture is uploaded already (kept when a later step fails)
    private var imageUrl: String? = null
    private var thumbUrl: String? = null

    val changed get() = picture != null || name.trim() != (badge?.name ?: "") || about != (badge?.description ?: "")
    val ready get() = name.isNotBlank() && !reading && if (badge == null) picture != null else changed

    fun photo(uri: Uri) = cut { ImageCompressor.decode(resolver, uri, PHOTO_PX) }

    fun drawing(load: () -> Drawing?) = cut { load()?.let { DrawRender.bitmap(it, SIDE.toFloat(), pixelSharp = true) } }

    private fun cut(read: () -> Bitmap?) {
        if (reading) return
        step = BadgeStep.Form
        error = null
        reading = true
        scope.launch {
            val b = withContext(Dispatchers.IO) { runCatching(read).getOrNull() }
            reading = false
            if (b == null) error = PICTURE_UNREADABLE
            else {
                crop = PhotoEditDoc(b).apply { chooseCropAspect(CropAspect.Square) }
                step = BadgeStep.Crop
            }
        }
    }

    fun endCrop(use: Boolean) {
        crop?.takeIf { use }?.let { doc ->
            val photo = doc.photo
            val r = doc.markup.cropOrFull.rect
            val side = min(min(r.width(), r.height()).roundToInt(), min(photo.width, photo.height)).coerceAtLeast(1)
            val x = r.left.roundToInt().coerceIn(0, photo.width - side)
            val y = r.top.roundToInt().coerceIn(0, photo.height - side)
            picture = shrunk(Bitmap.createBitmap(photo, x, y, side, side), SIDE)
            imageUrl = null
            thumbUrl = null
        }
        crop = null
        step = BadgeStep.Form
    }

    /** Off the main thread: uploads, then a signer that may be another app. */
    fun save() {
        if (busy || !ready) return
        busy = true
        error = null
        val picture = picture
        val newName = name.trim().takeIf { it != badge?.name }
        val newAbout = about.takeIf { it != badge?.description }
        scope.launch {
            runCatching {
                val urls = picture?.let { full ->
                    val thumb = withContext(Dispatchers.Default) { shrunk(full, THUMB_SIDE) }
                    val image = imageUrl ?: upload(full).also { imageUrl = it }
                    val small = thumbUrl ?: upload(thumb).also { thumbUrl = it }
                    AttachmentTray.waitUntilServed(small)
                    BadgePictureUrls(image, full.width.toUInt(), small, thumb.width.toUInt())
                }
                model.read { it.saveBadge(BadgeDraft(badge?.id, newName, newAbout, urls)) }
            }.onSuccess { saved = true }.onFailure { error = coreMessage(it) }
            busy = false
            model.bump()
        }
    }

    private suspend fun upload(b: Bitmap): String {
        val server = model.blossomServer
        return withContext(Dispatchers.IO) {
            val data = runCatching { ImageCompressor.webp(b, Compression.Original) }.getOrNull() ?: error(PICTURE_NOT_CONVERTED)
            model.engine.uploadMedia(data, "image/webp", server).url
        }
    }

    private companion object {
        const val PHOTO_PX = 2560
        const val SIDE = 1024
        const val THUMB_SIDE = 256

        /** Square, at most `side`; halved step by step, so fine lines are not skipped. */
        fun shrunk(b: Bitmap, side: Int): Bitmap {
            var now = b
            while (now.width > side) {
                val next = max(side, now.width / 2)
                now = Bitmap.createScaledBitmap(now, next, next, true)
            }
            return now
        }
    }
}

/** Giving a badge: who was chosen, and the sending going on. Kept with its route like [BadgeMaking]. */
class BadgeGiving(private val model: AppModel) {
    private val scope = MainScope()
    val people = mutableStateListOf<Profile>()
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    /** how many got it, once sent */
    var sent by mutableIntStateOf(0)
        private set

    fun add(p: Profile) {
        if (people.none { it.pubkey == p.pubkey }) people.add(p)
    }

    /** The people stay chosen when it was refused or could not be sent. */
    fun give(id: String, to: List<String>) {
        if (busy || sent > 0) return
        busy = true
        error = null
        scope.launch {
            runCatching { model.read { it.giveBadge(id, to) } }.onSuccess { sent = it.toInt() }.onFailure { error = coreMessage(it) }
            busy = false
            model.bump()
        }
    }
}
