package io.kojira.nosnya

import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.nosnya_core.LyricLine
import uniffi.nosnya_core.SongAudio
import uniffi.nosnya_core.StudioVersion
import uniffi.nosnya_core.auditionScore
import uniffi.nosnya_core.scoreLyrics

/**
 * Top of the song screen (iOS SongDetailPanel): levels and the whole score sharing the
 * height left over, the transport and the facts of the chosen version. Choosing another
 * version while playing keeps it playing.
 */
@Composable
fun SongDetailPanel(version: StudioVersion, origin: StudioVersion?, token: String, note: String?, modifier: Modifier = Modifier, openProfile: (String) -> Unit) {
    val context = LocalContext.current
    val playing = SongPlayer.owner == token
    var audio by remember { mutableStateOf<SongAudio?>(null) }
    var roll by remember { mutableStateOf(SongRollNotes("")) }
    var resting by remember { mutableLongStateOf(0L) }
    var lyrics by remember { mutableStateOf(listOf<LyricLine>()) }
    val frames = audio?.frameCount() ?: 0uL
    val cannotPlay = stringResource(R.string.song_cannot_play)
    fun start(from: Long) {
        val a = audio ?: return
        runCatching { SongPlayer.play(a, token, from) }.onFailure { Toast.makeText(context, String.format(cannotPlay, it.message ?: ""), Toast.LENGTH_SHORT).show() }
    }
    fun toggle() {
        if (playing) { resting = SongPlayer.position(frames); SongPlayer.stop(); return }
        start(if (resting >= frames.toLong()) 0 else resting)
    }
    fun seek(frame: Long) {
        resting = minOf(frame, if (frames > 0uL) frames.toLong() - 1 else 0)
        if (playing) start(resting)
    }
    LaunchedEffect(version.id) {
        val score = version.score
        val loaded = withContext(Dispatchers.Default) { Triple(auditionScore(score), SongRollNotes(score), scoreLyrics(score)) }
        val at = if (playing) SongPlayer.position(frames) else resting
        audio = loaded.first; roll = loaded.second; lyrics = loaded.third
        val n = loaded.first?.frameCount()?.toLong() ?: 0
        resting = if (n > 0) at % n else 0
        // another version chosen while playing: carry on with it from the same place
        if (playing) start(resting)
    }
    val looping = remember(version.score) { runCatching { JSONObject(version.score).optBoolean("loop") }.getOrDefault(false) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            // the levels get the larger share; the roll about two thirds of theirs
            val levels = (maxHeight - 10.dp) / 1.65f
            val rollHeight = maxHeight - 10.dp - levels
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                SpectrumView(playing, Modifier.fillMaxWidth().height(levels), ::toggle)
                SongRollOverview(roll, playing, Modifier.fillMaxWidth().height(rollHeight)) {
                    if (frames == 0uL) 0.0 else (if (playing) SongPlayer.position(frames) else resting).toDouble() / frames.toDouble()
                }
            }
        }
        SongTransport(frames, playing, resting, ::seek, ::toggle)
        SongLyricsLine(lyrics, roll.bpm, if (version.lyricist != version.owner) version.lyricistName else null, playing) {
            if (playing) SongPlayer.position(frames) else resting
        }
        val secondary = MaterialTheme.colorScheme.onSurfaceVariant
        val small = MaterialTheme.typography.labelSmall
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            AuthorLine(version.author, version.owner, null) { openProfile(version.owner) }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(stringResource(R.string.song_facts, bpmText(roll.bpm), songClock(frames.toDouble(), up = true), version.count.toInt()), style = small, color = secondary)
                if (looping) Icon(Ph.Repeat, stringResource(R.string.loop), Modifier.size(14.dp), tint = secondary)
            }
            if (version.tags.isNotEmpty()) {
                Text(version.tags.joinToString(" ") { "#$it" }, style = small, color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            origin?.let { o ->
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(stringResource(R.string.original_song, o.title), Modifier.weight(1f, fill = false), style = small, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(o.author, Modifier.widthIn(max = 140.dp).clickable { openProfile(o.owner) }, style = small, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            note?.let { Text(it, style = small, color = secondary, maxLines = 2) }
        }
    }
}

/** BPM as iOS formats it: no ".0" for whole numbers */
fun bpmText(bpm: Double): String = if (bpm == Math.floor(bpm)) bpm.toLong().toString() else bpm.toString()
