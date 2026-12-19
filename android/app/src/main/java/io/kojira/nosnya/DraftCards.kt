package io.kojira.nosnya

import android.graphics.Bitmap
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Long press (or the accessibility action) offers the one destructive choice, like the iOS context menu. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun DraftBox(deleteLabel: String, open: () -> Unit, delete: () -> Unit, content: @Composable () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        Column(
            Modifier.fillMaxWidth().combinedClickable(onClick = open, onLongClick = { menu = true })
                .semantics { customActions = listOf(CustomAccessibilityAction(deleteLabel) { delete(); true }) },
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) { content() }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem({ Text(deleteLabel, color = MaterialTheme.colorScheme.error) }, { menu = false; delete() })
        }
    }
}

/** A drawing draft: its picture and "draft", a check once posted (iOS DraftThumb). */
@Composable
fun DraftCard(id: String, open: () -> Unit, delete: () -> Unit) {
    var img by remember(id) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(id) { img = withContext(Dispatchers.Default) { DrawDrafts.load(id)?.let { DrawRender.bitmap(it, 360f) } } }
    DraftBox(stringResource(R.string.delete_draft_drawing), open, delete) {
        ThumbBox(img)
        DraftLabel(if (DrawDrafts.isPosted(id)) Icons.Filled.CheckCircle else Icons.Outlined.Edit)
    }
}

/** A song draft: a tinted square with its title (iOS SongDraftThumb). */
@Composable
fun SongDraftCard(title: String, open: () -> Unit, delete: () -> Unit) {
    val accent = MaterialTheme.colorScheme.primary
    DraftBox(stringResource(R.string.delete), open, delete) {
        Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(12.dp)).background(accent.copy(alpha = 0.18f)), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(10.dp)) {
                Icon(Icons.Outlined.MusicNote, null, Modifier.size(48.dp), tint = accent)
                Text(title.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.titleMedium, maxLines = 2, textAlign = TextAlign.Center)
            }
        }
        DraftLabel(Icons.Outlined.MusicNote)
    }
}
