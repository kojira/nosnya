package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import coil3.size.Precision
import coil3.size.Scale

/** One picture or video of a post. */
data class MediaItem(val url: String, val video: Boolean)

/** up to this many are shown one below the other, in their own shape */
const val GRID_ABOVE = 4

/**
 * Many pictures and videos of one post: squares in as many columns as fit the width
 * ([MediaGridLayout], iOS MediaGrid); the last one counts those not shown. Its height is
 * known before anything loads. Tap opens full screen, swiping through all.
 */
@Composable
fun MediaGrid(media: List<MediaItem>) {
    val blur = LocalBlurImages.current
    var revealed by remember(media) { mutableStateOf(false) }
    var opened by remember(media) { mutableStateOf<Int?>(null) }
    val hidden = blur && !revealed
    // the width is known while measuring, so the first frame already has the right columns
    BoxWithConstraints {
        val density = LocalDensity.current
        val layout = MediaGridLayout.of(constraints.maxWidth, density.density, media.size)
        val side = with(density) { layout.side.toDp() }
        val gap = with(density) { layout.gap.toDp() }
        val pictureSide = MediaGridLayout.pictureSide(layout.side, density.density)
        Column(verticalArrangement = Arrangement.spacedBy(gap)) {
            for (row in 0 until layout.shown step layout.columns) {
                Row(horizontalArrangement = Arrangement.spacedBy(gap)) {
                    for (i in row until minOf(row + layout.columns, layout.shown)) {
                        val more = if (i == layout.shown - 1) media.size - layout.shown else 0
                        MediaTile(media[i], "${i + 1} / ${media.size}", side, pictureSide, hidden, more) {
                            if (hidden) revealed = true else opened = i
                        }
                    }
                }
            }
        }
    }
    opened?.let { ImageGallery(media, it) { opened = null } }
}

/** One square: a still picture, cut to fill it, read at `pictureSide` pixels. `more`: how many are not shown after it. */
@Composable
private fun MediaTile(item: MediaItem, place: String, side: Dp, pictureSide: Int, hidden: Boolean, more: Int, onClick: () -> Unit) {
    var attempt by remember(item) { mutableIntStateOf(0) }
    var state by remember(item) { mutableStateOf<AsyncImagePainter.State?>(null) }
    val failed = state is AsyncImagePainter.State.Error
    val label = if (item.video) stringResource(R.string.video_place, place) else stringResource(R.string.image_place, place)
    val failedLabel = stringResource(R.string.image_failed)
    Box(
        Modifier.size(side).clip(ThumbnailShape).background(if (item.video) Color.Black else MaterialTheme.colorScheme.surfaceContainerHighest)
            // the file may have been uploaded a moment after the post
            .clickable(role = Role.Button) { if (failed && !hidden) attempt += 1 else onClick() }
            .semantics(mergeDescendants = true) { contentDescription = if (failed) "$label, $failedLabel" else label },
        contentAlignment = Alignment.Center,
    ) {
        if (!item.video) {
            val context = LocalContext.current
            val request = remember(item.url, pictureSide) {
                ImageRequest.Builder(context).data(item.url).size(pictureSide).scale(Scale.FILL).precision(Precision.INEXACT).build()
            }
            key(attempt) {
                AsyncImage(
                    request, null, Modifier.fillMaxSize().concealed(hidden), contentScale = ContentScale.Crop,
                    onState = { state = it },
                )
            }
        }
        when {
            hidden -> Icon(Ph.EyeSlash, null, Modifier.size(26.dp), tint = Color.White)
            more > 0 -> Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)), contentAlignment = Alignment.Center) {
                Text("+$more", color = Color.White, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleLarge)
            }
            item.video -> Icon(Ph.PlayCircleFill, null, Modifier.size(38.dp), tint = Color.White.copy(alpha = 0.9f))
            failed -> Icon(Ph.ArrowClockwise, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            state !is AsyncImagePainter.State.Success -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        }
    }
}
