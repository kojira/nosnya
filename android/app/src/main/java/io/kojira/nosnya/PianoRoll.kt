package io.kojira.nosnya

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** colours of the studio's tracks (iOS layerColors: blue, orange, green, purple) */
val studioTrackColors = listOf(Color(0xFF007AFF), Color(0xFFFF9500), Color(0xFF34C759), Color(0xFFAF52DE))

private val pitchClasses = listOf("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B")

/** "C#4" for 49 (semitones from C0) */
fun pianoNoteName(semitone: Int): String = pitchClasses[((semitone % 12) + 12) % 12] + (semitone / 12)

/** 49 for "C#4"; null for anything else */
fun pianoSemitone(name: String): Int? {
    val letters = name.takeWhile { !it.isDigit() && it != '-' }
    val pc = pitchClasses.indexOf(letters).takeIf { it >= 0 } ?: return null
    return name.drop(letters.length).toIntOrNull()?.let { it * 12 + pc }
}

object PianoRollSpec {
    const val ROWS = 12
    const val DEFAULT_LOWEST = 48
    /** C1 at the bottom up to B8 at the top (the studio's pitches) */
    val lowestRange = 12..(8 * 12 + 11 - (ROWS - 1))
    /** width of the note names on the left */
    val labelWidth = 30.dp
}

private enum class RollDragKind { Pending, Scroll, Pitch, Stretch }

/**
 * One bar's worth of ticks from `start`, which can sit anywhere on the grid, so the view can
 * straddle two bars (iOS PianoRoll). A drag scrolls in the direction it starts: sideways in
 * time (unless it starts on a note's right edge, which resizes the note), up and down by semitones.
 */
@Composable
fun PianoRoll(
    step: Int, tracks: List<StudioTrack>, selected: Int, hidden: Set<Int>, bars: Int,
    start: Int, setStart: (Int) -> Unit, lowest: Int, setLowest: (Int) -> Unit,
    tap: (Int, String) -> Unit, stretch: (StudioNote) -> Unit, modifier: Modifier = Modifier,
) {
    val rows = PianoRollSpec.ROWS
    val track = tracks[selected]
    val editable = selected !in hidden && track.lockedJson == null
    fun semitone(row: Int) = lowest + rows - 1 - row
    val origin = start.toDouble()
    val end = origin + StudioTime.BAR
    // notes of the shown ticks above and below the shown rows
    val shownSemis = tracks.indices.filter { it !in hidden }.flatMap { tracks[it].notes }
        .filter { it.start < end && it.end > origin }.mapNotNull { pianoSemitone(it.pitch) }
    val above = shownSemis.filter { it > semitone(0) }.minOrNull()
    val below = shownSemis.filter { it < lowest }.maxOrNull()
    var preview by remember { mutableStateOf<StudioNote?>(null) }
    val state by rememberUpdatedState(listOf(start, lowest, step, bars, selected))
    val trackNow by rememberUpdatedState(track)
    val editableNow by rememberUpdatedState(editable)
    val aboveNow by rememberUpdatedState(above)
    val belowNow by rememberUpdatedState(below)
    val onTap by rememberUpdatedState(tap)
    val onStretch by rememberUpdatedState(stretch)
    val onStart by rememberUpdatedState(setStart)
    val onLowest by rememberUpdatedState(setLowest)
    val label = with(LocalDensity.current) { PianoRollSpec.labelWidth.toPx() }
    val grid = MaterialTheme.colorScheme.onSurface
    BoxWithConstraints(modifier) {
        val rowHeight = maxHeight / rows
        Canvas(Modifier.fillMaxSize().pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown()
                val (s0, l0, st, b) = state
                val h = size.height.toFloat() / rows
                val w = max(1f, (size.width - label) / StudioTime.BAR)
                fun cell(p: Offset): Pair<Int, String>? {
                    val x = (p.x - label) / w; val y = p.y / h
                    if (x < 0 || x >= StudioTime.BAR || y < 0 || y >= rows) return null
                    val tick = state[0] + x.toInt()
                    if (tick >= b * StudioTime.BAR) return null
                    return tick to pianoNoteName(state[1] + rows - 1 - y.toInt())
                }
                fun handle(p: Offset): StudioNote? {
                    if (!editableNow) return null
                    val (tick, pitch) = cell(p) ?: return null
                    return trackNow.notes.firstOrNull { it.pitch == pitch && tick >= max(it.start, it.end - st) && tick < it.end }
                }
                // preview and commit use the same snapped end
                fun resized(at: Offset): StudioNote? {
                    val note = handle(down.position) ?: return null
                    val tick = state[0] + (at.x - label) / w
                    val e = (tick / st).roundToInt() * st
                    val length = max(st - note.start % st, minOf(e - note.start, b * StudioTime.BAR - note.start, StudioTime.MAX_STEP))
                    return if (length == note.length) null else note.copy(length = length)
                }
                var kind = RollDragKind.Pending
                var total = Offset.Zero
                var last = down.position
                while (true) {
                    val ev = awaitPointerEvent()
                    val c = ev.changes.firstOrNull { it.id == down.id } ?: break
                    total += c.positionChange()
                    last = c.position
                    c.consume()
                    if (kind == RollDragKind.Pending && hypot(total.x, total.y) >= 10 * density) {
                        kind = if (abs(total.x) <= abs(total.y)) RollDragKind.Pitch else if (handle(down.position) != null) RollDragKind.Stretch else RollDragKind.Scroll
                    }
                    when (kind) {
                        // finger down shows higher notes, a row per semitone
                        RollDragKind.Pitch -> onLowest((l0 + (total.y / h).roundToInt()).coerceIn(PianoRollSpec.lowestRange))
                        RollDragKind.Scroll -> onStart((s0 - (total.x / w).roundToInt()).coerceIn(0, lastStartOf(b)))
                        RollDragKind.Stretch -> preview = resized(c.position)
                        RollDragKind.Pending -> {}
                    }
                    if (!c.pressed) break
                }
                preview = null
                when (kind) {
                    RollDragKind.Scroll -> onStart(((state[0].toDouble() / st).roundToInt() * st).coerceIn(0, lastStartOf(b)))
                    RollDragKind.Stretch -> resized(last)?.let(onStretch)
                    RollDragKind.Pitch -> {}
                    RollDragKind.Pending -> {
                        if (down.position.x < label) {
                            // the ▲ / ▼ marks in the label column: bring the nearest note outside into view
                            val row = (down.position.y / h).toInt()
                            if (row == 0) aboveNow?.let { onLowest(min(PianoRollSpec.lowestRange.last, it - (rows - 1))) }
                            if (row == rows - 1) belowNow?.let { onLowest(max(PianoRollSpec.lowestRange.first, it)) }
                        } else if (editableNow) cell(down.position)?.let { (t, p) -> onTap(t, p) }
                    }
                }
            }
        }) {
            val h = size.height / rows
            val w = max(1f, (size.width - label) / StudioTime.BAR)
            fun x(tick: Double) = label + ((tick - origin) * w).toFloat()
            for (row in 0 until rows) if (semitone(row) % 12 == 0) drawRect(grid.copy(alpha = 0.6f), Offset(0f, (row + 1) * h - 1.5f), Size(label, 1.5f))
            clipRect(left = label) {
                for (row in 0 until rows) {
                    val black = (semitone(row) % 12) in listOf(1, 3, 6, 8, 10)
                    var tick = floor(origin / step).toInt() * step
                    while (tick < end) {
                        val alpha = (if (tick % StudioTime.BEAT == 0) 0.24f else 0.09f) + (if (black) 0.12f else 0f)
                        drawRect(grid.copy(alpha = alpha * 0.5f), Offset(x(tick.toDouble()), row * h), Size(w * step, h))
                        drawRect(grid.copy(alpha = 0.08f), Offset(x(tick.toDouble()) + 0.5f, row * h + 0.5f), Size(w * step - 1, h - 1), style = Stroke(1f))
                        tick += step
                    }
                }
                for (row in 0 until rows) if (semitone(row) % 12 == 0) drawRect(grid.copy(alpha = 0.6f), Offset(label, (row + 1) * h - 1.5f), Size(size.width, 1.5f))
                // give simultaneous voices stable bands, even when a note spans several ticks
                val visible = tracks.indices.filter { it !in hidden }
                val notes = visible.map { i ->
                    val voice = preview?.takeIf { i == selected }?.let { p -> tracks[i].replace(p.start, p.end, listOf(p)) } ?: tracks[i]
                    voice.notes.filter { it.start < end && it.end > origin }
                }
                visible.forEachIndexed { lane, i ->
                    for (n in notes[lane]) {
                        val semi = pianoSemitone(n.pitch) ?: continue
                        val row = semitone(0) - semi
                        if (row !in 0 until rows) continue
                        val overlaps = notes.indices.any { o -> o != lane && notes[o].any { it.pitch == n.pitch && it.start < n.end && it.end > n.start } }
                        val band = h / (if (overlaps) visible.size else 1)
                        val from = max(origin, n.start.toDouble()); val to = min(end, n.end.toDouble())
                        val top = row * h + (if (overlaps) lane * band else 0f) + 0.5f
                        val rw = ((to - from) * w).toFloat() - 1
                        val rh = max(1f, band - 1)
                        val color = studioTrackColors[i % studioTrackColors.size].copy(alpha = if (selected == i) 1f else 0.5f)
                        drawRoundRect(color, Offset(x(from), top), Size(rw, rh), CornerRadius(min(4f, band / 3)))
                        if (selected == i && n.end <= end) {
                            val hh = min(12f, rh * 0.65f)
                            drawRect(Color.White, Offset(x(from) + rw - 5, top + rh / 2 - hh / 2), Size(2f, hh))
                        }
                    }
                }
                // where one bar ends and the next starts, when the view straddles them
                var boundary = (start / StudioTime.BAR + 1) * StudioTime.BAR
                while (boundary < end) {
                    drawRect(grid.copy(alpha = 0.75f), Offset(x(boundary.toDouble()) - 1, 0f), Size(2f, size.height))
                    boundary += StudioTime.BAR
                }
            }
        }
        Column(Modifier.width(PianoRollSpec.labelWidth)) {
            for (row in 0 until rows) {
                val note = semitone(row)
                val mark = if (row == 0 && above != null) "▲" else if (row == rows - 1 && below != null) "▼" else null
                Box(Modifier.width(PianoRollSpec.labelWidth).height(rowHeight)
                    .then(if (mark != null) Modifier.background(MaterialTheme.colorScheme.primary, RoundedCornerShape(4.dp)) else Modifier),
                    contentAlignment = Alignment.Center) {
                    Text(if (mark != null) (if (row == 0) "$mark\n" else "") + pianoNoteName(note) + (if (row != 0) "\n$mark" else "") else pianoNoteName(note),
                        fontSize = 9.sp, lineHeight = 10.sp, fontFamily = FontFamily.Monospace, maxLines = 2,
                        fontWeight = if (note % 12 == 0 || mark != null) FontWeight.Bold else FontWeight.Normal,
                        color = if (mark != null) Color.White else MaterialTheme.colorScheme.onSurface)
                }
            }
        }
    }
}

private fun lastStartOf(bars: Int) = max(0, bars - 1) * StudioTime.BAR
