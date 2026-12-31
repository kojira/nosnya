package io.kojira.nosnya

import android.graphics.Matrix
import android.graphics.RectF

/**
 * Non-destructive crop of a photo edit (iOS PhotoCrop). `rect` is in the
 * unrotated photo's coordinates (y down), so strokes, mosaics and stamps keep
 * theirs; the counterclockwise quarter `turns` (0..3) apply to the cropped result.
 */
data class PhotoCrop(val rect: RectF, val turns: Int = 0) {
    /** exported size in photo units */
    val outputWidth: Float get() = if (turns % 2 == 0) rect.width() else rect.height()
    val outputHeight: Float get() = if (turns % 2 == 0) rect.height() else rect.width()

    /** photo coordinates → exported image (`scale` output units per photo unit) */
    fun outputTransform(scale: Float = 1f): Matrix {
        val w = rect.width()
        val h = rect.height()
        val turn = Matrix()
        when ((turns % 4 + 4) % 4) {
            1 -> turn.setValues(floatArrayOf(0f, 1f, 0f, -1f, 0f, w, 0f, 0f, 1f))
            2 -> turn.setValues(floatArrayOf(-1f, 0f, w, 0f, -1f, h, 0f, 0f, 1f))
            3 -> turn.setValues(floatArrayOf(0f, -1f, h, 1f, 0f, 0f, 0f, 0f, 1f))
        }
        return Matrix().apply {
            setTranslate(-rect.left, -rect.top)
            postConcat(turn)
            postScale(scale, scale)
        }
    }

    /** the crop rectangle in the whole photo turned like this crop (the crop screen's space) */
    fun turnedRect(photoW: Float, photoH: Float): RectF =
        RectF(rect).also { full(photoW, photoH, turns).outputTransform().mapRect(it) }

    /** one more counterclockwise quarter turn of the result */
    fun turned(): PhotoCrop = copy(turns = (turns + 1) % 4)

    companion object {
        fun full(w: Float, h: Float, turns: Int = 0) = PhotoCrop(RectF(0f, 0f, w, h), turns)

        /** a crop from a rectangle in the turned photo's space */
        fun fromTurned(r: RectF, turns: Int, photoW: Float, photoH: Float): PhotoCrop {
            val back = Matrix()
            full(photoW, photoH, turns).outputTransform().invert(back)
            return PhotoCrop(RectF(r).also { back.mapRect(it) }, turns)
        }
    }
}

/** Crop frame shapes (width / height of the exported image), iOS CropAspect. */
enum class CropAspect(val label: Int?, val text: String?) {
    Free(R.string.crop_free, null), Original(R.string.crop_original, null), Square(R.string.crop_square, null),
    R4x3(null, "4:3"), R3x4(null, "3:4"), R16x9(null, "16:9"), R9x16(null, "9:16");

    /** null: free; `w`/`h` are the turned photo's size */
    fun ratio(w: Float, h: Float): Float? = when (this) {
        Free -> null
        Original -> w / maxOf(h, 1f)
        Square -> 1f
        R4x3 -> 4f / 3
        R3x4 -> 3f / 4
        R16x9 -> 16f / 9
        R9x16 -> 9f / 16
    }

    /** the same shape after a quarter turn */
    val turned: CropAspect get() = when (this) {
        R4x3 -> R3x4
        R3x4 -> R4x3
        R16x9 -> R9x16
        R9x16 -> R16x9
        else -> this
    }
}

/** Crop frame geometry, all in the turned photo's space (iOS CropGeometry). */
object CropGeometry {
    const val LEFT = 1
    const val RIGHT = 2
    const val TOP = 4
    const val BOTTOM = 8

    /** largest rectangle of `aspect` centred in `r` */
    fun fit(aspect: Float, r: RectF): RectF {
        var w = r.width()
        var h = w / aspect
        if (h > r.height()) { h = r.height(); w = h * aspect }
        return RectF(r.centerX() - w / 2, r.centerY() - h / 2, r.centerX() + w / 2, r.centerY() + h / 2)
    }

    /** slide `r` (no larger than `bounds`) back inside `bounds` */
    fun clamp(r: RectF, bounds: RectF): RectF {
        val x = r.left.coerceAtMost(bounds.right - r.width()).coerceAtLeast(bounds.left)
        val y = r.top.coerceAtMost(bounds.bottom - r.height()).coerceAtLeast(bounds.top)
        return RectF(x, y, x + r.width(), y + r.height())
    }

    /**
     * Drag `handle` (LEFT|RIGHT|TOP|BOTTOM bits) of `r` by (dx, dy), staying inside
     * `bounds`, no smaller than `minSide`, keeping `aspect` when set.
     */
    fun resize(r: RectF, handle: Int, dx: Float, dy: Float, bounds: RectF, aspect: Float?, minSide: Float): RectF {
        var minX = r.left
        var maxX = r.right
        var minY = r.top
        var maxY = r.bottom
        if (handle and LEFT != 0) minX = maxOf(bounds.left, minX + dx).coerceAtMost(maxX - minSide)
        if (handle and RIGHT != 0) maxX = minOf(bounds.right, maxX + dx).coerceAtLeast(minX + minSide)
        if (handle and TOP != 0) minY = maxOf(bounds.top, minY + dy).coerceAtMost(maxY - minSide)
        if (handle and BOTTOM != 0) maxY = minOf(bounds.bottom, maxY + dy).coerceAtLeast(minY + minSide)
        if (aspect == null) return RectF(minX, minY, maxX, maxY)
        val horizontal = handle and (LEFT or RIGHT) != 0
        val vertical = handle and (TOP or BOTTOM) != 0
        val roomW = when {
            handle and LEFT != 0 -> r.right - bounds.left
            handle and RIGHT != 0 -> bounds.right - r.left
            else -> 2 * minOf(r.centerX() - bounds.left, bounds.right - r.centerX())
        }
        val roomH = when {
            handle and TOP != 0 -> r.bottom - bounds.top
            handle and BOTTOM != 0 -> bounds.bottom - r.top
            else -> 2 * minOf(r.centerY() - bounds.top, bounds.bottom - r.centerY())
        }
        var w = when {
            horizontal && vertical -> maxOf(maxX - minX, (maxY - minY) * aspect)
            horizontal -> maxX - minX
            else -> (maxY - minY) * aspect
        }
        w = minOf(w, roomW, roomH * aspect)
        w = maxOf(w, minSide * maxOf(1f, aspect))
        val h = w / aspect
        val x = if (handle and LEFT != 0) r.right - w else if (handle and RIGHT != 0) r.left else r.centerX() - w / 2
        val y = if (handle and TOP != 0) r.bottom - h else if (handle and BOTTOM != 0) r.top else r.centerY() - h / 2
        return clamp(RectF(x, y, x + w, y + h), bounds)
    }
}
