package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Size of a post's buttons, and the room between them (`reactionGap`: between ♡ and 😊). */
data class PostButtonSizes(val size: Dp, val gap: Dp, val reactionGap: Dp)

/** As in the lists. */
val LocalPostButtons = staticCompositionLocalOf { PostButtonSizes(32.dp, 14.dp, 8.dp) }

/**
 * The [count] buttons of an opened post: their centres are equally far apart, the first icon starts where
 * the text does and the last one ends where the text does; on wide screens they stay together (iOS PostButtonRow).
 * The areas to press reach into the gaps around the row.
 */
@Composable
fun EvenPostButtons(count: Int, content: @Composable () -> Unit) {
    val icon = 18.dp
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val pitch = ((maxWidth - icon) / (count - 1)).coerceIn(0.dp, 100.dp)
        val size = minOf(48.dp, pitch)
        Box(Modifier.layout { measurable, constraints ->
            val side = ((size - icon) / 2).roundToPx()
            val above = 8.dp.roundToPx()
            val row = measurable.measure(constraints.copy(minWidth = 0, maxWidth = constraints.maxWidth + 2 * side))
            layout(constraints.maxWidth, (row.height - 2 * above).coerceAtLeast(0)) { row.place(-side, -above) }
        }) {
            CompositionLocalProvider(LocalPostButtons provides PostButtonSizes(size, pitch - size, pitch - size), content = content)
        }
    }
}

/** 🔁: リポスト or 引用 (iOS RepostButton); green once reposted. */
@Composable
fun RepostButton(noteId: String, onQuote: () -> Unit) {
    val model = LocalAppModel.current
    var open by remember { mutableStateOf(false) }
    var done by remember(noteId) { mutableStateOf(false) }
    val dark = LocalDarkTheme.current
    Box {
        IconButton(onClick = { open = true }, enabled = model.canPost, modifier = Modifier.size(LocalPostButtons.current.size)) {
            Icon(Ph.Repeat, stringResource(R.string.repost), Modifier.size(18.dp), tint = if (done) Theme.ok(dark) else MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.repost)) }, {
                open = false
                if (runCatching { model.engine.repost(noteId) }.isSuccess) done = true
            }, leadingIcon = { Icon(Ph.Repeat, null) })
            DropdownMenuItem({ Text(stringResource(R.string.quote)) }, { open = false; onQuote() }, leadingIcon = { Icon(Ph.Quotes, null) })
        }
    }
}

/**
 * The buttons under a note: reply, 🔁, ♡ / 😊, ⚡ (others' notes with a lightning address) and "…" (copy, mute on this device,
 * delete my own note) (iOS FeedRowView buttons and ModerationMenu). In a list the icons are 28 dp
 * apart, as on iOS (18 dp icons in 32 dp buttons: 14 dp between the buttons).
 */
@Composable
fun NoteButtons(noteId: String, pubkey: String, author: String, text: String, reacted: Boolean, zappable: Boolean, settings: Settings, onReply: () -> Unit, onChooseRecipients: () -> Unit, onQuote: () -> Unit, showsZapTotal: Boolean = true) {
    Row(Modifier.padding(top = 1.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(LocalPostButtons.current.gap)) {
        ReplyButton(onReply, onChooseRecipients)
        RepostButton(noteId, onQuote)
        ReactionButtons(noteId, pubkey, reacted, settings)
        if (zappable) ZapButton(pubkey, noteId, author, showsZapTotal)
        ModerationMenu(pubkey, author, noteId, text)
    }
}
