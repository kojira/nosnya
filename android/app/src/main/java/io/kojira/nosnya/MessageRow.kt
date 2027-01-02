package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.Message42

/**
 * One message in the post style (the iOS default): icon, name, time, via, the body,
 * reactions and the action buttons. Long press opens reply / choose whom to notify / react / quote / copy.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun MessageRow(m: Message42, showHeader: Boolean, settings: Settings, onReply: () -> Unit, onChooseRecipients: () -> Unit, onQuote: () -> Unit, modifier: Modifier = Modifier) {
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val actions = LocalRichTextActions.current
    var menu by remember { mutableStateOf(false) }
    Box(modifier) {
        if (settings.chatBubbles) {
            MessageBubble(m, showHeader, settings, Modifier.combinedClickable(onClick = {}, onLongClick = { menu = true }), onLongPress = { menu = true })
            MessageMenu(m, menu, settings, { menu = false }, onReply, onChooseRecipients, onQuote)
            return@Box
        }
        Row(Modifier.fillMaxWidth().combinedClickable(onClick = {}, onLongClick = { menu = true }).padding(horizontal = 12.dp)) {
            if (showHeader) {
                Box(Modifier.opensProfile(m.author, onLongClick = { menu = true }) { actions.openProfile(m.pubkey) }) { Avatar(m.picture, m.pubkey, m.author, 40.dp, dark) }
            } else {
                Spacer(Modifier.width(40.dp))
            }
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (showHeader) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(m.author, fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, color = Theme.colorFor(m.pubkey, dark), maxLines = 1, modifier = Modifier.weight(1f, fill = false))
                        Spacer(Modifier.weight(1f).width(4.dp))
                        ProtectedMark(m.protected, Modifier.padding(end = 4.dp))
                        Text(TimeFormat.string(m.createdAt, settings), fontSize = 12.sp, color = secondary)
                    }
                    if (settings.showVia) m.client?.let { Text("via $it", fontSize = 11.sp, color = secondary.copy(alpha = 0.7f), maxLines = 1) }
                }
                MessageBody(m, settings)
                ReactionRow(m.reactions, m.id, m.pubkey)
                Row(Modifier.padding(top = 1.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                    ReplyButton(onReply, onChooseRecipients)
                    RepostButton(m.id, onQuote)
                    ReactionButtons(m.id, m.pubkey, m.reactions.any { it.mine }, settings)
                    if (!m.mine && m.zappable) ZapButton(m.pubkey, m.id, m.author)
                    if (!showHeader) {
                        Spacer(Modifier.weight(1f))
                        Box {
                            Text(TimeFormat.string(m.createdAt, settings), fontSize = 11.sp, color = secondary.copy(alpha = 0.7f), maxLines = 1)
                            // takes no width: this row is full
                            ProtectedMark(m.protected, Modifier.align(Alignment.CenterStart).offset(x = (-15).dp))
                        }
                    }
                }
            }
        }
        MessageMenu(m, menu, settings, { menu = false }, onReply, onChooseRecipients, onQuote)
    }
}

/** Long press on a message: reply, react, quote, copy, who reacted, broadcast, bookmark, delete or mute / report (iOS MessageRow context menu). */
@Composable
private fun MessageMenu(m: Message42, open: Boolean, settings: Settings, close: () -> Unit, onReply: () -> Unit, onChooseRecipients: () -> Unit, onQuote: () -> Unit) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    var confirmDelete by remember { mutableStateOf(false) }
    var showReactors by remember { mutableStateOf(false) }
    if (confirmDelete) DeleteConfirm({ confirmDelete = false }) { deletePost(context, model, m.id) }
    if (showReactors) ReactorsSheet(m.id, null) { showReactors = false }
    DropdownMenu(open, close) {
        DropdownMenuItem({ Text(stringResource(R.string.reply)) }, { close(); onReply() }, leadingIcon = { Icon(Ph.ArrowBendUpLeft, null) })
        DropdownMenuItem({ Text(stringResource(R.string.choose_recipients)) }, { close(); onChooseRecipients() }, leadingIcon = { Icon(Ph.Users, null) })
        if (model.canPost) {
            DropdownMenuItem({ Text(stringResource(R.string.react_default, settings.defaultReactionLabel)) }, {
                close()
                runCatching { model.engine.reactWith(m.id, m.pubkey, settings.defaultReaction, settings.defaultReactionUrl.ifEmpty { null }) }
            }, leadingIcon = { Icon(Ph.Heart, null) })
            DropdownMenuItem({ Text(stringResource(R.string.pick_reaction)) }, { close(); model.reactionTarget = ReactionTarget(m.id, m.pubkey) }, leadingIcon = { Icon(Ph.Smiley, null) })
            DropdownMenuItem({ Text(stringResource(R.string.quote)) }, { close(); onQuote() }, leadingIcon = { Icon(Ph.Quotes, null) })
        }
        DropdownMenuItem({ Text(stringResource(R.string.copy)) }, { close(); copyText(context, m.content) }, leadingIcon = { Icon(Ph.Copy, null) })
        DropdownMenuItem({ Text(stringResource(R.string.reactors_title)) }, { close(); showReactors = true }, leadingIcon = { Icon(Ph.Users, null) })
        if (model.engine.canBroadcast(m.id)) {
            DropdownMenuItem({ Text(stringResource(R.string.broadcast)) }, { close(); broadcastPost(context, model, m.id) }, leadingIcon = { Icon(Ph.Broadcast, null) })
        }
        BookmarkMenuItem(m.id, close)
        if (m.mine) {
            DropdownMenuItem({ Text(stringResource(R.string.delete_message), color = MaterialTheme.colorScheme.error) }, { close(); confirmDelete = true },
                leadingIcon = { Icon(Ph.Trash, null, tint = MaterialTheme.colorScheme.error) })
        } else {
            DropdownMenuItem({ Text(stringResource(R.string.mute_on_device, m.author)) }, { close(); runCatching { model.engine.setMutedLocal(m.pubkey, true) } },
                leadingIcon = { Icon(Ph.SpeakerSlash, null) })
            DropdownMenuItem({ Text(stringResource(R.string.report), color = MaterialTheme.colorScheme.error) }, { close(); model.reportTarget = ReportTarget(m.pubkey, m.author, m.id) },
                leadingIcon = { Icon(Ph.WarningOctagon, null, tint = MaterialTheme.colorScheme.error) })
        }
    }
}

/** Reply preview with an accent bar, then the body behind its content warning. */
@Composable
fun MessageBody(m: Message42, settings: Settings, outgoing: Boolean = false) {
    m.replyPreview?.let { ReplyPreviewBar(it, settings, outgoing, 2) }
    ContentWarningCover(m.id, m.contentWarning, settings, onAccent = outgoing) {
        RichContent(m.segments, settings.bodySize, if (outgoing) Color.White else MaterialTheme.colorScheme.onSurface, if (outgoing) Color.White else MaterialTheme.colorScheme.primary, settings = settings, foldId = m.id)
    }
}

/** The quoted reply target with a bar at its left (white on my own bubbles). */
@Composable
fun ReplyPreviewBar(preview: String, settings: Settings, outgoing: Boolean, lines: Int) {
    Row(Modifier.height(IntrinsicSize.Min).padding(vertical = 2.dp)) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(if (outgoing) Color.White.copy(alpha = 0.7f) else MaterialTheme.colorScheme.primary))
        Text(
            preview, Modifier.padding(start = 6.dp), fontSize = (settings.bodySize - 3).sp, maxLines = lines,
            color = if (outgoing) Color.White.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
