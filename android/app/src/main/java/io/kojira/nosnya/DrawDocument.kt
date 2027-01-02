package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.min
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.Layer
import uniffi.nosnya_core.LetterCells
import uniffi.nosnya_core.PixelGrid
import uniffi.nosnya_core.Point
import uniffi.nosnya_core.Stroke

enum class DrawTool { Pen, Eraser, Fill, Picker, Text }

/**
 * Editable drawing for the canvas (iOS DrawDocument). The core `Drawing` is the saved
 * form; this keeps undo history (50 steps), the active layer and the tool settings.
 * `strokesAdded` tells the canvas that the last change only added these strokes on top
 * (it paints them onto its baked bitmap instead of drawing everything again).
 */
class DrawDocument(val id: String = java.util.UUID.randomUUID().toString().uppercase(), drawing: Drawing) {
    var drawing by mutableStateOf(drawing)
        private set
    private var activeState by mutableIntStateOf(0)
    var active: Int
        get() = activeState
        set(v) { activeState = v; if (text != null) changeText { it } }
    var ink by mutableStateOf(InkBrush.Round)
    private var toolState by mutableStateOf(DrawTool.Pen)
    /** another tool puts the text in first; when it cannot go in, the text tool stays */
    var tool: DrawTool
        get() = toolState
        set(v) { if (toolState != DrawTool.Text || v == DrawTool.Text || finishText()) toolState = v }
    /** the text being placed (DrawText.kt), and whether its letters are being typed */
    var text by mutableStateOf<DrawTextItem?>(null)
    var typingText by mutableStateOf(false)
    /** the look of the next text */
    var lastText: DrawTextItem? = null
    val textCache = DrawTextCache()
    /** the words of a string resource with a number, for notices */
    var words: (Int, Int) -> String = { _, _ -> "" }
    var color by mutableStateOf("#222222")
    var width by mutableFloatStateOf(4f)
    /** 0..1+ share of the 100 KB budget (updated after each change) */
    var budget by mutableFloatStateOf(0f)
    val recentColors = mutableStateListOf("#222222", "#e94560", "#4d96ff", "#3dd6a3", "#ffb648", "#ffffff")
    /** pixel layers: brush size in cells (1..4), grid lines, left-right mirror */
    var brush by mutableIntStateOf(1)
    var showGrid by mutableStateOf(true)
    var mirror by mutableStateOf(false)
    /** short message over the canvas (e.g. palette full) */
    var notice by mutableStateOf<String?>(null)
    var canUndo by mutableStateOf(false)
        private set
    var canRedo by mutableStateOf(false)
        private set
    /** bumped on every change of `drawing`; the canvas re-bakes unless `strokesAdded` covers it */
    var version by mutableIntStateOf(0)
        private set
    var strokesAdded: List<Stroke>? = null
        private set
    /** the drawing `strokesAdded` were added to */
    var before: Drawing? = null
        private set
    private val undoStack = ArrayDeque<Drawing>()
    private val redoStack = ArrayDeque<Drawing>()
    /** state before the current pixel drag; pushed to undo only when something changed */
    private var pending: Drawing? = null
    private var pendingChanged = false
    val pixelArt: Boolean = drawing.layers.firstOrNull()?.pixels != null
    /** adding onto someone's drawing: its address, and how many bottom layers are theirs (shown, never edited or posted) */
    var parent = ""
    var song: String? = null
    var baseLayers = 0
    /** called after every change that should reach the draft file */
    var onSaved: (DrawDocument) -> Unit = {}

    val activeLayer: Layer? get() = drawing.layers.getOrNull(active)
    val activeIsPixel: Boolean get() = activeLayer?.pixels != null
    fun isBase(i: Int) = i < baseLayers

    /** Nothing in it was drawn by someone else. */
    fun isOnlyBy(pubkey: String) = parent.isEmpty() ||
        parent.split(":").getOrNull(1) == pubkey && drawing.layers.take(baseLayers).all { it.author.isNotEmpty() && pubkey.startsWith(it.author) }

    /** what gets posted: only my layers when adding onto a drawing */
    val ownDrawing: Drawing get() = drawing.copy(layers = drawing.layers.drop(baseLayers))

    private fun set(d: Drawing, added: List<Stroke>? = null) {
        strokesAdded = added
        before = drawing
        drawing = d
        version += 1
    }

    private fun snapshot() = push(drawing)
    private fun push(d: Drawing) {
        undoStack.addLast(d)
        if (undoStack.size > 50) undoStack.removeFirst()
        redoStack.clear()
        sync()
    }
    private fun sync() { canUndo = undoStack.isNotEmpty(); canRedo = redoStack.isNotEmpty() }

    fun undo() { if (text != null) return; val d = undoStack.removeLastOrNull() ?: return; redoStack.addLast(drawing); set(d); active = min(active, d.layers.size - 1); sync(); saved() }
    fun redo() { if (text != null) return; val d = redoStack.removeLastOrNull() ?: return; undoStack.addLast(drawing); set(d); active = min(active, d.layers.size - 1); sync(); saved() }

    private fun withLayer(i: Int, f: (Layer) -> Layer): Drawing = drawing.copy(layers = drawing.layers.mapIndexed { k, l -> if (k == i) f(l) else l })

    fun noteColor(c: String) {
        if (c in recentColors) return
        recentColors.add(0, c)
        while (recentColors.size > 8) recentColors.removeAt(recentColors.lastIndex)
    }

    fun add(strokes: List<Stroke>) {
        val first = strokes.firstOrNull() ?: return
        val l = activeLayer ?: return
        if (l.pixels != null || !l.visible || isBase(active)) return
        snapshot()
        // painted on the baked picture when this layer is the top visible one at full opacity
        val top = drawing.layers.indexOfLast { it.visible } == active && l.opacity >= 1f
        set(withLayer(active) { it.copy(strokes = it.strokes + strokes) }, if (top) strokes else null)
        noteColor(first.color)
        saved()
    }

    /** eraser: removes whole gestures (on the active layer) that pass within `r` of `p` */
    fun erase(p: Offset, r: Float) {
        val l = activeLayer ?: return
        if (isBase(active)) return
        val keep = DrawRender.gestures(l.strokes).filter { g -> g.none { StrokeHits.hits(it, p, r) } }.flatten()
        if (keep.size == l.strokes.size) return
        snapshot()
        set(withLayer(active) { it.copy(strokes = keep) })
        saved()
    }

    /** cell under a drawing-space point for a pixel grid of size n */
    fun cell(p: Offset, n: Int): Pair<Int, Int>? {
        val side = min(drawing.width, drawing.height).toFloat()
        val ox = (drawing.width.toFloat() - side) / 2
        val oy = (drawing.height.toFloat() - side) / 2
        val x = floor((p.x - ox) / side * n).toInt()
        val y = floor((p.y - oy) / side * n).toInt()
        return if (x in 0 until n && y in 0 until n) x to y else null
    }

    fun beginEdit() { pending = drawing; pendingChanged = false }
    fun endEdit() {
        val p = pending
        if (p != null && pendingChanged) { push(p); saved() }
        pending = null
    }

    /** palette index (1-based) for a colour, adding it when new; null when the palette is full */
    private fun paletteIndex(g: GridEdit, color: String, max: Int): Int? {
        val c = color.lowercase()
        val i = g.palette.indexOf(c)
        if (i >= 0) return i + 1
        if (g.palette.size >= max) {
            // reuse a slot whose colour no longer appears on the grid
            val used = g.cells.map { it.toInt() and 0xFF }.toSet()
            val free = g.palette.indices.firstOrNull { (it + 1) !in used } ?: return null
            g.palette[free] = c
            return free + 1
        }
        g.palette.add(c)
        return g.palette.size
    }

    private fun paletteIndex(g: GridEdit, full: String): Int? = paletteIndex(g, color, MAX_PALETTE) ?: run { notice = full; null }

    /** `grid` with the cells of a text painted, the border first; null when it would need more than `max` colours */
    fun painted(cells: LetterCells, grid: PixelGrid, border: String, max: Int): PixelGrid? {
        val g = GridEdit(grid)
        for ((list, ink) in listOf(cells.border to border, cells.text to color)) {
            if (list.isEmpty()) continue
            val v = paletteIndex(g, ink, max) ?: return null
            list.forEach { g.set(it.toInt(), v) }
        }
        return g.grid()
    }

    fun replacePixels(g: PixelGrid) {
        snapshot()
        set(withLayer(active) { it.copy(pixels = g) })
        saved()
    }

    /** paint (or erase) the brush along the cells from `from` to `to` (drawing space) */
    fun paint(from: Offset?, to: Offset, erase: Boolean, full: String) {
        val l = activeLayer ?: return
        val grid = l.pixels ?: return
        if (!l.visible || isBase(active)) return
        val g = GridEdit(grid)
        val n = g.size
        val b = cell(to, n) ?: return
        val a = from?.let { cell(it, n) } ?: b
        val v = if (erase) 0 else paletteIndex(g, full) ?: return
        val r0 = (brush - 1) / 2
        val r1 = brush / 2
        fun stamp(cx: Int, cy: Int) {
            for (y in cy - r0..cy + r1) {
                if (y !in 0 until n) continue
                for (x in cx - r0..cx + r1) {
                    if (x !in 0 until n) continue
                    g.set(y * n + x, v)
                    if (mirror) g.set(y * n + (n - 1 - x), v)
                }
            }
        }
        // Bresenham between the previous and current cell so fast drags leave no gaps
        var x = a.first
        var y = a.second
        val dx = abs(b.first - a.first)
        val dy = -abs(b.second - a.second)
        val sx = if (a.first < b.first) 1 else -1
        val sy = if (a.second < b.second) 1 else -1
        var err = dx + dy
        while (true) {
            stamp(x, y)
            if (x == b.first && y == b.second) break
            val e2 = 2 * err
            if (e2 >= dy) { err += dy; x += sx }
            if (e2 <= dx) { err += dx; y += sy }
        }
        if (!erase) noteColor(color)
        if (!g.changed) return
        pendingChanged = true
        set(withLayer(active) { it.copy(pixels = g.grid()) })
    }

    /** flood fill (4-connected, same colour) on the active pixel layer */
    fun fill(p: Offset, full: String) {
        val l = activeLayer ?: return
        val grid = l.pixels ?: return
        if (!l.visible || isBase(active)) return
        val g = GridEdit(grid)
        val n = g.size
        val c = cell(p, n) ?: return
        val v = paletteIndex(g, full) ?: return
        val start = c.second * n + c.first
        val target = g.cells[start].toInt() and 0xFF
        if (target == v) return
        val queue = ArrayDeque(listOf(start))
        val seen = HashSet<Int>().apply { add(start) }
        while (queue.isNotEmpty()) {
            val i = queue.removeFirst()
            g.set(i, v)
            val px = i % n
            val py = i / n
            for ((nx, ny) in listOf(px + 1 to py, px - 1 to py, px to py + 1, px to py - 1)) {
                if (nx !in 0 until n || ny !in 0 until n) continue
                val j = ny * n + nx
                if ((g.cells[j].toInt() and 0xFF) == target && seen.add(j)) queue.addLast(j)
            }
        }
        snapshot()
        set(withLayer(active) { it.copy(pixels = g.grid()) })
        noteColor(color)
        saved()
    }

    /** eyedropper: colour of the topmost visible thing under the point */
    fun pick(p: Offset) {
        for (l in drawing.layers.reversed()) {
            if (!l.visible) continue
            val g = l.pixels
            if (g != null) {
                val n = g.size.toInt()
                val c = cell(p, n) ?: continue
                val v = g.cells[c.second * n + c.first].toInt() and 0xFF
                if (v > 0 && v <= g.palette.size) { color = g.palette[v - 1]; tool = DrawTool.Pen; return }
            } else {
                l.strokes.lastOrNull { StrokeHits.hits(it, p, 4f) }?.let { color = it.color; tool = DrawTool.Pen; return }
            }
        }
        if (drawing.background.isNotEmpty()) { color = drawing.background; tool = DrawTool.Pen }
    }

    /** a bucket fill of a vector layer, as one-pixel row strokes (iOS DrawDocument.bucket) */
    fun bucket(p: Offset, tooMany: String) {
        val l = activeLayer ?: return
        if (!l.visible || isBase(active) || l.pixels != null) return
        DrawBucket.rows(drawing, p, color)?.let { rows -> if (rows.isEmpty()) notice = tooMany else add(rows) }
    }

    fun addLayer(name: String, pixelGrid: Int? = null) {
        if (drawing.layers.size - baseLayers >= 8) return
        snapshot()
        set(drawing.copy(layers = drawing.layers + newLayer(name, pixelGrid)))
        active = drawing.layers.size - 1
        saved()
    }

    fun deleteLayer(i: Int) {
        if (drawing.layers.size <= baseLayers + 1 || i !in drawing.layers.indices || isBase(i)) return
        snapshot()
        set(drawing.copy(layers = drawing.layers.filterIndexed { k, _ -> k != i }))
        active = min(active, drawing.layers.size - 1)
        saved()
    }

    fun moveLayer(i: Int, by: Int) {
        val j = i + by
        if (i !in drawing.layers.indices || j !in drawing.layers.indices || isBase(i) || isBase(j)) return
        snapshot()
        val ls = drawing.layers.toMutableList()
        ls[i] = ls[j].also { ls[j] = ls[i] }
        set(drawing.copy(layers = ls))
        if (active == i) active = j else if (active == j) active = i
        saved()
    }

    fun toggleVisible(i: Int) { if (isBase(i)) return; snapshot(); set(withLayer(i) { it.copy(visible = !it.visible) }); saved() }
    fun setOpacity(i: Int, v: Float) { if (isBase(i)) return; set(withLayer(i) { it.copy(opacity = v) }) }
    /** after the opacity slider lets go */
    fun opacityDone() = saved()

    fun saved() = onSaved(this)

    companion object {
        const val MAX_PALETTE = 64

        fun newLayer(name: String, pixelGrid: Int?): Layer {
            val g = pixelGrid?.let { PixelGrid(it.toUInt(), emptyList(), ByteArray(it * it), emptyList()) }
            return Layer(name, true, 1f, "", emptyList(), g)
        }

        fun blank(firstLayer: String, pixelGrid: Int?) = Drawing(800u, 800u, "#ffffff", listOf(newLayer(firstLayer, pixelGrid)))
    }
}
