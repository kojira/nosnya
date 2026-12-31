package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.SceneLink
import uniffi.nosnya_core.normalizeCreativeTags

/**
 * The composer (iOS StudioEditor): piano roll or the whole song, tracks, tempo, bars, scenes
 * and lyrics; saved as a draft on every change and when the app leaves the screen. While open
 * it is marked, so a song being written opens again if the system ends the app.
 */
@Composable
fun StudioEditor(model: AppModel, session: StudioSession, close: () -> Unit) {
    val s = remember(session) { StudioState(session.owner, session.draft) }
    val scope = rememberCoroutineScope()
    val protection = rememberProtectedChoice(model.settings)
    var showSettings by remember { mutableStateOf(false) }
    var showLyrics by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf(false) }
    var choosingScene by remember { mutableStateOf<Int?>(null) }
    val cannotPlay = stringResource(R.string.song_cannot_play)
    val saveFailed = stringResource(R.string.draft_save_failed)
    val published = stringResource(R.string.sent)
    val publishFailed = stringResource(R.string.publish_failed)
    LaunchedEffect(Unit) {
        withContext(Dispatchers.IO) { StudioDraft.markOpen(s.owner, s.draftId) }
        // adding lyrics to someone else's song opens the lyrics first
        if (session.lyricsFirst) { delay(300); showLyrics = true }
    }
    fun save() {
        val draft = s.draft()
        scope.launch(Dispatchers.IO) { runCatching { draft.save(s.owner) }.onFailure { s.message = String.format(saveFailed, it.message ?: "") } }
    }
    LaunchedEffect(s.score) { save() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        // leaving the app: save now, the system may end it while away
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) { s.stop(); save() } }
        lifecycle.addObserver(obs)
        onDispose { lifecycle.removeObserver(obs); s.stop(); StudioDraft.markOpen(s.owner, null) }
    }
    BackHandler(enabled = !s.sending) { close() }
    fun publish() {
        val wire = s.score.wire() ?: return
        if (s.sending || !s.canPublish(model.canPost)) return
        s.stop(); s.sending = true
        val song = s.score
        val protected = protection.on
        val scenes = song.scenes.map { SceneLink(it.art, it.bar.toUInt()) }
        scope.launch {
            runCatching {
                model.read { it.publishScoreWithScenes(s.owner, song.id, song.previous, wire, song.parent, scenes, normalizeCreativeTags(song.tagText), protected) }
            }.onSuccess { id ->
                s.undo = emptyList(); s.redo = emptyList(); s.edit { it.copy(previous = id) }; protection.reset(); s.message = published
            }.onFailure { s.message = publishFailed }
            s.sending = false
        }
    }
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.compose), { if (!s.sending) close() }) {
            if (s.sending) CircularProgressIndicator(Modifier.size(24.dp).padding(end = 8.dp))
            else TextButton({ confirm = true }, enabled = s.canPublish(model.canPost)) { Text(stringResource(R.string.publish)) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).padding(horizontal = 10.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f).heightIn(min = 32.dp).clickable { showSettings = true }, verticalAlignment = Alignment.CenterVertically) {
                    Text(s.score.title.ifEmpty { stringResource(R.string.song_title) }, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Icon(Ph.SlidersHorizontal, stringResource(R.string.settings), tint = MaterialTheme.colorScheme.primary)
                }
                IconButton({ s.stop(); showLyrics = true }) {
                    Icon(if (s.score.lyrics.isEmpty()) Ph.ChatCircle else Ph.ChatCenteredText, stringResource(R.string.lyrics))
                }
                SingleChoiceSegmentedButtonRow {
                    listOf(false to R.string.grid_normal, true to R.string.grid_triplets).forEachIndexed { i, (v, label) ->
                        // no check mark (as iOS): it left too little room for the Japanese label
                        SegmentedButton(s.triplets == v, { s.triplets = v }, SegmentedButtonDefaults.itemShape(i, 2), icon = {}) {
                            Text(stringResource(label), maxLines = 1, softWrap = false)
                        }
                    }
                }
            }
            StudioTransport(s, cannotPlay)
            StudioTrackControls(s, cannotPlay)
            StudioBarControls(s)
            SceneStrip(model, s.score.scenes, s.score.bars, s.bar, { s.following = false; s.show(it) }, { choosingScene = it }, s::moveScene, s::removeScene)
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (s.overview) {
                    SongOverview(s.score.tracks, s.track, s.hidden, s.score.bars, Modifier.fillMaxSize()) { tick, semi ->
                        // back to the roll around the tapped place
                        s.following = false
                        s.start = minOf((s.score.bars - 1) * StudioTime.BAR, maxOf(0, (tick - StudioTime.BAR / 2) / s.step * s.step))
                        s.lowest = (semi - PianoRollSpec.ROWS / 2).coerceIn(PianoRollSpec.lowestRange)
                        s.overview = false
                    }
                } else {
                    PianoRoll(s.step, s.score.tracks, s.track, s.hidden, s.score.bars, s.start, { s.following = false; s.start = it },
                        s.lowest, { s.lowest = it }, s::tap, s::stretch, Modifier.fillMaxSize())
                }
                StudioPlayhead(s)
            }
            Text(stringResource(when {
                s.overview -> R.string.roll_hint_overview
                s.track in s.hidden -> R.string.roll_hint_hidden
                s.locked -> R.string.roll_hint_locked
                else -> R.string.roll_hint
            }), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (!s.score.lyricsPublishable) Text(stringResource(R.string.lyrics_too_long), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error)
            s.message?.let { Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 2) }
            ProtectedChip(protection.on, enabled = !s.sending) { protection.on = false }
        }
    }
    if (showSettings) StudioSettingsSheet(s) { showSettings = false }
    if (showLyrics) LyricsEditor(s.score) { lines -> showLyrics = false; if (lines != s.score.lyrics) s.edit { it.copy(lyrics = lines) } }
    choosingScene?.let { bar -> ScenePicker(model, s.owner, { choosingScene = null }) { art -> choosingScene = null; s.setScene(art, bar) } }
    if (confirm) AlertDialog({ confirm = false }, title = { Text(stringResource(R.string.publish_confirm)) },
        confirmButton = { TextButton({ confirm = false; publish() }) { Text(stringResource(if (s.score.previous == null) R.string.publish else R.string.update_published)) } },
        dismissButton = { TextButton({ confirm = false }) { Text(stringResource(R.string.cancel)) } })
}

/**
 * The playing position as a thin line over the piano roll (or the whole song); the roll shows
 * the playing bar until the user picks a bar or scrolls.
 */
@Composable
private fun StudioPlayhead(s: StudioState) {
    val range = s.playing
    if (!s.isPlaying || range == null) return
    var tick by remember { mutableDoubleStateOf(s.playheadTick(range)) }
    var shownBar by remember { mutableIntStateOf(-1) }
    LaunchedEffect(range) { while (true) withFrameMillis { tick = s.playheadTick(range) } }
    val now = tick.toInt() / StudioTime.BAR
    LaunchedEffect(now) {
        // the player's position wraps at the end; only a loop goes back to its start
        if (shownBar != now) { shownBar = now; if (s.following && now < s.score.bars && (now > s.bar || (range.loops && now != s.bar))) s.show(now) }
    }
    val label = with(LocalDensity.current) { PianoRollSpec.labelWidth.toPx() }
    val color = MaterialTheme.colorScheme.primary
    Canvas(Modifier.fillMaxSize()) {
        if (s.overview) {
            drawRect(color, Offset((tick / (s.score.bars * StudioTime.BAR)).toFloat() * size.width - 1, 0f), Size(2f, size.height))
        } else if (tick >= s.start && tick < s.start + StudioTime.BAR) {
            val w = maxOf(1f, (size.width - label) / StudioTime.BAR)
            drawRect(color, Offset(label + ((tick - s.start) * w).toFloat() - 1, 0f), Size(2f, size.height))
        }
    }
}
