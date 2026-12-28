package io.kojira.nosnya

import kotlin.math.roundToInt

/**
 * How [MediaGrid] fills the width a post gives it (iOS MediaGrid): how many columns of squares,
 * how large, and how many of the post's pictures show. Known from the width alone, before anything loads.
 * No Android here: scripts/media-grid-test-android.sh runs it on the host.
 *
 * `side` and `gap` are pixels.
 */
data class MediaGridLayout(val columns: Int, val side: Int, val gap: Int, val shown: Int) {
    companion object {
        private const val GAP = 4f
        /** from this width on (dp) there are three columns or more */
        private const val THREE_FROM = 278f
        /** past three columns, another one only when every square stays at least this large (dp) */
        private const val WIDE_SIDE = 130f
        /** two columns do not grow past this (dp) */
        private const val TWO_COLUMN_SIDE = 118f
        /** up to this many pictures all show */
        private const val ALL_UP_TO = 10
        /** with more pictures, at most this many squares, in full rows */
        private const val MOST = 12

        /** `width` in pixels. */
        fun of(width: Int, density: Float, count: Int): MediaGridLayout {
            val gap = (GAP * density).roundToInt()
            val dp = width / density
            val columns = if (dp < THREE_FROM) 2 else ((dp + GAP) / (WIDE_SIDE + GAP)).toInt().coerceIn(3, MOST)
            // rounded down: a row is never wider than the post
            val even = maxOf(0, (width - gap * (columns - 1)) / columns)
            val side = if (columns == 2) minOf(even, (TWO_COLUMN_SIDE * density).roundToInt()) else even
            val shown = if (count <= ALL_UP_TO) count else minOf(count, MOST / columns * columns)
            return MediaGridLayout(columns, side, gap, shown)
        }

        /** (dp) phones need only the first */
        private val PICTURE_SIDES = listOf(132f, 176f)

        /**
         * The size in pixels to read a picture at for a square of `side`: one of a few steps, so that
         * the timeline and the opened post, with squares of other sizes, use the same picture in memory.
         */
        fun pictureSide(side: Int, density: Float): Int =
            PICTURE_SIDES.map { (it * density).roundToInt() }.firstOrNull { it >= side } ?: side
    }
}
