package io.kojira.nosnya

import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Brush
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.GroupAdd
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Lyrics
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.launch
import uniffi.nosnya_core.SongScene
import uniffi.nosnya_core.StudioVersion

/**
 * A published song (iOS StudioDetail): the panel for the chosen version, then what can be
 * done with it — draw for it, join the collab, add lyrics, edit, share, scenes, history —
 * and its reactions.
 */
@Composable
fun SongDetailScreen(model: AppModel, id: String, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val context = LocalContext.current
    val token = remember { java.util.UUID.randomUUID().toString() }
    val owner = model.engine.myPubkey() ?: ""
    var history by remember { mutableStateOf(listOf<StudioVersion>()) }
    var scenes by remember { mutableStateOf(listOf<SongScene>()) }
    var join by remember { mutableStateOf(false) }
    var version by remember { mutableStateOf(0uL) }
    var chosen by remember { mutableStateOf<String?>(null) }
    var sheet by remember { mutableStateOf<SongSheet?>(null) }
    fun stop() { if (SongPlayer.owner?.startsWith(token) == true) SongPlayer.stop() }
    suspend fun refresh() {
        history = model.read { it.scoreHistory(id) }
        scenes = model.read { it.scoreScenes(id) }
        val root = history.firstOrNull()
        join = root != null && root.allowed && model.read { it.scoreOpen(root.owner, root.identifier) }
    }
    LaunchedEffect(id) {
        model.read { it.requestMixSources(listOf(id)) }
        history = model.read { it.scoreHistory(id) }
        history.firstOrNull()?.takeIf { it.allowed }?.let { root -> model.read { it.openSong(token, root.owner, root.identifier, emptyList()) } }
        refresh()
    }
    LaunchedEffect(model.tick) { version = model.engine.creativeVersion() }
    LaunchedEffect(version) { if (version > 0uL) refresh() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) stop() }
        lifecycle.addObserver(obs)
        onDispose { lifecycle.removeObserver(obs); stop(); model.engine.closeSong(token) }
    }
    val cannotEdit = stringResource(R.string.song_cannot_edit)
    fun begin(fork: Boolean, lyrics: Boolean = false) {
        stop()
        // a fork is a new song: it starts without the original's scenes, which stay pinned to that version
        val score = StudioScore.open(history, fork) ?: run { Toast.makeText(context, cannotEdit, Toast.LENGTH_LONG).show(); return }
        val withScenes = if (fork) score else score.copy(scenes = scenes.filter { it.available }.map { StudioScene(it.art, it.bar.toInt()) })
        model.studio = StudioSession(owner, StudioDraft(score = withScenes), lyrics)
    }
    val song = history.lastOrNull()
    val shown = history.firstOrNull { it.id == chosen } ?: song
    val title = song?.title ?: stringResource(R.string.compose)
    Scaffold(topBar = { BackTopBar(title, onBack) }) { inner ->
        if (song == null || shown == null) {
            Box(Modifier.fillMaxSize().padding(inner), contentAlignment = Alignment.Center) { Text(stringResource(R.string.song_not_editable)) }
            return@Scaffold
        }
        Column(Modifier.fillMaxSize().padding(inner).padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val origin = history.firstOrNull()?.takeIf { history.size > 1 && shown.id != it.id }
            SongDetailPanel(shown, origin, token, if (song.detached) stringResource(R.string.song_detached_note) else null, Modifier.weight(1f)) {
                stack.push(PostRoute.Profile(it))
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                    if (join && owner.isNotEmpty()) {
                        ActionIcon(Icons.Outlined.Brush, stringResource(R.string.draw_for_song)) { stop(); sheet = SongSheet.NewDrawing }
                        if (!song.detached) ActionIcon(Icons.Outlined.GroupAdd, stringResource(R.string.join_collab)) { begin(true) }
                        if (!song.detached && song.owner != owner) ActionIcon(Icons.Outlined.Lyrics, stringResource(R.string.add_lyrics)) { begin(true, lyrics = true) }
                    }
                    if (song.owner == owner && !song.detached) ActionIcon(Icons.Outlined.Edit, stringResource(R.string.edit_published_song)) { begin(false) }
                    if (model.canPost) ActionIcon(Icons.Outlined.Share, stringResource(R.string.share_song)) { sheet = SongSheet.Share }
                    if (scenes.isNotEmpty()) ActionIcon(Icons.Outlined.PhotoLibrary, stringResource(R.string.scenes)) { stop(); sheet = SongSheet.Scenes }
                    ActionIcon(Icons.Outlined.History, stringResource(R.string.collab_history)) { sheet = SongSheet.History }
                }
                Box(Modifier.weight(1f).padding(start = 4.dp)) { WorkReactions(song.id, song.owner) }
            }
        }
    }
    when (sheet) {
        SongSheet.NewDrawing -> NewDrawingSheet({ sheet = null }) { pixel, grid -> sheet = null; stack.push(PostRoute.DrawEdit(DrawStart.New(pixel, grid, id))) }
        SongSheet.Share -> song?.let { ShareToSheet(model, "nostr:" + it.address) { sheet = null } }
        SongSheet.Scenes -> SimpleSheet(stringResource(R.string.scenes), { sheet = null }) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp)) { MixPlayback(model, scenes, id) }
        }
        SongSheet.History -> shown?.let { s ->
            SimpleSheet(stringResource(R.string.collab_history), { sheet = null }) {
                LazyColumn(contentPadding = PaddingValues(bottom = 24.dp)) {
                    items(history.size, key = { history[it].id }) { i ->
                        val v = history[i]
                        HistoryRow(model, v, if (i == 0) 1 else history[i - 1].count.toInt() + 1, v.id == s.id, { chosen = v.id }) {
                            sheet = null; stack.push(PostRoute.Profile(it))
                        }
                    }
                }
            }
        }
        null -> {}
    }
}

private enum class SongSheet { NewDrawing, Share, Scenes, History }

@Composable
private fun ActionIcon(icon: ImageVector, label: String, onClick: () -> Unit) {
    IconButton(onClick) { Icon(icon, label, tint = MaterialTheme.colorScheme.primary) }
}

/** a version of the collab history; the row chooses it for the panel behind (only the name opens the profile) */
@Composable
private fun HistoryRow(model: AppModel, v: StudioVersion, first: Int, chosen: Boolean, choose: () -> Unit, openProfile: (String) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = choose).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Outlined.Check, null, Modifier.size(20.dp), tint = if (chosen) MaterialTheme.colorScheme.primary else androidx.compose.ui.graphics.Color.Transparent)
        Column(Modifier.padding(start = 10.dp)) {
            Text(v.title)
            Row {
                Text(v.author, Modifier.clickable { openProfile(v.owner) }, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                Text(stringResource(R.string.tracks_range, first, v.count.toInt()), style = MaterialTheme.typography.labelSmall)
            }
            Text(TimeFormat.absolute(v.createdAt, model.settings), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** a bottom sheet with a title and 完了 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SimpleSheet(title: String, close: () -> Unit, content: @Composable () -> Unit) {
    ModalBottomSheet(close) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            TextButton(close) { Text(stringResource(R.string.done)) }
        }
        content()
    }
}

/** posts `text` to the timeline or a joined channel (iOS share menu of songs) */
@Composable
fun ShareToSheet(model: AppModel, text: String, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var failed by remember { mutableStateOf(false) }
    val channels = remember { model.engine.joinedChannels() }
    val sent = stringResource(R.string.sent)
    fun post(channel: String?) = scope.launch {
        val ok = runCatching { model.read { e -> if (channel != null) e.postMessage(channel, text, null, null) else e.postNote(text, null, null) } }.isSuccess
        if (ok) { Toast.makeText(context, sent, Toast.LENGTH_SHORT).show(); close() } else failed = true
    }
    SimpleSheet(stringResource(R.string.share_song), close) {
        LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (failed) item(key = "failed") { Text(stringResource(R.string.send_failed), color = MaterialTheme.colorScheme.error) }
            item(key = "timeline") { TextButton({ post(null) }) { Text(stringResource(R.string.post_to_timeline)) } }
            if (channels.isNotEmpty()) item(key = "chat") { Text(stringResource(R.string.post_to_chat), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            items(channels.size, key = { channels[it].id }) { i -> TextButton({ post(channels[i].id) }) { Text(channels[i].name) } }
        }
    }
}
