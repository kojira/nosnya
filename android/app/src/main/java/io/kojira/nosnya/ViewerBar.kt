package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** Over the top of every full-screen viewer: `start`, then the buttons to save `item` and to close. */
@Composable
fun ViewerBar(item: MediaItem?, onClose: () -> Unit, modifier: Modifier = Modifier, onOpenPost: (() -> Unit)? = null, start: @Composable () -> Unit = {}) {
    Row(
        modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        start()
        Spacer(Modifier.weight(1f))
        if (onOpenPost != null) IconButton(onClick = onOpenPost, Modifier.viewerButton()) { Icon(Ph.ChatCenteredText, stringResource(R.string.open_the_post), tint = Color.White) }
        if (item != null) SaveButton(item)
        IconButton(onClick = onClose, Modifier.viewerButton()) { Icon(Ph.X, stringResource(R.string.close), tint = Color.White) }
    }
}

/** Saves one picture or video to the photo library; turns into its progress, then a check mark for a moment. */
@Composable
private fun SaveButton(item: MediaItem) {
    val context = LocalContext.current
    val state = MediaSaver.state(item.url)
    val failed = stringResource(R.string.save_failed)
    val label = stringResource(
        when (state) {
            null -> R.string.save
            is SaveState.Saving -> R.string.saving
            SaveState.Done -> R.string.saved
        },
    )
    IconButton(
        onClick = { MediaSaver.save(context, item, failed) },
        Modifier.viewerButton().semantics {
            contentDescription = label
            // TalkBack says that it is being saved, and that it was
            if (state != null) liveRegion = LiveRegionMode.Polite
        },
    ) {
        when (state) {
            null -> Icon(Ph.DownloadSimple, null, tint = Color.White)
            is SaveState.Saving -> {
                // the label is enough: not every percent is spoken
                val ring = Modifier.size(22.dp).clearAndSetSemantics {}
                val progress = state.progress
                if (progress == null) CircularProgressIndicator(ring, color = Color.White, strokeWidth = 2.5.dp)
                else CircularProgressIndicator({ progress }, ring, color = Color.White, strokeWidth = 2.5.dp, trackColor = Color.White.copy(alpha = 0.3f))
            }
            SaveState.Done -> Icon(Ph.Check, null, tint = Color.White)
        }
    }
}

/** A round button that also stands out on a bright picture; on black the dark layer is not seen. */
private fun Modifier.viewerButton(): Modifier =
    size(40.dp).background(Color.Black.copy(alpha = 0.55f), CircleShape).background(Color.White.copy(alpha = 0.18f), CircleShape)
