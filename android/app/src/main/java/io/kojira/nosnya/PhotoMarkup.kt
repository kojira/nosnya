package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import androidx.compose.ui.geometry.Offset
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * One painted line of a photo edit, in photo units (iOS Stroke). `first`: it
 * starts a gesture (the eraser removes whole gestures). `row`: a bucket-fill
 * span, painted as a one-unit-high rectangle from the first to the last point.
 */
data class InkLine(val color: Int, val width: Float, val alpha: Float, val points: List<Offset>, val first: Boolean, val row: Boolean = false)

/** Pixelated area of a photo edit (iOS MosaicMask). */
data class MosaicMask(val points: List<Offset>, val width: Float, val block: Float)

/**
 * An emoji stamp in photo units; `angle` in clockwise degrees (iOS PhotoStamp).
 * `image`: the still picture of a custom emoji (`emoji` is then its `:shortcode:`),
 * shared by its copies and the undo steps, so never recycled by hand.
 */
data class PhotoStamp(val id: Long, val emoji: String, val center: Offset, val size: Float, val angle: Float = 0f, val image: Bitmap? = null) {
    /** a custom emoji's width / height at size 1: its own shape, covering as much as an ordinary emoji */
    private val shape: Float get() = image?.let { sqrt(it.width.toFloat() / it.height) } ?: 1f
    val imageWidth: Float get() = size * 1.1f * shape
    val imageHeight: Float get() = size * 1.1f / shape

    /** half the sides of the box that touches pick the stamp in */
    val reachX: Float get() = if (image == null) size * 0.6f else imageWidth / 2 + size * 0.05f
    val reachY: Float get() = if (image == null) size * 0.6f else imageHeight / 2 + size * 0.05f

    /** is `p` on this stamp, with at least `slop` of reach */
    fun contains(p: Offset, slop: Float = 0f): Boolean {
        val dx = p.x - center.x
        val dy = p.y - center.y
        val a = Math.toRadians(-angle.toDouble())
        val x = dx * cos(a) - dy * sin(a)
        val y = dx * sin(a) + dy * cos(a)
        return abs(x) <= maxOf(reachX, slop) && abs(y) <= maxOf(reachY, slop)
    }

    companion object { const val MIN_SIZE = 8f }
}

/**
 * Everything drawn on a photo, kept apart from it until export (iOS
 * PhotoMarkup): mosaics, then lines, then stamps; `crop` null = whole photo.
 */
data class PhotoMarkup(
    val width: Float,
    val height: Float,
    val lines: List<InkLine> = emptyList(),
    val masks: List<MosaicMask> = emptyList(),
    val stamps: List<PhotoStamp> = emptyList(),
    val crop: PhotoCrop? = null,
) {
    val cropOrFull: PhotoCrop get() = crop ?: PhotoCrop.full(width, height)
    val isEmpty: Boolean get() = lines.isEmpty() && masks.isEmpty() && stamps.isEmpty() && crop == null

    /** The cropped, turned result with the photo drawn at `scale` pixels per unit. */
    fun export(photo: Bitmap, scale: Float): Bitmap {
        val c = cropOrFull
        val out = Bitmap.createBitmap(maxOf(1, Math.round(c.outputWidth * scale)), maxOf(1, Math.round(c.outputHeight * scale)), Bitmap.Config.ARGB_8888)
        val canvas = Canvas(out)
        canvas.concat(c.outputTransform(scale))
        canvas.clipRect(c.rect)
        val tiles = HashMap<Float, Bitmap>()
        paint(photo, canvas, tiles)
        tiles.values.forEach { it.recycle() }
        return out
    }

    /**
     * Paints the photo (stretched over width × height) and the markup in photo
     * units. `tiles`: the shrunken photo per mosaic block size (kept by the caller).
     */
    fun paint(photo: Bitmap, canvas: Canvas, tiles: MutableMap<Float, Bitmap>) {
        val all = RectF(0f, 0f, width, height)
        canvas.drawBitmap(photo, null, all, Paint(Paint.FILTER_BITMAP_FLAG))
        val pixel = Paint()
        for (m in masks) {
            val tile = tiles.getOrPut(m.block) {
                Bitmap.createScaledBitmap(photo, maxOf(1, (width / m.block).toInt()), maxOf(1, (height / m.block).toInt()), true)
            }
            val outline = Path()
            strokePaint(m.width, 0xFF000000.toInt(), 1f).getFillPath(path(m.points), outline)
            canvas.save()
            canvas.clipPath(outline)
            canvas.drawBitmap(tile, null, all, pixel)
            canvas.restore()
        }
        paintLines(lines, canvas)
        for (s in stamps) paintStamp(s, canvas)
    }

    companion object {
        fun paintLines(lines: List<InkLine>, canvas: Canvas) {
            // one bucket fill (its row spans in a row) is one path: drawn as separate
            // 1 px rects, scaled down they leave seams and look see-through
            val fill = Paint(Paint.ANTI_ALIAS_FLAG)
            val rows = Path()
            fun flush() {
                if (rows.isEmpty) return
                canvas.drawPath(rows, fill)
                rows.reset()
            }
            for (l in lines) {
                if (l.points.isEmpty()) continue
                if (!l.row || l.first) flush()
                if (l.row) {
                    fill.color = l.color
                    fill.alpha = (l.alpha * 255).toInt()
                    val a = l.points.first()
                    val b = l.points.last()
                    rows.addRect(a.x - 0.5f, a.y - 0.5f, b.x + 0.5f, a.y + 0.5f, Path.Direction.CW)
                } else {
                    canvas.drawPath(path(l.points), strokePaint(l.width, l.color, l.alpha))
                }
            }
            flush()
        }

        fun paintStamp(s: PhotoStamp, canvas: Canvas) {
            canvas.save()
            canvas.translate(s.center.x, s.center.y)
            canvas.rotate(s.angle)
            if (s.image != null) {
                val w = s.imageWidth / 2
                val h = s.imageHeight / 2
                canvas.drawBitmap(s.image, null, RectF(-w, -h, w, h), Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG))
            } else {
                val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = s.size; textAlign = Paint.Align.CENTER }
                val m = p.fontMetrics
                canvas.drawText(s.emoji, 0f, -(m.ascent + m.descent) / 2, p)
            }
            canvas.restore()
        }

        private fun strokePaint(width: Float, color: Int, alpha: Float) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
            strokeWidth = width
            this.color = color
            this.alpha = (alpha * 255).toInt()
        }

        /** smooth: quadratic curves through the midpoints (iOS DrawRender.path) */
        fun path(points: List<Offset>): Path {
            val p = Path()
            val f = points.firstOrNull() ?: return p
            p.moveTo(f.x, f.y)
            if (points.size == 1) p.lineTo(f.x + 0.01f, f.y)
            if (points.size >= 3) {
                for (i in 1 until points.size - 1) {
                    val a = points[i]
                    val b = points[i + 1]
                    p.quadTo(a.x, a.y, (a.x + b.x) / 2, (a.y + b.y) / 2)
                }
                p.lineTo(points.last().x, points.last().y)
            } else {
                points.drop(1).forEach { p.lineTo(it.x, it.y) }
            }
            return p
        }
    }
}
