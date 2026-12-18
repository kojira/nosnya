package io.kojira.nosnya

import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeOff
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.Fullscreen
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView

/**
 * A video in a post (iOS InlineVideo): a black 16:9 frame with ▶; tap plays it
 * inline, muted at first; the corner buttons switch sound and go full screen.
 * The player exists only while the video plays on screen: scrolling the row away
 * (or leaving the screen) releases it.
 */
@Composable
fun InlineVideo(url: String) {
    val blur = LocalBlurImages.current
    var revealed by remember(url) { mutableStateOf(false) }
    var playing by remember(url) { mutableStateOf(false) }
    var muted by remember(url) { mutableStateOf(true) }
    var full by remember(url) { mutableStateOf(false) }
    var position by remember(url) { mutableStateOf(0L) }
    val play = stringResource(R.string.play_video)
    Box(
        Modifier.widthIn(max = 300.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp)).background(Color.Black)
            .blur(if (blur && !revealed) 24.dp else 0.dp)
            .clickable(enabled = !playing) { if (blur && !revealed) revealed = true else playing = true },
        contentAlignment = Alignment.Center,
    ) {
        if (playing && !full) {
            VideoPlayer(url, muted, position, Modifier.fillMaxSize()) { position = it }
            Icon(
                Icons.Filled.Fullscreen, stringResource(R.string.full_screen),
                Modifier.align(Alignment.TopEnd).padding(6.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f))
                    .clickable { full = true }.padding(5.dp).size(18.dp),
                tint = Color.White,
            )
            Row(
                Modifier.align(Alignment.BottomStart).padding(8.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.75f))
                    .clickable { muted = !muted }.padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(if (muted) Icons.AutoMirrored.Filled.VolumeOff else Icons.AutoMirrored.Filled.VolumeUp, null, Modifier.size(14.dp), tint = Color.White)
                Text(
                    stringResource(if (muted) R.string.sound_on else R.string.sound_playing), Modifier.padding(start = 4.dp),
                    color = Color.White, fontSize = 12.sp, fontWeight = FontWeight.Bold,
                )
            }
        } else {
            Icon(Icons.Filled.PlayCircle, play, Modifier.size(46.dp), tint = Color.White.copy(alpha = 0.9f))
        }
    }
    if (full) {
        Dialog(onDismissRequest = { full = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Box(Modifier.fillMaxSize().background(Color.Black)) {
                VideoPlayer(url, muted = false, position, Modifier.fillMaxSize(), controls = true) { position = it }
            }
        }
    }
}

/** An ExoPlayer for one URL, looping, released when it leaves the composition (keeps the position). */
@OptIn(UnstableApi::class)
@Composable
private fun VideoPlayer(url: String, muted: Boolean, start: Long, modifier: Modifier, controls: Boolean = false, onStop: (Long) -> Unit) {
    val context = LocalContext.current
    val player = remember(url) {
        ExoPlayer.Builder(context).build().apply {
            setMediaItem(MediaItem.fromUri(url))
            repeatMode = Player.REPEAT_MODE_ONE
            seekTo(start)
            prepare()
            playWhenReady = true
        }
    }
    player.volume = if (muted) 0f else 1f
    DisposableEffect(player) {
        onDispose {
            onStop(player.currentPosition)
            player.release()
        }
    }
    AndroidView(
        factory = { PlayerView(it).apply { useController = controls; this.player = player } },
        modifier = modifier,
        onRelease = { it.player = null },
    )
}
