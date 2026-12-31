package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import kotlin.math.abs

/**
 * The crop screen (iOS PhotoCropView): the whole photo, turned, with the
 * markup on it; drag the frame's edges or corners to resize (keeping the
 * chosen shape), drag inside to move it. Each finished drag is one change.
 */
@Composable
fun PhotoCropFrame(doc: PhotoEditDoc, image: Bitmap, modifier: Modifier) {
    val m = doc.markup
    val c = m.cropOrFull
    val full = PhotoCrop.full(m.width, m.height, c.turns)
    val bounds = RectF(0f, 0f, full.outputWidth, full.outputHeight)
    // the frame while dragging (turned photo space); null: the doc's crop
    var dragging by remember { mutableStateOf<RectF?>(null) }
    val frame = dragging ?: c.turnedRect(m.width, m.height)
    var zoom by remember { mutableStateOf(1f) }
    var origin by remember { mutableStateOf(Offset.Zero) }
    val reachPx = with(androidx.compose.ui.platform.LocalDensity.current) { 26.dp.toPx() }

    Canvas(
        modifier.pointerInput(doc, c.turns) {
            awaitEachGesture {
                val down = awaitFirstDown()
                // the crop now, not the one these gestures were set up with
                val start = doc.markup.cropOrFull.turnedRect(m.width, m.height)
                val f = RectF(start.left * zoom + origin.x, start.top * zoom + origin.y, start.right * zoom + origin.x, start.bottom * zoom + origin.y)
                val p = down.position
                val nearX = p.x > f.left - reachPx && p.x < f.right + reachPx
                val nearY = p.y > f.top - reachPx && p.y < f.bottom + reachPx
                var h = 0
                if (nearY && abs(p.x - f.left) < reachPx) h = h or CropGeometry.LEFT else if (nearY && abs(p.x - f.right) < reachPx) h = h or CropGeometry.RIGHT
                if (nearX && abs(p.y - f.top) < reachPx) h = h or CropGeometry.TOP else if (nearX && abs(p.y - f.bottom) < reachPx) h = h or CropGeometry.BOTTOM
                if (h == 0 && !f.contains(p.x, p.y)) return@awaitEachGesture
                val aspect = doc.cropAspect.ratio(full.outputWidth, full.outputHeight)
                while (true) {
                    val e = awaitPointerEvent()
                    val ch = e.changes.firstOrNull { it.pressed } ?: break
                    val dx = (ch.position.x - p.x) / zoom
                    val dy = (ch.position.y - p.y) / zoom
                    dragging = if (h != 0) {
                        CropGeometry.resize(start, h, dx, dy, bounds, aspect, 60.dp.toPx() / zoom)
                    } else {
                        CropGeometry.clamp(RectF(start).apply { offset(dx, dy) }, bounds)
                    }
                    ch.consume()
                }
                dragging?.let { doc.setCrop(PhotoCrop.fromTurned(it, c.turns, m.width, m.height)) }
                dragging = null
            }
        },
    ) {
        val margin = 20.dp.toPx()
        // the whole turned photo fits on screen; the frame sits on it
        zoom = minOf((size.width - 2 * margin) / bounds.width(), (size.height - 2 * margin) / bounds.height())
        origin = Offset((size.width - bounds.width() * zoom) / 2, (size.height - bounds.height() * zoom) / 2)
        val canvas = drawContext.canvas.nativeCanvas
        canvas.save()
        canvas.translate(origin.x, origin.y)
        canvas.scale(zoom, zoom)
        canvas.concat(full.outputTransform())
        canvas.drawBitmap(image, null, RectF(0f, 0f, m.width, m.height), Paint(Paint.FILTER_BITMAP_FLAG))
        canvas.restore()
        val f = RectF(frame.left * zoom + origin.x, frame.top * zoom + origin.y, frame.right * zoom + origin.x, frame.bottom * zoom + origin.y)
        // dim outside the frame
        val dim = Paint().apply { color = 0x99000000.toInt() }
        canvas.drawRect(0f, 0f, size.width, f.top, dim)
        canvas.drawRect(0f, f.bottom, size.width, size.height, dim)
        canvas.drawRect(0f, f.top, f.left, f.bottom, dim)
        canvas.drawRect(f.right, f.top, size.width, f.bottom, dim)
        val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; color = 0xFFFFFFFF.toInt(); strokeWidth = 1.dp.toPx() }
        if (dragging != null) {
            // rule of thirds while moving
            line.alpha = 180
            for (i in 1..2) {
                canvas.drawLine(f.left + f.width() * i / 3, f.top, f.left + f.width() * i / 3, f.bottom, line)
                canvas.drawLine(f.left, f.top + f.height() * i / 3, f.right, f.top + f.height() * i / 3, line)
            }
            line.alpha = 255
        }
        canvas.drawRect(f, line)
        // corner marks
        val l = minOf(22.dp.toPx(), f.width() / 3, f.height() / 3)
        val w = 3.dp.toPx()
        val mark = Paint().apply { color = 0xFFFFFFFF.toInt() }
        for ((x, sx) in listOf(f.left to 1, f.right to -1)) for ((y, sy) in listOf(f.top to 1, f.bottom to -1)) {
            canvas.drawRect(minOf(x, x + sx * l), minOf(y, y + sy * w), maxOf(x, x + sx * l), maxOf(y, y + sy * w), mark)
            canvas.drawRect(minOf(x, x + sx * w), minOf(y, y + sy * l), maxOf(x, x + sx * w), maxOf(y, y + sy * l), mark)
        }
    }
}
