package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.AddCircleOutline
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToLong

/**
 * Timed lyrics for a score (JP-08, iOS LyricsEditor). Write or paste the lyrics, one line per
 * row (an empty row clears the lyrics there), then play the song and tap "next line" as each
 * line starts. Beats snap to a quarter beat and can be nudged by a quarter beat afterwards.
 * Rows without a time are not kept.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LyricsEditor(score: StudioScore, close: (List<StudioLyric>) -> Unit) {
    val token = remember { java.util.UUID.randomUUID().toString() }
    var text by remember { mutableStateOf(score.lyrics.joinToString("\n") { it.text }) }
    var beats by remember { mutableStateOf(score.lyrics.map<StudioLyric, Double?> { it.beat }) }
    var cursor by remember { mutableIntStateOf(0) }
    var message by remember { mutableStateOf<String?>(null) }
    val audio = remember { score.wire(0 until score.bars * StudioTime.BAR)?.let { uniffi.nosnya_core.auditionScore(it) } }
    val playing = SongPlayer.owner == token
    val lines = text.split("\n").dropLastWhile { it.isEmpty() }
    val lastBeat = score.bars * 4.0
    // keep one time per row when rows are added or removed
    if (beats.size != lines.size) beats = beats.take(lines.size) + List(max(0, lines.size - beats.size)) { null }
    if (cursor > lines.size) cursor = lines.size
    DisposableEffect(Unit) { onDispose { if (SongPlayer.owner == token) SongPlayer.stop() } }
    val cannotPlay = stringResource(R.string.song_cannot_play)
    val pastEnd = stringResource(R.string.past_song_end)
    fun play() { audio?.let { a -> runCatching { SongPlayer.play(a, token) }.onFailure { message = String.format(cannotPlay, it.message ?: "") } } }
    fun commit(): List<StudioLyric> = lines.zip(beats).mapNotNull { (line, beat) ->
        beat?.let { StudioLyric(it, line.filter { c -> c != '\n' && c != '\r' }.let { s -> s.substring(0, s.offsetByCodePoints(0, min(s.codePointCount(0, s.length), StudioScore.MAX_LYRIC_CHARS))) }) }
    }.take(StudioScore.MAX_LYRICS)
    /** the line at the cursor starts now (a quarter beat grid, after the line before) */
    fun mark() {
        val a = audio ?: return
        if (cursor >= lines.size) return
        val frame = SongPlayer.position(a.frameCount())
        var beat = (frame.toDouble() / 44100 * score.bpm / 60 * 4).roundToLong() / 4.0
        beats.take(cursor).filterNotNull().lastOrNull()?.let { beat = max(beat, it + 0.25) }
        if (beat > lastBeat) { message = pastEnd; return }
        // later rows timed before this one are timed again
        beats = beats.mapIndexed { j, b -> if (j == cursor) beat else if (j > cursor && b != null && b <= beat) null else b }
        cursor += 1
    }
    fun nudge(i: Int, by: Double) {
        val beat = beats[i] ?: return
        val low = beats.take(i).filterNotNull().lastOrNull()?.let { it + 0.25 } ?: 0.0
        val high = beats.drop(i + 1).filterNotNull().firstOrNull()?.let { it - 0.25 } ?: lastBeat
        beats = beats.toMutableList().also { it[i] = min(max(beat + by, low), high) }
    }
    ModalBottomSheet({ close(commit()) }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = 12.dp).padding(bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.lyrics), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                TextButton({ close(commit()) }) { Text(stringResource(R.string.done)) }
            }
            OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().heightIn(min = 90.dp, max = 150.dp),
                placeholder = { Text(stringResource(R.string.lyrics_placeholder)) })
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                PlayStopButton(playing, 32.dp) { if (playing) SongPlayer.stop() else play() }
                TextButton({ cursor = 0; beats = beats.map { null }; play() }, enabled = lines.isNotEmpty()) { Text(stringResource(R.string.from_start)) }
                Box(Modifier.weight(1f))
                Button(::mark, enabled = playing && cursor < lines.size) { Text(stringResource(R.string.next_line)) }
            }
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 320.dp)) {
                items(lines.size, key = { it }) { i ->
                    val line = lines[i]
                    Row(Modifier.fillMaxWidth().clickable { cursor = i }.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, Modifier.size(16.dp), tint = if (i == cursor) MaterialTheme.colorScheme.primary else Color.Transparent)
                        Text(line.ifEmpty { stringResource(R.string.lyrics_clear_row) }, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                            color = if (line.isEmpty()) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
                        val beat = beats.getOrNull(i)
                        if (beat != null) {
                            IconButton({ nudge(i, -0.25) }, Modifier.size(32.dp)) { Icon(Icons.Outlined.RemoveCircleOutline, stringResource(R.string.earlier)) }
                            Text(stringResource(R.string.bar_beat, (beat / 4).toInt() + 1, bpmText(beat % 4 + 1)), Modifier.widthIn(min = 64.dp), style = MaterialTheme.typography.labelSmall)
                            IconButton({ nudge(i, 0.25) }, Modifier.size(32.dp)) { Icon(Icons.Outlined.AddCircleOutline, stringResource(R.string.later)) }
                        } else Text("—", Modifier.widthIn(min = 64.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            Text(message ?: stringResource(R.string.lyrics_help), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
