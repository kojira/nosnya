package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Paint
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import kotlin.math.max
import kotlin.math.min
import uniffi.nosnya_core.Drawing

/**
 * The drawing being edited (iOS CanvasView): one finger draws with the tool; two
 * fingers pinch and pan; a two-finger tap undoes, a three-finger tap redoes.
 * Finished strokes are baked into a bitmap; only the stroke under the finger is
 * drawn each frame. A change that only adds strokes on top paints them onto the
 * bitmap; anything else bakes the picture again.
 */
@Composable
fun DrawCanvas(doc: DrawDocument, tooMany: String, paletteFull: String, modifier: Modifier) {
    val baked = remember(doc) { BakedDrawing() }
    DisposableEffect(doc) { onDispose { baked.release() } }
    var zoom by remember { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    var current by remember { mutableStateOf(listOf<Offset>()) }
    var textMoving by remember { mutableStateOf(false) }
    // view size and the drawing's fit into it, set while drawing
    var fit by remember { mutableFloatStateOf(1f) }
    var origin by remember { mutableStateOf(Offset.Zero) }
    fun toDrawing(o: Offset) = Offset((o.x - origin.x - pan.x) / (fit * zoom), (o.y - origin.y - pan.y) / (fit * zoom))
    val accent = MaterialTheme.colorScheme.primary.toArgb()
    val back = MaterialTheme.colorScheme.surfaceContainerHigh.toArgb()

    Canvas(
        modifier.pointerInput(doc) {
            awaitEachGesture {
                val down = awaitFirstDown()
                if (doc.tool == DrawTool.Text && drawTextGesture(doc, down, ::toDrawing, { fit * zoom }, { textMoving = it })) return@awaitEachGesture
                val start = toDrawing(down.position)
                val points = mutableListOf(start)
                val times = mutableListOf(down.uptimeMillis)
                var fingers = 1
                var moved = false
                var drawing = doc.tool != DrawTool.Text
                var pixelLast: Offset? = null
                val tool = doc.tool
                when {
                    !drawing -> {}
                    tool == DrawTool.Picker -> { doc.pick(start); drawing = false }
                    tool == DrawTool.Fill -> { if (doc.activeIsPixel) doc.fill(start, paletteFull) else doc.bucket(start, tooMany); drawing = false }
                    doc.activeIsPixel -> { doc.beginEdit(); doc.paint(null, start, tool == DrawTool.Eraser, paletteFull); pixelLast = start }
                    tool == DrawTool.Eraser -> doc.erase(start, 10 / (fit * zoom))
                    else -> current = points.toList()
                }
                while (true) {
                    val e = awaitPointerEvent()
                    val pressed = e.changes.filter { it.pressed }
                    if (pressed.isEmpty()) break
                    fingers = max(fingers, pressed.size)
                    if (pressed.size > 1) {
                        // two fingers: zoom and pan; the stroke under way is dropped
                        if (drawing) { drawing = false; current = emptyList(); if (pixelLast != null) { doc.endEdit(); pixelLast = null } }
                        val z = e.calculateZoom()
                        val c = e.calculateCentroid()
                        val pz = e.calculatePan()
                        if (z != 1f || pz != Offset.Zero) moved = true
                        val before = (c - origin - pan) / zoom
                        zoom = (zoom * z).coerceIn(0.2f, 12f)
                        pan = c - origin - before * zoom + pz
                        e.changes.forEach { it.consume() }
                        continue
                    }
                    val ch = pressed[0]
                    if ((ch.position - down.position).getDistance() > viewConfiguration.touchSlop) moved = true
                    if (drawing) {
                        val p = toDrawing(ch.position)
                        when {
                            pixelLast != null -> { doc.paint(pixelLast, p, tool == DrawTool.Eraser, paletteFull); pixelLast = p }
                            tool == DrawTool.Eraser -> doc.erase(p, 10 / (fit * zoom))
                            tool == DrawTool.Pen -> if ((p - points.last()).getDistance() >= 0.6f / (fit * zoom)) {
                                points.add(p); times.add(ch.uptimeMillis); current = points.toList()
                            }
                            else -> {}
                        }
                    }
                    ch.consume()
                }
                if (pixelLast != null) doc.endEdit()
                if (drawing && tool == DrawTool.Pen && !doc.activeIsPixel && current.isNotEmpty()) {
                    doc.add(DrawBucket.strokes(doc.ink, points, times, doc.color, doc.width))
                }
                current = emptyList()
                // a quick tap of two or three fingers: undo / redo
                if (fingers >= 2 && !moved) { if (fingers == 2) doc.undo() else doc.redo() }
            }
        },
    ) {
        val d = doc.drawing
        val dw = d.width.toFloat()
        val dh = d.height.toFloat()
        fit = min(size.width / dw, size.height / dh) * 0.96f
        origin = Offset((size.width - dw * fit) / 2, (size.height - dh * fit) / 2)
        doc.text?.takeIf { doc.typingText }?.let { t ->
            // the text stays over the keyboard
            val y = t.y * fit * zoom + origin.y + pan.y
            val edge = min(50f * density, size.height / 2)
            origin -= Offset(0f, y - y.coerceIn(edge, size.height - edge))
        }
        val canvas = drawContext.canvas.nativeCanvas
        canvas.drawColor(back)
        // while the text moves over a drawing of lines, only its outlines are painted each time
        val outlines = textMoving && doc.text != null && !doc.activeIsPixel && doc.activeLayer?.visible == true && !doc.isBase(doc.active)
        val within = outlines && (doc.activeLayer?.opacity != 1f || d.layers.indexOfLast { it.visible } != doc.active)
        if (!within) baked.update(doc, if (outlines) d else doc.drawingWithText, min(2048f, max(dw, dh) * fit))
        canvas.save()
        canvas.translate(origin.x + pan.x, origin.y + pan.y)
        canvas.scale(fit * zoom, fit * zoom)
        if (within) {
            canvas.save()
            canvas.clipRect(0f, 0f, dw, dh)
            canvas.drawColor(android.graphics.Color.WHITE)
            DrawRender.draw(d, canvas, over = doc.active) { paintMovingText(doc, it) }
            canvas.restore()
        } else baked.bitmap?.let { b ->
            canvas.save()
            canvas.scale(dw / b.width, dh / b.height)
            canvas.drawBitmap(b, 0f, 0f, Paint().apply { isFilterBitmap = !doc.pixelArt || zoom * fit * dw / b.width < 1f })
            canvas.restore()
        }
        if (outlines && !within) {
            canvas.save()
            canvas.clipRect(0f, 0f, dw, dh)
            paintMovingText(doc, canvas)
            canvas.restore()
        }
        doc.activeLayer?.pixels?.takeIf { doc.activeLayer?.visible == true }?.let { g -> drawGrid(canvas, doc, g.size.toInt(), fit * zoom, accent) }
        if (current.isNotEmpty() && doc.tool == DrawTool.Pen) {
            DrawRender.paint(DrawBucket.strokes(doc.ink, current, emptyList(), doc.color, doc.width), canvas)
        }
        drawTextFrame(doc, canvas, fit * zoom / density)
        canvas.restore()
    }
}

/** grid lines and the mirror axis for the active pixel layer (iOS drawGrid) */
private fun drawGrid(c: android.graphics.Canvas, doc: DrawDocument, n: Int, unit: Float, accent: Int) {
    val d = doc.drawing
    val side = min(d.width, d.height).toFloat()
    val cell = side / n
    val ox = (d.width.toFloat() - side) / 2
    val oy = (d.height.toFloat() - side) / 2
    val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    if (doc.showGrid && cell * unit >= 5) {
        p.color = 0x47808080
        p.strokeWidth = 0.5f / unit
        for (i in 0..n) {
            val v = i * cell
            c.drawLine(ox + v, oy, ox + v, oy + side, p)
            c.drawLine(ox, oy + v, ox + side, oy + v, p)
        }
    }
    if (doc.mirror) {
        p.color = (accent and 0xFFFFFF) or (0xB3 shl 24)
        p.strokeWidth = 1.5f / unit
        p.pathEffect = android.graphics.DashPathEffect(floatArrayOf(6 / unit, 4 / unit), 0f)
        c.drawLine(ox + side / 2, oy, ox + side / 2, oy + side, p)
    }
}

/** The picture baked at the view's resolution; strokes added on top are painted onto it. */
private class BakedDrawing {
    var bitmap: Bitmap? = null
        private set
    private var drawing: Drawing? = null
    private var side = 0f

    /** `d`: the drawing of `doc`, or that with the text being placed */
    fun update(doc: DrawDocument, d: Drawing, maxSide: Float) {
        val b = bitmap
        // the keyboard moves in: the picture is only drawn smaller
        if (b != null && drawing === d && (side == maxSide || doc.typingText && side > maxSide)) return
        val added = doc.strokesAdded
        if (b != null && side == maxSide && d === doc.drawing && drawing === doc.before && added != null) {
            val c = android.graphics.Canvas(b)
            c.scale(b.width / d.width.toFloat(), b.height / d.height.toFloat())
            DrawRender.paint(added, c)
        } else {
            bitmap?.recycle()
            bitmap = DrawRender.bitmap(d, maxSide, pixelSharp = true, white = true)
        }
        drawing = d
        side = maxSide
    }

    fun release() { bitmap?.recycle(); bitmap = null }
}
