package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.RectF
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import java.lang.ref.WeakReference

enum class PhotoTool { Pen, Eraser, Fill, Mosaic, Stamp }

/** the picture of the chosen custom emoji (an ordinary emoji is always Ready) */
enum class StampLoad { Ready, Loading, Failed }

/**
 * Editing state of one photo (iOS DrawDocument used by PhotoEditor): the
 * markup with undo / redo (50 steps), and the tool settings. Kept on the
 * attachment once done; a second edit continues in a copy of it (`previous`),
 * so that cancelling leaves the finished one as it was.
 */
class PhotoEditDoc(photo: Bitmap, previous: PhotoEditDoc? = null) {
    /** decoded for as long as the editor is open */
    var photo by mutableStateOf(photo)
    /** the edits stay with the attachment, not the photo (megabytes each) */
    fun dropPhoto() { photo = Bitmap.createBitmap(1, 1, Bitmap.Config.ALPHA_8) }

    var markup by mutableStateOf(PhotoMarkup(photo.width.toFloat(), photo.height.toFloat()))
        private set
    var tool by mutableStateOf(PhotoTool.Pen)
    var ink by mutableStateOf(InkBrush.Round)
    var color by mutableIntStateOf(0xFF222222.toInt())
    var width by mutableFloatStateOf(4f)
    var mosaicWidth by mutableFloatStateOf(70f)
    var blockSize by mutableFloatStateOf(18f)
    var cropAspect by mutableStateOf(CropAspect.Free)
        private set
    /** placed by the next tap in the stamp tool (see `chooseStamp`) */
    var stampChoice by mutableStateOf(ReactionChoice("😺"))
        private set
    /** the picture of a custom `stampChoice` */
    private var stampImage: Bitmap? = null
    /** pictures already read, by URL, for as long as a stamp or an undo step holds them */
    private val stampImages = HashMap<String, WeakReference<Bitmap>>()
    var stampLoad by mutableStateOf(StampLoad.Ready)
        private set
    var selectedStamp by mutableStateOf<Long?>(null)
    val recentColors = mutableStateListOf(0xFF222222.toInt(), 0xFFE94560.toInt(), 0xFF4D96FF.toInt(), 0xFF3DD6A3.toInt(), 0xFFFFB648.toInt(), 0xFFFFFFFF.toInt())
    var notice by mutableStateOf<String?>(null)
    private val undoStack = ArrayDeque<PhotoMarkup>()
    private val redoStack = ArrayDeque<PhotoMarkup>()
    var canUndo by mutableStateOf(false)
        private set
    var canRedo by mutableStateOf(false)
        private set
    /** markup before the current stamp gesture; pushed to undo only when something changed */
    private var stampsBefore: PhotoMarkup? = null
    private var nextId = 1L

    init {
        if (previous != null) {
            markup = previous.markup
            tool = previous.tool
            ink = previous.ink
            color = previous.color
            width = previous.width
            mosaicWidth = previous.mosaicWidth
            blockSize = previous.blockSize
            cropAspect = previous.cropAspect
            stampChoice = previous.stampChoice
            stampImage = previous.stampImage
            stampImages.putAll(previous.stampImages)
            // still being read when the editor closed: the editor reads it again
            stampLoad = if (stampChoice.isCustom && stampImage == null) StampLoad.Failed else StampLoad.Ready
            recentColors.clear()
            recentColors.addAll(previous.recentColors)
            undoStack.addAll(previous.undoStack)
            redoStack.addAll(previous.redoStack)
            nextId = previous.nextId
            sync()
        }
    }

    private fun push(m: PhotoMarkup) {
        undoStack.addLast(m)
        if (undoStack.size > 50) undoStack.removeFirst()
        redoStack.clear()
        sync()
    }
    private fun change(next: PhotoMarkup) { if (next != markup) { push(markup); markup = next } }
    private fun sync() { canUndo = undoStack.isNotEmpty(); canRedo = redoStack.isNotEmpty() }
    private fun dropMissingSelection() { if (markup.stamps.none { it.id == selectedStamp }) selectedStamp = null }

    fun undo() { val m = undoStack.removeLastOrNull() ?: return; redoStack.addLast(markup); markup = m; dropMissingSelection(); sync() }
    fun redo() { val m = redoStack.removeLastOrNull() ?: return; undoStack.addLast(markup); markup = m; dropMissingSelection(); sync() }

    fun addLine(points: List<Offset>, times: List<Long>) {
        val lines = ink.lines(points, times, color, width)
        if (lines.isEmpty()) return
        change(markup.copy(lines = markup.lines + lines))
        noteColor(color)
    }

    private fun noteColor(c: Int) {
        if (c in recentColors) return
        recentColors.add(0, c)
        while (recentColors.size > 8) recentColors.removeAt(recentColors.lastIndex)
    }

    /** removes whole gestures that pass within `r` of `p` */
    fun erase(p: Offset, r: Float) {
        val groups = mutableListOf<MutableList<InkLine>>()
        for (l in markup.lines) if (l.first || groups.isEmpty()) groups.add(mutableListOf(l)) else groups.last().add(l)
        val keep = groups.filter { g -> g.none { hits(it, p, r) } }.flatten()
        if (keep.size != markup.lines.size) change(markup.copy(lines = keep))
    }

    private fun hits(l: InkLine, p: Offset, r: Float): Boolean {
        val rr = r + l.width / 2
        if (l.points.size == 1) return (l.points[0] - p).getDistance() <= rr
        return l.points.zipWithNext().any { (a, b) -> distance(p, a, b) <= rr }
    }

    private fun distance(p: Offset, a: Offset, b: Offset): Float {
        val ab = b - a
        val len = ab.x * ab.x + ab.y * ab.y
        val t = if (len == 0f) 0f else (((p - a).x * ab.x + (p - a).y * ab.y) / len).coerceIn(0f, 1f)
        return (p - (a + ab * t)).getDistance()
    }

    /** Bucket fill over what is drawn (not the photo): the connected area of one colour, stored as row spans. */
    fun bucket(p: Offset, tooMany: String) {
        val w = markup.width.toInt()
        val h = markup.height.toInt()
        if (p.x < 0 || p.y < 0 || p.x >= w || p.y >= h || w.toLong() * h > 4096L * 4096) return
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        PhotoMarkup.paintLines(markup.lines, Canvas(bmp))
        val px = IntArray(w * h)
        bmp.getPixels(px, 0, w, 0, 0, w, h)
        bmp.recycle()
        val start = p.y.toInt() * w + p.x.toInt()
        val target = px[start]
        val visited = target.inv()
        val stack = ArrayDeque(listOf(start))
        val lines = mutableListOf<InkLine>()
        while (stack.isNotEmpty()) {
            val i = stack.removeLast()
            if (px[i] != target) continue
            val left = i / w * w
            val right = left + w - 1
            var lo = i
            var hi = i
            while (lo > left && px[lo - 1] == target) lo--
            while (hi < right && px[hi + 1] == target) hi++
            for (k in lo..hi) px[k] = visited
            for (off in intArrayOf(-w, w)) {
                if (lo + off < 0 || hi + off >= w * h) continue
                var inside = false
                for (j in lo + off..hi + off) {
                    val match = px[j] == target
                    if (match && !inside) stack.addLast(j)
                    inside = match
                }
            }
            if (lines.size >= 32768) { notice = tooMany; return }
            val y = i / w + 0.5f
            val a = Offset(lo - left + 0.5f, y)
            val b = Offset(hi - left + 0.5f, y)
            lines.add(InkLine(color, 1f, 1f, if (lo == hi) listOf(a) else listOf(a, b), first = lines.isEmpty(), row = true))
        }
        change(markup.copy(lines = markup.lines + lines))
        noteColor(color)
    }

    fun addMask(points: List<Offset>) {
        if (points.isNotEmpty()) change(markup.copy(masks = markup.masks + MosaicMask(points, mosaicWidth, blockSize)))
    }

    // stamps

    /**
     * Takes `c` for the next stamps. A custom emoji's picture is read first with `read`;
     * true once it can be placed (at once for an ordinary emoji).
     */
    suspend fun chooseStamp(c: ReactionChoice, read: suspend (String) -> Bitmap?): Boolean {
        selectedStamp = null // so that the next tap places it
        if (c == stampChoice && c.isCustom && stampLoad != StampLoad.Failed) return stampLoad == StampLoad.Ready
        stampChoice = c
        stampImage = null
        val url = c.url
        stampLoad = if (url == null) StampLoad.Ready else StampLoad.Loading
        if (url == null) return true
        val image = stampImages[url]?.get() ?: read(url)?.also { stampImages[url] = WeakReference(it) }
        if (stampChoice != c) return false // another one was chosen meanwhile
        stampImage = image
        stampLoad = if (image == null) StampLoad.Failed else StampLoad.Ready
        return image != null
    }

    fun placeStamp(p: Offset) {
        if (stampLoad != StampLoad.Ready) return
        val c = markup.cropOrFull
        val side = minOf(c.rect.width(), c.rect.height())
        // upright on screen: the shown photo is turned counterclockwise by the crop's quarter turns
        val s = PhotoStamp(nextId++, stampChoice.label, p, maxOf(PhotoStamp.MIN_SIZE, side * 0.18f), 90f * c.turns, stampImage)
        change(markup.copy(stamps = markup.stamps + s))
        selectedStamp = s.id
    }

    fun stampAt(p: Offset, slop: Float): Long? = markup.stamps.lastOrNull { it.contains(p, slop) }?.id
    fun beginStampEdit() { stampsBefore = markup }
    fun changeStamp(id: Long, f: (PhotoStamp) -> PhotoStamp) {
        val most = maxOf(markup.width, markup.height) * 2
        markup = markup.copy(stamps = markup.stamps.map { if (it.id == id) f(it).let { s -> s.copy(size = s.size.coerceIn(PhotoStamp.MIN_SIZE, most)) } else it })
    }
    fun endStampEdit() {
        stampsBefore?.let { if (it != markup) push(it) }
        stampsBefore = null
    }

    fun duplicateStamp(id: Long) {
        val s = markup.stamps.firstOrNull { it.id == id } ?: return
        val copy = s.copy(id = nextId++, center = s.center + Offset(s.size * 0.3f, s.size * 0.3f))
        change(markup.copy(stamps = markup.stamps + copy))
        selectedStamp = copy.id
    }

    fun deleteStamp(id: Long) {
        change(markup.copy(stamps = markup.stamps.filter { it.id != id }))
        if (selectedStamp == id) selectedStamp = null
    }

    // crop

    /** nil or a full, unturned crop means no crop */
    fun setCrop(c: PhotoCrop?) {
        val next = c?.takeIf { it != PhotoCrop.full(markup.width, markup.height) }
        change(markup.copy(crop = next))
    }

    /** the frame's shape: the largest frame of that shape around the current centre */
    fun chooseCropAspect(a: CropAspect) {
        cropAspect = a
        val c = markup.cropOrFull
        val full = PhotoCrop.full(markup.width, markup.height, c.turns)
        val ratio = a.ratio(full.outputWidth, full.outputHeight) ?: return
        val bounds = RectF(0f, 0f, full.outputWidth, full.outputHeight)
        val now = c.turnedRect(markup.width, markup.height)
        val r = CropGeometry.fit(ratio, bounds)
        r.offsetTo(now.centerX() - r.width() / 2, now.centerY() - r.height() / 2)
        setCrop(PhotoCrop.fromTurned(CropGeometry.clamp(r, bounds), c.turns, markup.width, markup.height))
    }

    /** a quarter turn counterclockwise (the frame's shape turns with it) */
    fun turnCrop() {
        cropAspect = cropAspect.turned
        setCrop(markup.cropOrFull.turned())
    }

    fun resetCrop() {
        cropAspect = CropAspect.Free
        setCrop(null)
    }
}
