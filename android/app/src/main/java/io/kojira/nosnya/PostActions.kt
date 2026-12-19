package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Reply
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.Repeat
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** 🔁: リポスト or 引用 (iOS RepostButton); green once reposted. */
@Composable
fun RepostButton(noteId: String, onQuote: () -> Unit) {
    val model = LocalAppModel.current
    var open by remember { mutableStateOf(false) }
    var done by remember(noteId) { mutableStateOf(false) }
    val dark = LocalDarkTheme.current
    Box {
        IconButton(onClick = { open = true }, enabled = model.canPost, modifier = Modifier.size(32.dp)) {
            Icon(Icons.Outlined.Repeat, stringResource(R.string.repost), Modifier.size(18.dp), tint = if (done) Theme.ok(dark) else MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.repost)) }, {
                open = false
                if (runCatching { model.engine.repost(noteId) }.isSuccess) done = true
            }, leadingIcon = { Icon(Icons.Outlined.Repeat, null) })
            DropdownMenuItem({ Text(stringResource(R.string.quote)) }, { open = false; onQuote() }, leadingIcon = { Icon(Icons.Outlined.FormatQuote, null) })
        }
    }
}

/**
 * The buttons under a note: reply, 🔁, ♡ / 😊, ⚡ (others' notes with a lightning address) and "…" (copy, mute on this device,
 * delete my own note) (iOS FeedRowView buttons and ModerationMenu). Notes without ⚡ keep its slot empty,
 * so "…" stays at the same place on every row.
 */
@Composable
fun NoteButtons(noteId: String, pubkey: String, author: String, text: String, reacted: Boolean, zappable: Boolean, settings: Settings, onReply: () -> Unit, onQuote: () -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.padding(top = 1.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
        IconButton(onClick = onReply, Modifier.size(32.dp)) { Icon(Icons.AutoMirrored.Outlined.Reply, stringResource(R.string.reply), Modifier.size(18.dp), tint = secondary) }
        RepostButton(noteId, onQuote)
        ReactionButtons(noteId, pubkey, reacted, settings)
        if (zappable) ZapButton(pubkey, noteId, author) else Spacer(Modifier.width(ZapButtonWidth))
        ModerationMenu(pubkey, author, noteId, text)
    }
}

/** A muted person's note folds to one line; tap shows it (iOS MutedFold). */
@Composable
fun MutedFold(muted: Boolean, inset: Dp = 0.dp, content: @Composable () -> Unit) {
    var shown by remember { mutableStateOf(false) }
    if (!muted || shown) {
        content()
        return
    }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().heightIn(min = 32.dp).clickable { shown = true }.padding(start = inset),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.VisibilityOff, null, Modifier.size(16.dp), tint = secondary)
        Spacer(Modifier.width(6.dp))
        Text(stringResource(R.string.muted), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = secondary)
        Icon(Icons.Outlined.Visibility, null, Modifier.size(16.dp), tint = secondary)
    }
}
