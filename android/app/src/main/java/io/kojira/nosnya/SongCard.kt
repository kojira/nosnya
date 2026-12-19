package io.kojira.nosnya

import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.QueueMusic
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material.icons.outlined.Repeat
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.delay
import uniffi.nosnya_core.SongInfo

/**
 * A song in a post (iOS SongCard): play / stop, the composer screen, title, author,
 * BPM · length · tracks, and the lyrics line while it plays. `fixedId` is a song event;
 * otherwise the card follows the latest version at pubkey + identifier.
 */
@Composable
fun SongCard(fixedId: String? = null, pubkey: String = "", identifier: String = "", relays: List<String> = emptyList()) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val context = LocalContext.current
    val token = remember { java.util.UUID.randomUUID().toString() }
    var currentId by remember { mutableStateOf<String?>(null) }
    var info by remember { mutableStateOf<SongInfo?>(null) }
    var waited by remember { mutableStateOf(false) }
    val playing = SongPlayer.owner == token
    fun reload() {
        val id = fixedId ?: model.engine.latestSong(pubkey, identifier) ?: return
        if (id != currentId || (info?.withdrawn == false && model.engine.deletedAmong(listOf(id)).isNotEmpty())) {
            if (SongPlayer.owner == token) SongPlayer.stop()
            currentId = id
            info = model.engine.songInfo(id)
        }
    }
    LaunchedEffect(Unit) { delay(10_000); waited = true }
    LaunchedEffect(model.tick) { reload() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        if (fixedId == null) model.engine.openSong(token, pubkey, identifier, relays)
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP && SongPlayer.owner == token) SongPlayer.stop() }
        lifecycle.addObserver(obs)
        onDispose {
            lifecycle.removeObserver(obs)
            if (SongPlayer.owner == token) SongPlayer.stop()
            if (fixedId == null) model.engine.closeSong(token)
        }
    }
    val cannotPlay = stringResource(R.string.song_cannot_play)
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.labelSmall
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(12.dp)).padding(10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        val i = info
        val audio = i?.audio
        if (audio != null) {
            PlayStopButton(playing, 36.dp) {
                if (playing) SongPlayer.stop()
                else runCatching { SongPlayer.play(audio, token) }.onFailure { Toast.makeText(context, String.format(cannotPlay, it.message ?: ""), Toast.LENGTH_SHORT).show() }
            }
            IconButton({ currentId?.let(actions.openSong) }, Modifier.size(32.dp)) {
                Icon(Icons.AutoMirrored.Outlined.QueueMusic, stringResource(R.string.compose), tint = MaterialTheme.colorScheme.primary)
            }
        } else {
            Icon(Icons.Outlined.MusicNote, null, Modifier.width(44.dp), tint = secondary)
        }
        Column(Modifier.weight(1f).clickable(enabled = fixedId == null && currentId != null) { currentId?.let(actions.openNote) }, verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text("sfx-song", style = small, fontWeight = FontWeight.Bold, color = secondary)
            if (i == null) {
                Text(stringResource(if (waited) R.string.song_not_found else R.string.song_loading), style = small)
                return@Column
            }
            Text(i.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (i.pubkey.isEmpty()) Text(i.author, style = small, maxLines = 1)
            else Text(i.author, Modifier.clickable { actions.openProfile(i.pubkey) }, style = small, maxLines = 1)
            if (audio == null) {
                Text(stringResource(if (i.withdrawn) R.string.song_withdrawn else R.string.song_cannot_play_short), style = small)
                return@Column
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(stringResource(R.string.song_facts, bpmText(i.bpm), songClock(i.seconds * 44100, up = true), i.tracks.toInt()), style = small, color = secondary)
                if (i.looping) Icon(Icons.Outlined.Repeat, stringResource(R.string.loop), Modifier.size(14.dp), tint = secondary)
            }
            val lyricist = if (i.lyricist != i.pubkey) i.lyricistName else null
            if (playing) {
                SongLyricsLine(i.lyrics, i.bpm, lyricist, true) { SongPlayer.position(audio.frameCount()) }
            } else if (i.lyrics.isNotEmpty()) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                    Icon(Icons.Outlined.FormatQuote, null, Modifier.size(12.dp), tint = secondary)
                    Text(if (!lyricist.isNullOrEmpty()) stringResource(R.string.lyrics_by, lyricist) else stringResource(R.string.with_lyrics),
                        style = small, color = secondary, maxLines = 1)
                }
            }
        }
    }
}
