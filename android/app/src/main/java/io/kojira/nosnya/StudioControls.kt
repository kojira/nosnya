package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Redo
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.CloseFullscreen
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.OpenInFull
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** label of a track's sound */
@Composable
fun waveName(wave: String): String = stringResource(when (wave) {
    "triangle" -> R.string.wave_triangle
    "sine" -> R.string.wave_sine
    "sawtooth" -> R.string.wave_sawtooth
    "noise" -> R.string.wave_noise
    else -> R.string.wave_square
})

val studioWaves = listOf("square", "triangle", "sine", "sawtooth", "noise")

@Composable
private fun SmallIcon(icon: ImageVector, label: String, enabled: Boolean = true, onClick: () -> Unit) {
    IconButton(onClick, Modifier.size(36.dp), enabled = enabled) { Icon(icon, label, Modifier.size(20.dp)) }
}

/** a light rounded box that shows which controls belong together */
@Composable
private fun GroupBox(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f), RoundedCornerShape(8.dp)).padding(horizontal = 2.dp),
        verticalAlignment = Alignment.CenterVertically, content = content)
}

/** play / stop, undo / redo, and the tempo (iOS transport) */
@Composable
fun StudioTransport(s: StudioState, cannotPlay: String) {
    var bpmText by remember { mutableStateOf<String?>(null) }
    fun commit() {
        val t = bpmText ?: return
        bpmText = null
        t.trim().toDoubleOrNull()?.takeIf { it.isFinite() }?.let { v -> s.edit { it.copy(bpm = min(300.0, max(40.0, Math.round(v).toDouble()))) } }
    }
    val tempoOk = s.score.parent == null
    Row(verticalAlignment = Alignment.CenterVertically) {
        PlayStopButton(s.isPlaying, 32.dp) { if (s.isPlaying) s.stop() else s.play(cannotPlay = cannotPlay) }
        SmallIcon(Icons.AutoMirrored.Outlined.Undo, stringResource(R.string.undo), s.undo.isNotEmpty()) { s.undoOnce() }
        SmallIcon(Icons.AutoMirrored.Outlined.Redo, stringResource(R.string.redo), s.redo.isNotEmpty()) { s.redoOnce() }
        Box(Modifier.weight(1f))
        GroupBox {
            SmallIcon(Icons.Outlined.Remove, stringResource(R.string.tempo_down), tempoOk && s.score.bpm > 40) { s.edit { it.copy(bpm = max(40.0, Math.round(it.bpm - 1).toDouble())) } }
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(bpmText(s.score.bpm), Modifier.width(44.dp).clickable(enabled = tempoOk) { bpmText = bpmText(s.score.bpm) }, textAlign = TextAlign.Center)
                Text("BPM", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            SmallIcon(Icons.Outlined.Add, stringResource(R.string.tempo_up), tempoOk && s.score.bpm < 300) { s.edit { it.copy(bpm = min(300.0, Math.round(it.bpm + 1).toDouble())) } }
        }
    }
    bpmText?.let { t ->
        @OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
        BasicAlertDialog({ commit() }) {
            Column(Modifier.background(MaterialTheme.colorScheme.surface, RoundedCornerShape(16.dp)).padding(16.dp)) {
                TextField(t, { bpmText = it }, label = { Text(stringResource(R.string.tempo)) }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), keyboardActions = KeyboardActions(onDone = { commit() }))
                TextButton({ commit() }, Modifier.align(Alignment.End)) { Text(stringResource(R.string.done)) }
            }
        }
    }
}

/** the track buttons, then show / hide, mute, the sound and the volume of the selected one (iOS trackControls) */
@Composable
fun StudioTrackControls(s: StudioState, cannotPlay: String) {
    val score = s.score
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
            score.tracks.forEachIndexed { i, t ->
                val color = studioTrackColors[i % studioTrackColors.size]
                val selected = s.track == i
                Column(
                    Modifier.weight(1f).heightIn(min = 40.dp).background(color.copy(alpha = if (selected) 0.28f else 0.08f), RoundedCornerShape(8.dp))
                        .border(if (selected) 3.dp else 1.dp, color, RoundedCornerShape(8.dp)).clickable { s.track = i }.padding(2.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("${i + 1}", fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelMedium)
                        if (i < score.locked) Icon(Icons.Outlined.Lock, null, Modifier.size(11.dp))
                        if (i in s.hidden) Icon(Icons.Outlined.VisibilityOff, null, Modifier.size(11.dp))
                        if (i in s.muted) Icon(Icons.AutoMirrored.Outlined.VolumeOff, null, Modifier.size(11.dp))
                    }
                    Text(waveName(t.wave), style = MaterialTheme.typography.labelSmall, maxLines = 1)
                }
            }
            // a version adds at most 4 tracks of its own (JP-03, JP-04)
            if (score.tracks.size - score.locked < 4) SmallIcon(Icons.Outlined.Add, stringResource(R.string.add_track)) { s.addTrack() }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            val hidden = s.track in s.hidden
            SmallIcon(if (hidden) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility, stringResource(if (hidden) R.string.show_track else R.string.hide_track)) {
                s.hidden = if (hidden) s.hidden - s.track else s.hidden + s.track
            }
            val muted = s.track in s.muted
            SmallIcon(if (muted) Icons.AutoMirrored.Outlined.VolumeOff else Icons.AutoMirrored.Outlined.VolumeUp, stringResource(if (muted) R.string.unmute else R.string.mute)) {
                s.muted = if (muted) s.muted - s.track else s.muted + s.track
                if (s.isPlaying) s.play(cannotPlay = cannotPlay)
            }
            var menu by remember { mutableStateOf(false) }
            Box {
                TextButton({ menu = true }, enabled = !s.locked) { Text(waveName(s.current.wave)) }
                DropdownMenu(menu, { menu = false }) {
                    studioWaves.forEach { w -> DropdownMenuItem({ Text(waveName(w)) }, { menu = false; s.editTrack { it.copy(wave = w) } }) }
                }
            }
            val volume = stringResource(R.string.volume)
            Slider(s.current.volume.toFloat(), { v -> s.editTrack { it.copy(volume = (v * 100).roundToInt() / 100.0) } }, Modifier.weight(1f)
                .semantics { contentDescription = volume }, enabled = !s.locked, valueRange = 0.01f..0.3f)
        }
    }
}

/** which bar is shown, adding bars, the whole song, and the shown octave (iOS barControls) */
@Composable
fun StudioBarControls(s: StudioState) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        GroupBox {
            // to the head of the bar at the left edge, or of the one before it
            SmallIcon(Icons.Outlined.ChevronLeft, stringResource(R.string.previous_bar), s.start > 0) {
                s.following = false; s.show(if (s.start % StudioTime.BAR == 0) s.bar - 1 else s.bar)
            }
            Text("${s.bar + 1}/${s.score.bars}", style = MaterialTheme.typography.labelMedium)
            SmallIcon(Icons.Outlined.ChevronRight, stringResource(R.string.next_bar), s.bar < s.score.bars - 1) { s.following = false; s.show(s.bar + 1) }
        }
        var menu by remember { mutableStateOf(false) }
        Box {
            SmallIcon(Icons.Outlined.LibraryAdd, stringResource(R.string.add_bar), s.score.bars < 64) { menu = true }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem({ Text(stringResource(R.string.add_empty_bar)) }, { menu = false; s.appendBar(false) })
                DropdownMenuItem({ Text(stringResource(R.string.copy_bar_to_end)) }, { menu = false; s.appendBar(true) })
            }
        }
        SmallIcon(if (s.overview) Icons.Outlined.CloseFullscreen else Icons.Outlined.OpenInFull, stringResource(R.string.whole_song)) { s.overview = !s.overview }
        Box(Modifier.weight(1f))
        GroupBox {
            // one semitone per press
            SmallIcon(Icons.Outlined.KeyboardArrowDown, stringResource(R.string.semitone_down), s.lowest > PianoRollSpec.lowestRange.first) { s.lowest -= 1 }
            Text(pianoNoteName(s.lowest) + "–" + pianoNoteName(s.lowest + PianoRollSpec.ROWS - 1), style = MaterialTheme.typography.labelMedium)
            SmallIcon(Icons.Outlined.KeyboardArrowUp, stringResource(R.string.semitone_up), s.lowest < PianoRollSpec.lowestRange.last) { s.lowest += 1 }
        }
    }
}
