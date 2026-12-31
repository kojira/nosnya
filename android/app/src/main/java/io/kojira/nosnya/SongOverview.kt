package io.kojira.nosnya

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import kotlin.math.max
import kotlin.math.min

/**
 * The whole song shrunk into the piano roll's place: every bar, every shown track, from its
 * lowest to its highest note (iOS SongOverview). Nothing is entered here; a tap reports the
 * score tick and semitone under the finger.
 */
@Composable
fun SongOverview(tracks: List<StudioTrack>, selected: Int, hidden: Set<Int>, bars: Int, modifier: Modifier = Modifier, open: (tick: Int, semitone: Int) -> Unit) {
    val rows = PianoRollSpec.ROWS
    // lowest and highest semitone drawn, a little beyond the notes and at least as many rows as the roll
    val used = tracks.indices.filter { it !in hidden }.flatMap { tracks[it].notes }.mapNotNull { pianoSemitone(it.pitch) }
    val range = if (used.isEmpty()) PianoRollSpec.DEFAULT_LOWEST..(PianoRollSpec.DEFAULT_LOWEST + rows - 1) else {
        val low = used.min(); val high = used.max()
        val extra = max(2, rows - (high - low + 1))
        (low - extra / 2)..(high + extra - extra / 2)
    }
    val count = range.last - range.first + 1
    val ticks = max(1, bars) * StudioTime.BAR
    val ink = MaterialTheme.colorScheme.onSurface
    val shownRange by rememberUpdatedState(range)
    val onOpen by rememberUpdatedState(open)
    Canvas(modifier.background(ink.copy(alpha = 0.06f)).pointerInput(ticks) {
        detectTapGestures { p ->
            val w = size.width.toFloat() / ticks
            val h = size.height.toFloat() / (shownRange.last - shownRange.first + 1)
            val tick = min(ticks - 1, max(0, (p.x / w).toInt()))
            val semi = shownRange.last - min(shownRange.last - shownRange.first, max(0, (p.y / h).toInt()))
            onOpen(tick, semi)
        }
    }) {
        val w = size.width / ticks
        val h = size.height / count
        range.reversed().forEachIndexed { row, semi ->
            if (((semi % 12) + 12) % 12 in listOf(1, 3, 6, 8, 10)) drawRect(ink.copy(alpha = 0.05f), Offset(0f, row * h), Size(size.width, h))
            if (semi % 12 == 0) drawRect(ink.copy(alpha = 0.2f), Offset(0f, (row + 1) * h - 1), Size(size.width, 1f))
        }
        for (b in 0..bars) {
            val x = min(size.width - 1, b * StudioTime.BAR * w)
            drawRect(ink.copy(alpha = 0.45f), Offset(x - 0.5f, 0f), Size(1f, size.height))
        }
        // the selected track last, on top
        val order = tracks.indices.filter { it !in hidden && it != selected } + (if (selected in hidden) emptyList() else listOf(selected))
        for (i in order) {
            val color = studioTrackColors[i % studioTrackColors.size].copy(alpha = if (i == selected) 1f else 0.55f)
            for (n in tracks[i].notes) {
                val semi = pianoSemitone(n.pitch) ?: continue
                if (semi !in range) continue
                drawRect(color, Offset(n.start * w, (range.last - semi) * h), Size(max(1f, n.length * w - 0.5f), max(1f, h - 0.5f)))
            }
        }
    }
}
