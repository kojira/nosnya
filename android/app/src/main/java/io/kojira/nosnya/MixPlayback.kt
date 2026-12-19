package io.kojira.nosnya

import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Brush
import androidx.compose.material.icons.outlined.HideImage
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.SongScene
import uniffi.nosnya_core.StudioVersion
import uniffi.nosnya_core.auditionScore

private class LoadedScene(val bar: Int, val author: String, val pubkey: String, val drawing: Drawing?, val steps: Int)

/**
 * A song with its scene pictures (iOS MixPlayback). Audio starts only from a tap;
 * the pictures follow the audio clock (each scene draws in stroke order over its bars).
 */
@Composable
fun MixPlayback(model: AppModel, art: String?, song: String) =
    MixPlayback(model, art?.let { listOf(SongScene(it, 0u, true)) } ?: emptyList(), song)

@Composable
fun MixPlayback(model: AppModel, scenes: List<SongScene>, song: String) {
    val context = LocalContext.current
    val token = remember { java.util.UUID.randomUUID().toString() }
    val playing = SongPlayer.owner == token
    var loaded by remember { mutableStateOf(listOf<LoadedScene>()) }
    var music by remember { mutableStateOf<StudioVersion?>(null) }
    var version by remember { mutableStateOf(0uL) }
    var frames by remember { mutableStateOf(0uL) }
    var barFrames by remember { mutableDoubleStateOf(1.0) }
    var animated by remember { mutableStateOf(false) }
    var frame by remember { mutableDoubleStateOf(0.0) }
    LaunchedEffect(model.tick) { version = model.engine.creativeVersion() }
    LaunchedEffect(version, scenes, song) {
        val (m, l) = withContext(Dispatchers.IO) {
            val e = model.engine
            e.scoreHistory(song).lastOrNull() to scenes.map { s ->
                val row = if (s.available) e.pinnedDrawing(s.art) else null
                val d = row?.let { e.drawingMerged(it.address) }
                if (row == null || d == null) LoadedScene(s.bar.toInt(), "", "", null, 0)
                else LoadedScene(s.bar.toInt(), row.author, row.pubkey, d, DrawRender.steps(d))
            }
        }
        music = m
        loaded = l
        if (m == null && SongPlayer.owner == token) SongPlayer.stop()
    }
    // the audio clock, at most every frame while playing
    LaunchedEffect(playing) {
        frame = 0.0
        while (playing) withFrameMillis { frame = SongPlayer.progress(frames) * frames.toDouble() }
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP && SongPlayer.owner == token) SongPlayer.stop() }
        lifecycle.addObserver(obs)
        onDispose { lifecycle.removeObserver(obs); if (SongPlayer.owner == token) SongPlayer.stop() }
    }
    fun sceneIndex(): Int {
        if (!playing) return 0
        val bar = (frame / barFrames).toInt()
        return loaded.indexOfLast { it.bar <= bar }.coerceAtLeast(0)
    }
    fun sceneProgress(i: Int): Double {
        val start = loaded[i].bar * barFrames
        val end = if (i + 1 < loaded.size) loaded[i + 1].bar * barFrames else frames.toDouble()
        if (end <= start) return 1.0
        return min(1.0, max(0.0, (frame - start) / (end - start)))
    }
    val cannotPlay = stringResource(R.string.song_cannot_play)
    fun play(item: StudioVersion, animate: Boolean) {
        if (playing && animated == animate) { SongPlayer.stop(); return }
        val audio = auditionScore(item.score)
        if (audio == null) { Toast.makeText(context, String.format(cannotPlay, ""), Toast.LENGTH_SHORT).show(); return }
        val bpm = runCatching { JSONObject(item.score).optDouble("bpm", 120.0) }.getOrDefault(120.0)
        animated = animate
        frames = audio.frameCount()
        barFrames = 4 * 60 / bpm * 44100
        runCatching { SongPlayer.play(audio, token) }.onFailure { Toast.makeText(context, String.format(cannotPlay, it.message ?: ""), Toast.LENGTH_SHORT).show() }
    }
    val m = music
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (loaded.isNotEmpty() && m != null) {
            val index = sceneIndex()
            Crossfade(index, Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(12.dp)).background(Color.White), animationSpec = tween(300), label = "scene") { i ->
                val s = loaded.getOrNull(i)
                val d = s?.drawing
                if (d == null) Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceContainerHigh), contentAlignment = Alignment.Center) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.HideImage, null, Modifier.size(16.dp))
                        Text(stringResource(R.string.drawing_not_found), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                } else {
                    val p = if (playing && animated && i == index) sceneProgress(i) else 1.0
                    DrawingFrame(d, p * s.steps)
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                loaded.getOrNull(index)?.takeIf { it.drawing != null }?.let { s ->
                    Icon(Icons.Outlined.Brush, null, Modifier.size(14.dp))
                    AuthorLine(s.author, s.pubkey, null) { }
                }
                Box(Modifier.weight(1f))
                if (loaded.size > 1) Text(stringResource(R.string.scene_n_of, index + 1, loaded.size), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (m != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (loaded.any { it.drawing != null }) OutlinedButton({ play(m, true) }) {
                Text(stringResource(if (playing && animated) R.string.stop_playing else R.string.play_with_drawing), maxLines = 1)
            }
            OutlinedButton({ play(m, false) }) { Text(stringResource(if (playing && !animated) R.string.stop_playing else R.string.play_song), maxLines = 1) }
            Icon(Icons.Outlined.MusicNote, null, Modifier.size(14.dp))
            Text(m.author, style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}

/** small finished picture of a pinned drawing version, for the composer's scene strip (iOS SceneThumb) */
@Composable
fun SceneThumb(model: AppModel, id: String, modifier: Modifier = Modifier) {
    var img by remember(id) { mutableStateOf<Bitmap?>(null) }
    var missing by remember(id) { mutableStateOf(false) }
    LaunchedEffect(id) {
        img = withContext(Dispatchers.IO) {
            val row = model.engine.pinnedDrawing(id) ?: return@withContext null
            model.engine.drawingMerged(row.address)?.let { DrawRender.bitmap(it, 160f, pixelSharp = true) }
        }
        missing = img == null
    }
    Box(modifier.background(Color.White), contentAlignment = Alignment.Center) {
        img?.let { ThumbBox(it) }
        if (missing) Icon(Icons.Outlined.HideImage, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
