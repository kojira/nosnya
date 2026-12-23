package io.kojira.nosnya

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlin.math.abs

@Composable
fun ImageGallery(urls: List<String>, start: Int, onClose: () -> Unit) = ImageGallery(urls.map { MediaItem(it, video = false) }, start, onClose)

/**
 * Full-screen viewer for a post's images and videos (iOS ImageGallery): swipe sideways
 * between them, pinch or double-tap to zoom and pan while zoomed, swipe up or
 * down to close, single tap toggles the counter and ×.
 */
@JvmName("MediaGallery")
@Composable
fun ImageGallery(media: List<MediaItem>, start: Int, onClose: () -> Unit) {
    val pager = rememberPagerState(initialPage = start.coerceIn(0, (media.size - 1).coerceAtLeast(0))) { media.size }
    var chrome by remember { mutableStateOf(true) }
    var drag by remember { mutableFloatStateOf(0f) }
    var zoomed by remember { mutableStateOf(false) }
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val fade = (1f - abs(drag) / 1200f).coerceIn(0.3f, 1f)
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = fade))) {
            HorizontalPager(
                pager, Modifier.fillMaxSize().graphicsLayer { translationY = drag }
                    .pointerInput(zoomed) {
                        if (zoomed) return@pointerInput
                        detectVerticalDragGestures(
                            onDragEnd = { if (abs(drag) > 220f) onClose() else drag = 0f },
                            onDragCancel = { drag = 0f },
                        ) { _, dy -> drag += dy }
                    },
                userScrollEnabled = !zoomed,
                key = { it },
            ) { i ->
                if (media[i].video) {
                    // only the page being looked at plays
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        if (pager.settledPage == i) VideoPlayer(media[i].url, muted = false, 0L, Modifier.fillMaxSize(), controls = true) {}
                    }
                } else ZoomableImage(media[i].url, shown = pager.settledPage == i, onZoomed = { if (pager.currentPage == i) zoomed = it }, onTap = { chrome = !chrome })
            }
            AnimatedVisibility(chrome && drag == 0f, Modifier.safeDrawingPadding(), enter = fadeIn(), exit = fadeOut()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (media.size > 1) {
                        Text(
                            "${pager.currentPage + 1} / ${media.size}", color = Color.White, fontWeight = FontWeight.Bold,
                            style = MaterialTheme.typography.titleSmall,
                            modifier = Modifier.background(Color.White.copy(alpha = 0.18f), CircleShape).padding(horizontal = 12.dp, vertical = 6.dp),
                        )
                    }
                    Spacer(Modifier.weight(1f))
                    IconButton(onClick = onClose, Modifier.size(40.dp).background(Color.White.copy(alpha = 0.18f), CircleShape)) {
                        Icon(Ph.X, stringResource(R.string.close), tint = Color.White)
                    }
                }
            }
        }
    }
}

/** One page: pinch / double-tap zoom (1×–5×), pan while zoomed; at 1× sideways swipes go to the pager. */
@Composable
private fun ZoomableImage(url: String, shown: Boolean, onZoomed: (Boolean) -> Unit, onTap: () -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    fun set(s: Float, o: Offset) {
        scale = s.coerceIn(1f, 5f)
        offset = if (scale == 1f) Offset.Zero else o
        onZoomed(scale > 1f)
    }
    Box(
        Modifier.fillMaxSize()
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { onTap() },
                    onDoubleTap = { p -> if (scale > 1f) set(1f, Offset.Zero) else set(2.5f, (Offset(size.width / 2f, size.height / 2f) - p) * 1.5f) },
                )
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        val zoom = event.calculateZoom()
                        val pan = event.calculatePan()
                        // two fingers, or one finger while zoomed: this page handles it
                        if (event.changes.size > 1 || scale > 1f) {
                            set(scale * zoom, offset + pan)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        OpenedImage(url, shown, Modifier.fillMaxSize().graphicsLayer { scaleX = scale; scaleY = scale; translationX = offset.x; translationY = offset.y })
    }
}
