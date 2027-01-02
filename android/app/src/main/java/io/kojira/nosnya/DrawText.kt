package io.kojira.nosnya

import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.Typeface
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateRotation
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.text.BreakIterator
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.round
import kotlin.math.sin
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.LetterBorder
import uniffi.nosnya_core.LetterCells
import uniffi.nosnya_core.LetterShape
import uniffi.nosnya_core.LetterStyle
import uniffi.nosnya_core.Point
import uniffi.nosnya_core.Stroke
import uniffi.nosnya_core.drawBudget
import uniffi.nosnya_core.drawTextBorderColor
import uniffi.nosnya_core.drawTextBorderShare
import uniffi.nosnya_core.drawTextCells
import uniffi.nosnya_core.drawTextInput
import uniffi.nosnya_core.drawTextMinCells
import uniffi.nosnya_core.drawTextStrokes

/**
 * A text being placed on a drawing (iOS DrawTextItem). Confirming turns it into ordinary
 * strokes, or cells of a pixel layer, in the core (core/src/draw/text.rs); it cannot be
 * typed again then. Middle, font size in drawing units, turn in radians.
 */
data class DrawTextItem(
    val text: String = "",
    val x: Float,
    val y: Float,
    val size: Float,
    val angle: Float = 0f,
    val bold: Boolean = true,
    val serif: Boolean = false,
    /** 0 none, 1 thin, 2 medium, 3 thick */
    val border: Int = 0,
    /** null: white or black, whichever shows against the letters */
    val borderColor: String? = null,
)

/** The outlines of a text, in units of the font size around its middle (iOS LetterOutlines). */
class LetterOutlines(item: DrawTextItem) {
    val letters: List<LetterShape>
    /** for showing it while it is moved */
    val path = Path()
    val width: Float
    val height: Float

    init {
        val em = 1000f
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.LINEAR_TEXT_FLAG).apply {
            typeface = Typeface.create(if (item.serif) Typeface.SERIF else Typeface.SANS_SERIF, if (item.bold) 700 else 400, false)
            textSize = em
            textLocale = java.util.Locale.JAPANESE
        }
        val capital = android.graphics.Rect().also { paint.getTextBounds("H", 0, 1, it) }
        val middle = -capital.top / 2f
        val rows = item.text.split("\n")
        val out = mutableListOf<LetterShape>()
        var wide = 1f
        rows.forEachIndexed { i, row ->
            if (row.isEmpty()) return@forEachIndexed
            val rowWidth = paint.measureText(row)
            wide = max(wide, rowWidth / em)
            val down = (i - (rows.size - 1) / 2f) * LINE_HEIGHT
            val parts = BreakIterator.getCharacterInstance().apply { setText(row) }
            var from = parts.first()
            var to = parts.next()
            while (to != BreakIterator.DONE) {
                val outline = Path()
                val x = paint.getRunAdvance(row, 0, row.length, 0, row.length, false, from)
                paint.getTextPath(row, from, to, x - rowWidth / 2, middle, outline)
                outline.transform(Matrix().apply { setScale(1 / em, 1 / em); postTranslate(0f, down) })
                path.addPath(outline)
                val contours = contours(outline)
                if (contours.isNotEmpty()) out.add(LetterShape(contours))
                from = to
                to = parts.next()
            }
        }
        letters = out
        width = wide
        height = rows.size * LINE_HEIGHT
    }

    private fun contours(p: Path): List<List<Point>> {
        val out = mutableListOf<List<Point>>()
        val m = PathMeasure(p, true)
        do {
            val one = Path()
            if (m.length <= 0f || !m.getSegment(0f, m.length, one, true)) continue
            // (share of the length, x, y) for each point
            val v = one.approximate(0.00025f)
            out.add((0 until v.size / 3).map { Point(v[it * 3 + 1], v[it * 3 + 2]) })
        } while (m.nextContour())
        return out
    }

    companion object { const val LINE_HEIGHT = 1.25f }
}

/** What was worked out last for the text on the canvas. */
class DrawTextCache {
    var outlined: DrawTextItem? = null
    var outlines: LetterOutlines? = null
    var item: DrawTextItem? = null
    var color = ""
    var active = -1
    var base: Drawing? = null
    var drawing: Drawing? = null
}

/** most lines one gesture may have (as for the bucket) */
private const val MAX_TEXT_LINES = 32768

val DrawDocument.textOutlines: LetterOutlines? get() {
    val t = text ?: return null
    val o = textCache.outlined
    if (o == null || o.text != t.text || o.bold != t.bold || o.serif != t.serif) {
        textCache.outlined = t
        textCache.outlines = LetterOutlines(t)
    }
    return textCache.outlines
}

/** the colour of the border: the chosen one, or what shows against the letters */
val DrawDocument.textBorderColor: String get() = text?.borderColor ?: drawTextBorderColor(color)

private fun DrawDocument.letterStyle(t: DrawTextItem) = LetterStyle(
    t.x, t.y, t.size, t.angle, color.lowercase(), if (t.border == 0) null else LetterBorder(textBorderColor.lowercase(), t.border.toUByte()),
)

private fun DrawDocument.textStrokes(): List<Stroke> {
    val t = text ?: return emptyList()
    return drawTextStrokes(textOutlines?.letters ?: return emptyList(), letterStyle(t), drawing.width, drawing.height)
}

private fun DrawDocument.textCells(grid: UInt): LetterCells {
    val none = LetterCells(emptyList(), emptyList())
    val t = text ?: return none
    return drawTextCells(textOutlines?.letters ?: return none, letterStyle(t), drawing.width, drawing.height, grid)
}

/** The drawing as it will be once the text is confirmed. */
val DrawDocument.drawingWithText: Drawing get() {
    val t = text ?: return drawing
    val l = activeLayer ?: return drawing
    if (t.text.isBlank() || !l.visible || isBase(active)) return drawing
    val c = textCache
    c.drawing?.let { if (c.item == t && c.color == color && c.active == active && c.base === drawing) return it }
    val grid = l.pixels
    val layer = if (grid != null) l.copy(pixels = painted(textCells(grid.size), grid, textBorderColor, 250)) else l.copy(strokes = l.strokes + textStrokes())
    val d = drawing.copy(layers = drawing.layers.mapIndexed { i, old -> if (i == active) layer else old })
    c.item = t
    c.color = color
    c.active = active
    c.base = drawing
    c.drawing = d
    return d
}

private val DrawDocument.side: Float get() = min(drawing.width, drawing.height).toFloat()

private val DrawDocument.textSizes: ClosedFloatingPointRange<Float> get() {
    val grid = activeLayer?.pixels
    val t = text
    val least = if (grid != null && t != null) drawTextMinCells(t.text, t.bold).toFloat() * side / grid.size.toFloat() else 16f
    return min(least, side)..side
}

/** 0..1 over the sizes a text can have; small sizes take more of the way */
var DrawDocument.textSizeShare: Float
    get() = text?.let { ln(it.size / textSizes.start) / max(0.001f, ln(textSizes.endInclusive / textSizes.start)) }?.coerceIn(0f, 1f) ?: 0f
    set(v) { val r = textSizes; changeText { it.copy(size = r.start * (r.endInclusive / r.start).pow(v)) } }

/** Put a new text at `p` and ask for its letters. */
fun DrawDocument.startText(p: Offset) {
    val l = activeLayer ?: return
    if (isBase(active)) return
    if (!l.visible) { notice = words(R.string.draw_text_hidden_layer, 0); return }
    val look = lastText ?: DrawTextItem(x = p.x, y = p.y, size = if (l.pixels == null) side * 0.08f else 0f)
    text = look.copy(text = "", angle = 0f, x = p.x, y = p.y)
    typingText = true
    changeText { it }
}

fun DrawDocument.changeText(change: (DrawTextItem) -> DrawTextItem) {
    val t = change(text ?: return)
    text = t
    // what can be read depends on the letters too
    val sizes = textSizes
    text = t.copy(
        size = t.size.coerceIn(sizes.start, sizes.endInclusive),
        x = t.x.coerceIn(0f, drawing.width.toFloat()), y = t.y.coerceIn(0f, drawing.height.toFloat()),
    )
}

fun DrawDocument.typeText(s: String) {
    val input = drawTextInput(s)
    if (input.emoji) notice = words(R.string.draw_text_no_emoji, 0) else if (input.cut) notice = words(R.string.draw_text_too_long, 100)
    changeText { it.copy(text = input.text) }
}

fun DrawDocument.endTyping() {
    typingText = false
    if (text?.text?.isBlank() == true) text = null
}

fun DrawDocument.cancelText() {
    text = null
    typingText = false
    saved()
}

/** Put the text into the drawing. false: it cannot go in; it stays as it is and a notice says why. */
fun DrawDocument.finishText(): Boolean {
    endTyping()
    val t = text ?: return true
    fun refuse(why: Int, n: Int = 0): Boolean { notice = words(why, n); return false }
    val l = activeLayer
    if (l == null || !l.visible || isBase(active)) return refuse(R.string.draw_text_hidden_layer)
    val border = textBorderColor
    val grid = l.pixels
    if (grid != null) {
        val cells = textCells(grid.size)
        if (cells.text.isEmpty()) return refuse(R.string.draw_text_outside)
        val g = painted(cells, grid, border, DrawDocument.MAX_PALETTE) ?: return refuse(R.string.palette_full, DrawDocument.MAX_PALETTE)
        text = null // before the draft is saved
        replacePixels(g)
    } else {
        val strokes = textStrokes()
        if (strokes.isEmpty()) return refuse(R.string.draw_text_outside)
        if (strokes.size > MAX_TEXT_LINES || !fits(strokes)) return refuse(R.string.draw_text_over_limit)
        text = null
        add(strokes)
    }
    if (t.border > 0) noteColor(border)
    noteColor(color)
    lastText = t
    return true
}

private fun DrawDocument.fits(strokes: List<Stroke>): Boolean {
    val own = ownDrawing
    val i = active - baseLayers
    val alone = own.copy(layers = own.layers.mapIndexed { k, l -> l.copy(strokes = if (k == i) strokes else emptyList(), pixels = null) })
    // the whole drawing is only measured when it could matter
    if (budget + drawBudget(alone) < 0.9f) return true
    return drawBudget(own.copy(layers = own.layers.mapIndexed { k, l -> if (k == i) l.copy(strokes = l.strokes + strokes) else l })) <= 1f
}

// ---------- on the canvas ----------

/** Is `p` (drawing units) on the text, or within `slop` of it? */
private fun DrawDocument.onText(p: Offset, slop: Float): Boolean {
    val t = text ?: return false
    val o = textOutlines ?: return false
    val dx = p.x - t.x
    val dy = p.y - t.y
    val c = cos(-t.angle)
    val s = sin(-t.angle)
    return abs(dx * c - dy * s) <= o.width * t.size / 2 + slop && abs(dx * s + dy * c) <= o.height * t.size / 2 + slop
}

/**
 * The text tool: a tap puts a text there or types it again, one finger moves it, two on it
 * change its size and turn it. false: two fingers elsewhere, which move the canvas.
 */
suspend fun AwaitPointerEventScope.drawTextGesture(
    doc: DrawDocument, down: PointerInputChange, toDrawing: (Offset) -> Offset, unit: () -> Float, moving: (Boolean) -> Unit,
): Boolean {
    if (doc.typingText) {
        doc.endTyping()
        down.consume()
        do { val e = awaitPointerEvent(); e.changes.forEach { it.consume() } } while (e.changes.any { it.pressed })
        return true
    }
    val start = toDrawing(down.position)
    var last = start
    var moved = false
    var two = false
    try {
        while (true) {
            val e = awaitPointerEvent()
            val pressed = e.changes.filter { it.pressed }
            if (pressed.isEmpty()) break
            if (pressed.size > 1) {
                if (!two) {
                    if (doc.text == null || !doc.onText(toDrawing(e.calculateCentroid()), 60 * density / unit())) return false
                    two = true
                }
                moved = true
                moving(true)
                val z = e.calculateZoom()
                val turn = e.calculateRotation() * PI.toFloat() / 180
                val by = e.calculatePan() / unit()
                doc.changeText { it.copy(size = it.size * z, angle = it.angle + turn, x = it.x + by.x, y = it.y + by.y) }
            } else if (!two) {
                val p = toDrawing(pressed[0].position)
                if (!moved && (pressed[0].position - down.position).getDistance() > viewConfiguration.touchSlop) moved = true
                if (moved && doc.text != null) {
                    moving(true)
                    val by = p - last
                    doc.changeText { it.copy(x = it.x + by.x, y = it.y + by.y) }
                    last = p
                }
            }
            e.changes.forEach { it.consume() }
        }
    } finally {
        moving(false)
    }
    if (two) doc.changeText {
        // straight again when it is nearly so
        val quarter = PI.toFloat() / 2
        val near = round(it.angle / quarter) * quarter
        if (abs(it.angle - near) < 0.06f) it.copy(angle = near) else it
    }
    if (!moved) { if (doc.text == null) doc.startText(start) else if (doc.onText(start, 16 * density / unit())) doc.typingText = true }
    return true
}

/** The text while fingers move it: its outlines, painted as they are (the strokes look the same). */
fun paintMovingText(doc: DrawDocument, c: Canvas) {
    val t = doc.text ?: return
    val o = doc.textOutlines ?: return
    val at = Path(o.path).apply {
        transform(Matrix().apply { setScale(t.size, t.size); postRotate(t.angle * 180 / PI.toFloat()); postTranslate(t.x, t.y) })
    }
    val p = Paint(Paint.ANTI_ALIAS_FLAG)
    if (t.border > 0) {
        p.style = Paint.Style.STROKE
        p.strokeJoin = Paint.Join.ROUND
        p.strokeWidth = drawTextBorderShare(t.border.toUByte()) * 2 * t.size
        p.color = DrawRender.color(doc.textBorderColor)
        c.drawPath(at, p)
    }
    p.style = Paint.Style.FILL
    p.color = DrawRender.color(doc.color)
    c.drawPath(at, p)
}

/** dashed box around the text; `unit`: dp per drawing unit */
fun drawTextFrame(doc: DrawDocument, c: Canvas, unit: Float) {
    val t = doc.text ?: return
    val o = doc.textOutlines ?: return
    val w = o.width * t.size + 12 / unit
    val h = o.height * t.size + 4 / unit
    c.save()
    c.translate(t.x, t.y)
    c.rotate(t.angle * 180 / PI.toFloat())
    val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    for ((color, wide) in listOf(0x99000000.toInt() to 3f, android.graphics.Color.WHITE to 1.5f)) {
        p.color = color
        p.strokeWidth = wide / unit
        p.pathEffect = DashPathEffect(floatArrayOf(6 / unit, 4 / unit), 0f)
        c.drawRect(-w / 2, -h / 2, w / 2, h / 2, p)
    }
    c.restore()
}

// ---------- controls ----------

/** The field for the letters, over the keyboard (iOS DrawTextInputBar). */
@Composable
fun DrawTextInputBar(doc: DrawDocument) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(doc.text?.text ?: "", { doc.typeText(it) }, Modifier.weight(1f).focusRequester(focus),
            placeholder = { Text(stringResource(R.string.draw_text_type)) }, maxLines = 4)
        TextButton({ doc.endTyping() }) { Text(stringResource(R.string.done)) }
    }
}

private val BORDERS = listOf(R.string.draw_text_border_none, R.string.draw_text_border_thin, R.string.draw_text_border_medium, R.string.draw_text_border_thick)

/** How the text looks, and ✓ / × (iOS DrawTextControls). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DrawTextControls(model: AppModel, doc: DrawDocument) {
    val t = doc.text
    if (t == null) {
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(stringResource(R.string.draw_text_hint), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            // also for TalkBack, which cannot point at a place
            OutlinedButton({ doc.startText(Offset(doc.drawing.width.toFloat() / 2, doc.drawing.height.toFloat() / 2)) }) { Text(stringResource(R.string.draw_text_middle), maxLines = 1) }
        }
        return
    }
    var borders by remember { mutableStateOf(false) }
    var colors by remember { mutableStateOf(false) }
    Column {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            IconButton({ doc.cancelText() }) { Icon(Ph.X, stringResource(R.string.draw_text_discard)) }
            val sizeLabel = stringResource(R.string.draw_text_size)
            Slider(doc.textSizeShare, { doc.textSizeShare = it }, Modifier.weight(1f).semantics { contentDescription = sizeLabel })
            FilledIconButton({ doc.finishText() }) { Icon(Ph.Check, stringResource(R.string.draw_text_add)) }
        }
        // two rows on narrow screens
        FlowRow(verticalArrangement = Arrangement.Center, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val bold = stringResource(R.string.draw_text_bold)
            FilterChip(t.bold, { doc.changeText { it.copy(bold = !it.bold) } }, { Text("B", fontWeight = FontWeight.Black) }, Modifier.semantics { contentDescription = bold })
            FilterChip(!t.serif, { doc.changeText { it.copy(serif = false) } }, { Text(stringResource(R.string.draw_text_sans), maxLines = 1) })
            FilterChip(t.serif, { doc.changeText { it.copy(serif = true) } }, { Text(stringResource(R.string.draw_text_serif), maxLines = 1) })
            Box {
                val label = stringResource(R.string.draw_text_border)
                val now = stringResource(BORDERS[t.border])
                FilterChip(t.border > 0, { borders = true }, { Text(now, maxLines = 1) }, Modifier.semantics { contentDescription = label; stateDescription = now })
                DropdownMenu(borders, { borders = false }) {
                    BORDERS.forEachIndexed { i, name ->
                        DropdownMenuItem({ Text(stringResource(name), color = if (i == t.border) MaterialTheme.colorScheme.primary else Color.Unspecified) },
                            { borders = false; doc.changeText { it.copy(border = i) } })
                    }
                }
            }
            if (t.border > 0) {
                val label = stringResource(R.string.draw_text_border_color)
                Box(Modifier.size(48.dp).clickable { colors = true }.semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
                    Box(Modifier.size(26.dp).clip(CircleShape).background(Color(DrawRender.color(doc.textBorderColor))).border(1.dp, MaterialTheme.colorScheme.outline, CircleShape))
                }
            }
        }
    }
    if (colors) ColorSheet(model, doc, doc.textBorderColor, { c -> doc.changeText { it.copy(borderColor = c) } }) { colors = false }
}
