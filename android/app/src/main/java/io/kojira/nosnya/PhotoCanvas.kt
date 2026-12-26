package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Matrix
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateRotation
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalViewConfiguration

/**
 * The photo with its markup, cropped and turned as it will be posted, taking
 * the touches of the pen, eraser, fill, mosaic and stamp tools (iOS CanvasView
 * for a photo). Long-pressing a stamp calls `onStampMenu`.
 */
@Composable
fun PhotoCanvas(doc: PhotoEditDoc, tooMany: String, modifier: Modifier, onStampMenu: (Long) -> Unit) {
    val tiles = remember(doc) { HashMap<Float, Bitmap>() }
    DisposableEffect(doc) { onDispose { tiles.values.forEach { it.recycle() }; tiles.clear() } }
    var current by remember { mutableStateOf(listOf<Offset>()) }
    val longPress = LocalViewConfiguration.current.longPressTimeoutMillis
    // screen ↔ photo units; set while drawing, read by the gestures
    val toScreen = remember { Matrix() }
    val toPhoto = remember { Matrix() }
    fun photoPoint(o: Offset): Offset {
        val a = floatArrayOf(o.x, o.y)
        toPhoto.mapPoints(a)
        return Offset(a[0], a[1])
    }
    fun unit(): Float = toScreen.mapRadius(1f)

    Canvas(
        modifier.pointerInput(doc) {
            awaitEachGesture {
                val down = awaitFirstDown()
                val start = photoPoint(down.position)
                val points = mutableListOf(start)
                val times = mutableListOf(down.uptimeMillis)
                val tool = doc.tool
                var moved = false
                var stamp: Long? = null
                if (tool == PhotoTool.Stamp) {
                    stamp = doc.stampAt(start, 22 / unit())
                    if (stamp != null) { doc.selectedStamp = stamp; doc.beginStampEdit() }
                }
                if (tool == PhotoTool.Eraser) doc.erase(start, 10 / unit())
                if (tool == PhotoTool.Pen || tool == PhotoTool.Mosaic) current = points.toList()
                // null after two fingers: the one that stays does not make the stamp jump
                var last: Offset? = start
                var held = false
                while (true) {
                    // a finger that keeps still sends no events: the long press comes with time
                    val e = if (tool == PhotoTool.Stamp && !moved && !held) {
                        withTimeoutOrNull(longPress) { awaitPointerEvent() }
                    } else {
                        awaitPointerEvent()
                    }
                    if (e == null) {
                        held = true
                        doc.stampAt(start, 30 / unit())?.let { doc.selectedStamp = it; onStampMenu(it) }
                        continue
                    }
                    val pressed = e.changes.filter { it.pressed }
                    if (pressed.isEmpty()) break
                    if (pressed.size > 1) {
                        // two fingers: size and turn of the touched stamp; drawing stops
                        current = emptyList()
                        points.clear()
                        stamp?.let { id ->
                            val z = e.calculateZoom()
                            val r = e.calculateRotation()
                            doc.changeStamp(id) { it.copy(size = it.size * z, angle = it.angle + r) }
                        }
                        moved = true
                        last = null
                        e.changes.forEach { it.consume() }
                        continue
                    }
                    val c = pressed[0]
                    val p = photoPoint(c.position)
                    if (!moved && (c.position - down.position).getDistance() > viewConfiguration.touchSlop) moved = true
                    if (!moved && !held && tool == PhotoTool.Stamp && c.uptimeMillis - down.uptimeMillis > longPress) {
                        held = true
                        doc.stampAt(start, 30 / unit())?.let { doc.selectedStamp = it; onStampMenu(it) }
                    }
                    when (tool) {
                        PhotoTool.Pen, PhotoTool.Mosaic -> if (points.isNotEmpty() && (p - points.last()).getDistance() >= 0.6f / unit()) {
                            points.add(p); times.add(c.uptimeMillis); current = points.toList()
                        }
                        PhotoTool.Eraser -> doc.erase(p, 10 / unit())
                        PhotoTool.Stamp -> stamp?.let { id -> val d = p - (last ?: p); doc.changeStamp(id) { it.copy(center = it.center + d) } }
                        PhotoTool.Fill -> {}
                    }
                    last = p
                    c.consume()
                    if (e.calculateCentroid() == Offset.Unspecified) break
                }
                when (tool) {
                    PhotoTool.Pen -> if (points.isNotEmpty()) doc.addLine(points, times)
                    PhotoTool.Mosaic -> if (points.isNotEmpty()) doc.addMask(points)
                    PhotoTool.Fill -> if (!moved) doc.bucket(start, tooMany)
                    PhotoTool.Stamp -> when {
                        stamp != null -> doc.endStampEdit()
                        held || moved -> {}
                        doc.selectedStamp != null -> doc.selectedStamp = null
                        else -> doc.placeStamp(start)
                    }
                    PhotoTool.Eraser -> {}
                }
                current = emptyList()
            }
        },
    ) {
        val m = doc.markup
        val c = m.cropOrFull
        val k = minOf(size.width / c.outputWidth, size.height / c.outputHeight)
        toScreen.set(c.outputTransform(k))
        toScreen.postTranslate((size.width - c.outputWidth * k) / 2, (size.height - c.outputHeight * k) / 2)
        toScreen.invert(toPhoto)
        val canvas = drawContext.canvas.nativeCanvas
        canvas.save()
        canvas.concat(toScreen)
        canvas.clipRect(c.rect)
        m.paint(doc.photo, canvas, tiles)
        if (current.isNotEmpty()) {
            val preview = if (doc.tool == PhotoTool.Mosaic) {
                listOf(InkLine(0x66FFFFFF, doc.mosaicWidth, 0.4f, current, first = true))
            } else {
                doc.ink.lines(current, emptyList(), doc.color, doc.width)
            }
            PhotoMarkup.paintLines(preview, canvas)
        }
        doc.selectedStamp?.let { id -> m.stamps.firstOrNull { it.id == id } }?.let { s -> outline(canvas, s, unit()) }
        canvas.restore()
    }
}

/** dashed box around the selected stamp */
private fun outline(canvas: android.graphics.Canvas, s: PhotoStamp, unit: Float) {
    val p = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        style = android.graphics.Paint.Style.STROKE
        strokeWidth = 2 / unit
        color = 0xFF4D96FF.toInt()
        pathEffect = android.graphics.DashPathEffect(floatArrayOf(6 / unit, 4 / unit), 0f)
    }
    canvas.save()
    canvas.translate(s.center.x, s.center.y)
    canvas.rotate(s.angle)
    canvas.drawRect(-s.reachX, -s.reachY, s.reachX, s.reachY, p)
    canvas.restore()
}
