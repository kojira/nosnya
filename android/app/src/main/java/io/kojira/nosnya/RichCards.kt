package io.kojira.nosnya

import uniffi.nosnya_core.LinkPreview
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil3.compose.AsyncImage
import coil3.compose.SubcomposeAsyncImage
import coil3.compose.SubcomposeAsyncImageContent
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import coil3.request.allowHardware
import coil3.asDrawable
import android.graphics.drawable.Animatable
import androidx.compose.ui.platform.LocalContext

/** The app model for shared parts deep in a list (iOS AppModel.shared). */
val LocalAppModel = compositionLocalOf<AppModel> { error("no AppModel") }

/** Blur inline images until tapped (adult channels). */
val LocalBlurImages = compositionLocalOf { false }

/** Thumbnail up to 240 dp; animated GIF / WebP play in place; tap opens it full screen (iOS InlineImage). */
@Composable
fun InlineImage(url: String) {
    val blur = LocalBlurImages.current
    var revealed by remember(url) { mutableStateOf(false) }
    var attempt by remember(url) { mutableIntStateOf(0) }
    var full by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val request = remember(url, attempt) {
        ImageRequest.Builder(context).data(url).memoryCacheKeyExtra("attempt", attempt.toString()).build()
    }
    SubcomposeAsyncImage(
        model = request,
        contentDescription = null,
        contentScale = ContentScale.Fit,
        modifier = Modifier.widthIn(max = 240.dp).heightIn(max = 240.dp),
    ) {
        val scope = this
        val state by painter.state.collectAsState()
        when (val st = state) {
            is AsyncImagePainter.State.Success -> Box(
                Modifier.clip(ThumbnailShape).clickable { if (blur && !revealed) revealed = true else full = true },
                contentAlignment = Alignment.Center,
            ) {
                scope.SubcomposeAsyncImageContent(Modifier.blur(if (blur && !revealed) 24.dp else 0.dp))
                if (blur && !revealed) Text(stringResource(R.string.tap_to_reveal), color = Color.White, fontWeight = FontWeight.Bold)
                if (st.result.image.asDrawable(context.resources) is Animatable) PlayBadge(Modifier.align(Alignment.BottomStart))
            }
            is AsyncImagePainter.State.Error -> Row(
                Modifier.clickable { attempt += 1 }.padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                // the file may have been uploaded a moment after the post
                Icon(Icons.Filled.Refresh, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(stringResource(R.string.image_failed), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            else -> Box(
                Modifier.size(200.dp, 140.dp).clip(ThumbnailShape).background(MaterialTheme.colorScheme.surfaceContainerHighest),
                contentAlignment = Alignment.Center,
            ) { CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) }
        }
    }
    if (full) {
        Dialog(onDismissRequest = { full = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Box(Modifier.fillMaxSize().background(Color.Black).clickable { full = false }, contentAlignment = Alignment.Center) {
                AsyncImage(model = url, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
            }
        }
    }
}

/** ▶ in the corner of a moving picture. */
@Composable
private fun PlayBadge(modifier: Modifier) {
    Box(modifier.padding(5.dp).size(16.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.5f)), contentAlignment = Alignment.Center) {
        Icon(Icons.Filled.PlayArrow, null, Modifier.size(10.dp), tint = Color.White)
    }
}

/** Open Graph card for a link (title, site, image); the core fetches and caches pages (iOS LinkCard). */
@Composable
fun LinkCard(url: String) {
    val model = LocalAppModel.current
    var preview by remember(url) { mutableStateOf<LinkPreview?>(null) }
    LaunchedEffect(url, model.tick) { model.read { it.linkPreview(url) }?.let { preview = it } }
    val card = preview ?: return
    val uri = LocalUriHandler.current
    card.post?.let { post -> XPostCard(post) { runCatching { uri.openUri(card.url) } }; return }
    Column(
        Modifier.widthIn(max = 300.dp).clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .border(0.5.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp))
            .clickable { runCatching { uri.openUri(card.url) } },
    ) {
        card.image?.let { img ->
            AsyncImage(model = img, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxWidth().height(130.dp))
        }
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(card.site, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            if (card.title.isNotEmpty()) Text(card.title, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Bold, maxLines = 2)
            if (card.description.isNotEmpty()) Text(card.description, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
        }
    }
}

/** card background used by quotes */
@Composable
fun Modifier.card(): Modifier = this
    .clip(RoundedCornerShape(12.dp))
    .background(MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.6f))
    .border(0.5.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp))
