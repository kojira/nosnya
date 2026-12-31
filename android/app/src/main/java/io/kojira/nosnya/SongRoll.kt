package io.kojira.nosnya

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlin.math.log2
import kotlin.math.max
import kotlinx.coroutines.delay
import org.json.JSONObject
import uniffi.nosnya_core.LyricLine

/** Notes of an sfx-song score for the overview roll, in beats (iOS SongRollNotes). */
class SongRollNotes(score: String) {
    class Note(val track: Int, val start: Double, val length: Double, val pitch: Double)
    val notes = ArrayList<Note>()
    var beats = 0.0; private set
    var bpm = 120.0; private set
    var low = 60.0; private set
    var high = 72.0; private set

    init {
        runCatching { JSONObject(score) }.getOrNull()?.let { body ->
            bpm = body.optDouble("bpm", 120.0).let { if (it.isNaN()) 120.0 else it }.coerceIn(40.0, 300.0)
            val tracks = body.optJSONArray("tracks")
            for (index in 0 until minOf(8, tracks?.length() ?: 0)) {
                val track = tracks!!.optJSONObject(index) ?: continue
                val noise = track.optString("wave") == "noise"
                var beat = 0.0
                val steps = track.optJSONArray("steps") ?: continue
                for (s in 0 until steps.length()) {
                    val step = steps.optJSONArray(s) ?: continue
                    if (step.length() != 2) continue
                    val length = (step.opt(1) as? Number)?.toDouble()?.coerceIn(0.01, 32.0) ?: continue
                    val pitch = pitch(step.opt(0))
                    if (pitch != null && (pitch > 0 || noise)) notes.add(Note(index, beat, length, if (noise) -1.0 else pitch))
                    beat += length
                }
                beats = max(beats, beat)
            }
            val pitches = notes.map { it.pitch }.filter { it >= 0 }
            if (pitches.isNotEmpty()) { val lo = pitches.min(); low = lo - 1; high = max(pitches.max() + 1, lo + 12) }
        }
    }

    /** MIDI number of a step's pitch (Hz or a note name); 0 for a rest */
    private fun pitch(value: Any?): Double? {
        if (value is Number) { val hz = value.toDouble(); return if (hz == 0.0) 0.0 else if (hz > 0) 69 + 12 * log2(hz / 440) else null }
        val name = value as? String ?: return null
        val base = mapOf('C' to 0, 'D' to 2, 'E' to 4, 'F' to 5, 'G' to 7, 'A' to 9, 'B' to 11)[name.firstOrNull()] ?: return null
        var rest = name.drop(1)
        var semi = base
        if (rest.startsWith("#")) { semi += 1; rest = rest.drop(1) } else if (rest.startsWith("b")) { semi -= 1; rest = rest.drop(1) }
        return rest.toIntOrNull()?.let { (12 * (it + 1) + semi).toDouble() }
    }
}

/** colour of a track in the roll */
fun rollTrackColor(index: Int, accent: Color): Color =
    listOf(accent, Color(0xFFFF9500), Color(0xFF30B0C7), Theme.pink, Color(0xFF34C759), Color(0xFFFFCC00), Color(0xFF007AFF), Color(0xFFFF3B30))[index % 8]

/**
 * The whole song as a piano roll, coloured by track, with a line at `progress` (0..1);
 * notes under the line light up while they sound (iOS SongRollOverview).
 */
@Composable
fun SongRollOverview(roll: SongRollNotes, active: Boolean, modifier: Modifier = Modifier, progress: () -> Double) {
    var at by remember { mutableStateOf(progress()) }
    LaunchedEffect(active, roll) { at = progress(); while (active) { delay(33); at = progress() } }
    val accent = MaterialTheme.colorScheme.primary
    val dark = LocalDarkTheme.current
    Canvas(modifier.clip(RoundedCornerShape(10.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh)) {
        if (roll.beats <= 0) return@Canvas
        val beat = at * roll.beats
        val row = size.height / (roll.high - roll.low + 1).toFloat()
        val lit = mutableListOf<Triple<Offset, Size, Color>>()
        for (n in roll.notes) {
            val y = if (n.pitch < 0) size.height - row else size.height - (n.pitch - roll.low + 1).toFloat() * row
            val x = (n.start / roll.beats).toFloat() * size.width
            val w = max(1f, (n.length / roll.beats).toFloat() * size.width - 0.5f)
            val h = max(1.5f, row - 0.5f)
            val sounding = active && n.start <= beat && beat < n.start + n.length
            val color = rollTrackColor(n.track, accent)
            drawRoundRect(color.copy(alpha = if (sounding) 1f else if (n.pitch < 0) 0.4f else 0.72f), Offset(x, y), Size(w, h), CornerRadius(minOf(1.5f, h / 2)))
            if (sounding) lit.add(Triple(Offset(x, y), Size(w, h), color))
        }
        val x = at.toFloat() * size.width
        val line = if (dark) Color.White else accent
        // light around the sounding notes and the play line (iOS SpectrumDraw.glowing, radius 5 pt)
        val glow = 5.dp.toPx()
        val blend = if (dark) BlendMode.Plus else BlendMode.SrcOver
        for ((spread, a) in listOf(glow * 1.6f to 0.12f, glow * 0.7f to 0.22f)) {
            val alpha = (if (dark) 1f else 0.5f) * a
            for ((o, sz, c) in lit) drawRoundRect(c.copy(alpha = alpha), Offset(o.x - 1 - spread, o.y - 1 - spread), Size(sz.width + 2 + spread * 2, sz.height + 2 + spread * 2), CornerRadius(2f + spread), blendMode = blend)
            drawRect(line.copy(alpha = alpha), Offset(x - 0.75f - spread, 0f), Size(1.5f + spread * 2, size.height), blendMode = blend)
        }
        for ((o, sz, c) in lit) drawRoundRect(c, Offset(o.x - 1, o.y - 1), Size(sz.width + 2, sz.height + 2), CornerRadius(2f))
        drawRect(line, Offset(x - 0.75f, 0f), Size(1.5f, size.height))
    }
}

/** "m:ss" of a frame count at 44.1 kHz; `up` rounds partial seconds up (durations) */
fun songClock(frame: Double, up: Boolean = false): String {
    val n = (if (up) ceil(frame / 44100) else frame / 44100).toInt()
    return "%d:%02d".format(n / 60, n % 60)
}

/** One row: play / stop at the left end, elapsed time, the seek slider, total time (iOS SongTransport). */
@Composable
fun SongTransport(frames: ULong, playing: Boolean, resting: Long, seek: (Long) -> Unit, toggle: () -> Unit) {
    var now by remember { mutableLongStateOf(resting) }
    var dragging by remember { mutableStateOf<Float?>(null) }
    LaunchedEffect(playing, resting, frames) {
        now = if (playing) SongPlayer.position(frames) else resting
        while (playing) { delay(200); now = SongPlayer.position(frames) }
    }
    val total = frames.toDouble()
    val fraction = dragging ?: if (frames > 0uL) (now / total).toFloat() else 0f
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PlayStopButton(playing, 40.dp) { if (frames > 0uL) toggle() }
        val style = MaterialTheme.typography.labelSmall
        Text(songClock(fraction * total), style = style, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Slider(fraction, { dragging = it }, Modifier.weight(1f), enabled = frames > 0uL,
            onValueChangeFinished = { dragging?.let { seek((it * total).toLong()) }; dragging = null })
        Text(songClock(total), style = style, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** the lyrics line at a beat (JP-08): the last line starting at or before it; empty clears */
fun lyricLine(lines: List<LyricLine>, beat: Double): String = lines.lastOrNull { it.beat <= beat + 1e-9 }?.text ?: ""

/**
 * The current lyrics line of a song while it plays, or where it rests (iOS SongLyricsLine).
 * `frame` is the position within one pass, so a loop starts the lyrics again.
 */
@Composable
fun SongLyricsLine(lines: List<LyricLine>, bpm: Double, lyricist: String?, active: Boolean, frame: () -> Long) {
    if (lines.isEmpty()) return
    fun current() = lyricLine(lines, frame().toDouble() / 44100 * bpm / 60)
    var line by remember(lines) { mutableStateOf(current()) }
    LaunchedEffect(active, lines) { line = current(); while (active) { delay(100); current().let { if (it != line) line = it } } }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(line.ifEmpty { " " }, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (!lyricist.isNullOrEmpty()) {
            Text(stringResource(R.string.lyrics_by, lyricist), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}
