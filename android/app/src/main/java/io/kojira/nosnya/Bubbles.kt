package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.Message42

/** Bubble background: mine in the accent purple, others in the grey of iOS secondarySystemBackground. */
@Composable
private fun bubbleColor(outgoing: Boolean): Color = if (outgoing) Theme.mine else MaterialTheme.colorScheme.surfaceContainerHigh

/**
 * The bubble frame shared by chat and the timeline (iOS bubble): others on the left with
 * a 30dp icon, mine on the right; at least 50dp / 40dp stays free on the far side, where
 * `protectedMark` goes when no time is shown.
 */
@Composable
private fun BubbleFrame(
    outgoing: Boolean, pubkey: String, author: String, picture: String?, showAvatar: Boolean,
    modifier: Modifier = Modifier, protectedMark: Boolean = false, onLongPress: (() -> Unit)? = null, content: @Composable () -> Unit,
) {
    val actions = LocalRichTextActions.current
    val maxWidth = LocalConfiguration.current.screenWidthDp.dp - if (outgoing) 74.dp else 102.dp
    Row(
        modifier.fillMaxWidth().padding(horizontal = 12.dp),
        horizontalArrangement = if (outgoing) Arrangement.End else Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        if (!outgoing) {
            if (showAvatar) Box(Modifier.opensProfile(author, onLongPress) { actions.openProfile(pubkey) }) { Avatar(picture, pubkey, author, 30.dp, LocalDarkTheme.current) }
            else Spacer(Modifier.size(30.dp, 1.dp))
        }
        if (outgoing) ProtectedMark(protectedMark, Modifier.padding(end = 8.dp))
        Column(
            Modifier.widthIn(max = maxWidth).background(bubbleColor(outgoing), RoundedCornerShape(18.dp)).padding(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) { content() }
        if (!outgoing) ProtectedMark(protectedMark)
    }
}

/** A chat message as a bubble (iOS MessageRow.bubble). */
@Composable
fun MessageBubble(m: Message42, showHeader: Boolean, settings: Settings, modifier: Modifier = Modifier, onLongPress: (() -> Unit)? = null) {
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(modifier.fillMaxWidth(), horizontalAlignment = if (m.mine) Alignment.End else Alignment.Start, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        BubbleFrame(m.mine, m.pubkey, m.author, m.picture, showHeader, protectedMark = m.protected && !showHeader, onLongPress = onLongPress) {
            if (showHeader && !m.mine) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(m.author, fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Theme.colorFor(m.pubkey, dark), maxLines = 1, modifier = Modifier.weight(1f, fill = false))
                    ProtectedMark(m.protected)
                    Text(TimeFormat.string(m.createdAt, settings), fontSize = 11.sp, color = secondary)
                    if (settings.showVia) m.client?.let { Text("via $it", fontSize = 10.sp, color = secondary.copy(alpha = 0.7f), maxLines = 1) }
                }
            }
            MessageBody(m, settings, outgoing = m.mine)
        }
        if (m.mine && showHeader) {
            val via = if (settings.showVia) m.client?.let { "  via $it" }.orEmpty() else ""
            Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                ProtectedMark(m.protected)
                Text(TimeFormat.string(m.createdAt, settings) + via, fontSize = 10.sp, color = secondary.copy(alpha = 0.7f))
            }
        }
        ReactionRow(m.reactions, m.id, m.pubkey, Modifier.padding(start = if (m.mine) 0.dp else 50.dp, end = 12.dp), trailing = m.mine)
    }
}

/** A timeline note or repost as a bubble (iOS FeedRowView.bubble); mine (or a repost of mine) on the right. */
@Composable
fun FeedBubble(r: FeedRow, settings: Settings, onReply: (NoteRef) -> Unit, onChooseRecipients: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val o = r.reposted
    val ref = r.noteRef()
    val outgoing = if (o == null) r.mine else ref.pubkey == model.engine.myPubkey()
    val inset = if (outgoing) 0.dp else 50.dp
    Column(Modifier.fillMaxWidth(), horizontalAlignment = if (outgoing) Alignment.End else Alignment.Start, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (o != null) {
            Row(Modifier.clickable { actions.openProfile(r.pubkey) }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Ph.Repeat, null, Modifier.size(13.dp), tint = secondary)
                Text(stringResource(R.string.reposted_by, r.author), Modifier.padding(start = 4.dp), fontSize = 12.sp, color = secondary, maxLines = 1)
            }
        }
        Column(Modifier.fillMaxWidth(), horizontalAlignment = if (outgoing) Alignment.End else Alignment.Start, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            BubbleFrame(outgoing, ref.pubkey, ref.author, if (o == null) r.picture else o.picture, showAvatar = true) {
                if (!outgoing) {
                    Text(ref.author, Modifier.clickable { actions.openProfile(ref.pubkey) }, fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Theme.colorFor(ref.pubkey, dark), maxLines = 1)
                }
                (if (o == null) r.targetContent else o.replyToContent)?.takeIf { it.isNotEmpty() }?.let { ReplyPreviewBar(it, settings, outgoing, 3) }
                ContentWarningCover(ref.id, if (o == null) r.contentWarning else o.contentWarning, settings, onAccent = outgoing) {
                    val fg = if (outgoing) Color.White else MaterialTheme.colorScheme.onSurface
                    RichContent(o?.segments ?: r.segments, settings.bodySize, fg, if (outgoing) Color.White else MaterialTheme.colorScheme.primary, settings = settings, foldId = ref.id)
                }
                if (o == null && r.kind == 1068u) PollCard(r.id, settings, Modifier.widthIn(min = 200.dp))
            }
            val client = if (o == null) r.client else o.client
            val via = if (settings.showVia) client?.let { "  via $it" }.orEmpty() else ""
            Row(Modifier.padding(start = inset + 12.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                ProtectedMark(o?.protected ?: r.protected)
                Row {
                    Text(TimeFormat.string(o?.createdAt ?: r.createdAt, settings) + via, Modifier.alignByBaseline(), fontSize = 11.sp, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    statusOf(r.status, r.statusSegments, r.statusSong, ref.pubkey)?.let { StatusLine(it, Modifier.weight(1f, fill = false).alignByBaseline(), lead = "  ", above = 3.dp) }
                }
            }
            if (settings.feedReactions) ReactionRow(r.reactions, ref.id, ref.pubkey, Modifier.padding(start = inset, end = 12.dp), trailing = outgoing)
            Box(Modifier.padding(start = inset, end = 12.dp)) {
                NoteButtons(ref.id, ref.pubkey, ref.author, ref.text, r.reactions.any { it.mine }, !outgoing && (o?.zappable ?: r.zappable), settings, { onReply(ref) }, { onChooseRecipients(ref) }, { onQuote(ref) })
            }
        }
    }
}
