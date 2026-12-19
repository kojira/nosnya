package io.kojira.nosnya

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

/** The photo button of a composer: the system photo picker for photos and videos, up to 4 in all (iOS AttachButton). */
@Composable
fun AttachButton(model: AppModel, tray: AttachmentTray) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val couldNotLoad = stringResource(R.string.could_not_load)
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(AttachmentTray.MAX)) { uris: List<Uri> ->
        if (uris.isNotEmpty()) scope.launch { tray.add(uris, context, couldNotLoad) }
    }
    val enabled = model.canPost && tray.items.size < AttachmentTray.MAX && !tray.sending
    Box(
        Modifier.size(38.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = stringResource(R.string.attach_photo)) {
                pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            },
        contentAlignment = Alignment.Center,
    ) {
        val tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = if (enabled) 1f else 0.4f)
        Icon(Icons.Outlined.Image, stringResource(R.string.attach_photo), Modifier.size(20.dp), tint = tint)
    }
}

/** Thumbnails above the text field; × removes one (iOS AttachmentStrip). */
@Composable
fun AttachmentStrip(tray: AttachmentTray) {
    if (tray.items.isEmpty()) return
    Column(Modifier.padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            tray.items.forEach { a -> AttachmentThumb(a, enabled = !tray.sending) { tray.remove(a) } }
        }
        tray.uploadError?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error) }
    }
}

@Composable
private fun AttachmentThumb(a: Attachment, enabled: Boolean, onRemove: () -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    Box {
        Box(Modifier.size(84.dp).clip(shape).background(MaterialTheme.colorScheme.surfaceContainerHighest), contentAlignment = Alignment.Center) {
            val p = a.preview
            if (p != null) {
                Image(p.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            } else if (a.error == null) {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
            }
            when {
                a.busy -> Column(
                    Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.45f)),
                    verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CircularProgressIndicator(Modifier.size(20.dp), color = Color.White, strokeWidth = 2.dp)
                    a.status?.let { Text(it, fontSize = 9.sp, fontWeight = FontWeight.Bold, color = Color.White) }
                }
                a.error != null -> Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                    Icon(Icons.Filled.Warning, a.error, tint = Color(0xFFFFCC00))
                }
                a.isVideo -> VideoLength(a.seconds, Modifier.align(Alignment.BottomStart))
            }
        }
        if (enabled) {
            Icon(
                Icons.Filled.Cancel, stringResource(R.string.remove_photo),
                Modifier.align(Alignment.TopEnd).offset(6.dp, (-6).dp).size(22.dp).clip(CircleShape).background(Color.White).clickable(onClick = onRemove),
                tint = Color.Black.copy(alpha = 0.7f),
            )
        }
    }
}

/** ▶ and the length in the corner of a video thumbnail. */
@Composable
private fun VideoLength(seconds: Double, modifier: Modifier) {
    val s = seconds.toInt()
    Row(
        modifier.padding(4.dp).background(Color.Black.copy(alpha = 0.6f), CircleShape).padding(horizontal = 5.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Filled.PlayArrow, null, Modifier.size(11.dp), tint = Color.White)
        if (s > 0) Text("%d:%02d".format(s / 60, s % 60), fontSize = 10.sp, fontWeight = FontWeight.Bold, color = Color.White)
    }
}
