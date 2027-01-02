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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.RepostedNote
import uniffi.nosnya_core.Segment

/** What reply / react / quote act on: a repost acts on the reposted note (iOS asReplyTarget). */
data class NoteRef(val id: String, val pubkey: String, val author: String, val text: String) {
    companion object {
        /** what is being replied to stays when the screen is rotated */
        val Saver = listSaver<NoteRef?, String>({ n -> if (n == null) emptyList() else listOf(n.id, n.pubkey, n.author, n.text) }) { NoteRef(it[0], it[1], it[2], it[3]) }
    }
}

fun FeedRow.noteRef(): NoteRef {
    val o = reposted
    return if ((kind == 6u || kind == 16u) && o != null) NoteRef(o.id, o.pubkey, o.author, plainText(o.segments))
    else NoteRef(id, pubkey, author, content)
}

/** The text of a post for copying / previews: words and links, no embeds. */
fun plainText(segments: List<Segment>): String = segments.joinToString("") {
    when (it) {
        is Segment.Text -> it.text
        is Segment.Link -> it.url
        is Segment.Image -> it.url
        is Segment.Video -> it.url
        else -> ""
    }
}

/**
 * One timeline / notification / profile row (iOS FeedRowView, post style):
 * a note, a repost ("🔁 X がリポスト" over the original), or a notification line.
 */
@Composable
fun FeedRowView(r: FeedRow, settings: Settings, onReply: (NoteRef) -> Unit, onChooseRecipients: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit, bubbles: Boolean = false) {
    val o = r.reposted
    when {
        bubbles && (r.kind == 1u || r.kind == 1068u || o != null) && !r.isYo -> FeedBubble(r, settings, onReply, onChooseRecipients, onQuote)
        r.isYo -> YoRow(r, settings)
        r.kind == 9735u -> ZapNotification(r, settings)
        (r.kind == 6u || r.kind == 16u) && o != null -> Repost(r, o, settings, onReply, onChooseRecipients, onQuote)
        r.kind == 6u || r.kind == 16u -> RepostLine(r, settings, missing = true)
        else -> Single(r, settings, onReply, onChooseRecipients, onQuote)
    }
}

@Composable
private fun RepostLine(r: FeedRow, settings: Settings, missing: Boolean = false) {
    val actions = LocalRichTextActions.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().clickable { actions.openProfile(r.pubkey) }.padding(start = 30.dp, end = 4.dp, top = 2.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Ph.Repeat, null, Modifier.size(13.dp), tint = Theme.ok(LocalDarkTheme.current))
        Spacer(Modifier.width(5.dp))
        Text(stringResource(R.string.reposted_by, r.author), fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = secondary, maxLines = 1, modifier = Modifier.weight(1f, fill = missing))
        if (missing) {
            Text(stringResource(R.string.repost_missing), fontSize = 12.sp, color = secondary.copy(alpha = 0.6f), maxLines = 1)
        } else {
            Spacer(Modifier.weight(1f))
            Text(TimeFormat.string(r.createdAt, settings), fontSize = 11.sp, color = secondary.copy(alpha = 0.6f))
        }
    }
}

@Composable
private fun Repost(r: FeedRow, o: RepostedNote, settings: Settings, onReply: (NoteRef) -> Unit, onChooseRecipients: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        RepostLine(r, settings)
        NoteLayout(o.pubkey, o.author, o.picture, o.createdAt, o.protected, o.client, settings, status = statusOf(r.status, r.statusSegments, r.statusSong, o.pubkey), aboveStatus = 2.dp) {
            o.replyToContent?.takeIf { it.isNotEmpty() }?.let { TargetBox(it, settings, 3) }
            ContentWarningCover(o.id, o.contentWarning, settings) {
                RichContent(o.segments, settings.bodySize, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, settings = settings, foldId = o.id)
            }
            if (settings.feedReactions) ReactionRow(r.reactions, o.id, o.pubkey)
            val ref = r.noteRef()
            NoteButtons(o.id, o.pubkey, o.author, ref.text, r.reactions.any { it.mine }, o.zappable && o.pubkey != LocalAppModel.current.engine.myPubkey(), settings, { onReply(ref) }, { onChooseRecipients(ref) }, { onQuote(ref) })
        }
    }
}

@Composable
private fun Single(r: FeedRow, settings: Settings, onReply: (NoteRef) -> Unit, onChooseRecipients: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    NoteLayout(r.pubkey, r.author, r.picture, r.createdAt, r.protected, r.client, settings, status = statusOf(r.status, r.statusSegments, r.statusSong, r.pubkey), badge = { Badge(r) }) {
        action(r)?.let { Text(it, fontSize = (settings.bodySize - 2).sp, color = secondary) }
        if (r.segments.isNotEmpty()) {
            ContentWarningCover(r.id, if (r.kind == 1u || r.kind == 42u) r.contentWarning else null, settings) {
                RichContent(r.segments, settings.bodySize, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, settings = settings, foldId = r.id)
            }
        }
        if (r.kind == 1068u) PollCard(r.id, settings)
        r.targetContent?.takeIf { it.isNotEmpty() }?.let { TargetBox(it, settings, if (r.kind == 6u) 8 else 3) }
        if (r.kind == 1u || r.kind == 1068u) {
            if (settings.feedReactions) ReactionRow(r.reactions, r.id, r.pubkey)
            val ref = r.noteRef()
            NoteButtons(r.id, r.pubkey, r.author, r.content, r.reactions.any { it.mine }, !r.mine && r.zappable, settings, { onReply(ref) }, { onChooseRecipients(ref) }, { onQuote(ref) })
        }
    }
}

/**
 * Icon, then name / time / via over the body (feed rows, reposted originals, thread rows).
 * `aboveStatus`: how far a song can be pressed above the line; what is there keeps its own tap.
 */
@Composable
fun NoteLayout(
    pubkey: String, author: String, picture: String?, createdAt: ULong, protected: Boolean, client: String?, settings: Settings,
    avatar: Dp = 40.dp, status: StatusOf? = null, aboveStatus: Dp = 7.dp, badge: @Composable () -> Unit = {}, body: @Composable () -> Unit,
) {
    val actions = LocalRichTextActions.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        Box(Modifier.clickable { actions.openProfile(pubkey) }) { Avatar(picture, pubkey, author, avatar, LocalDarkTheme.current) }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                badge()
                NameAndStatus(Modifier.weight(1f), status, settings.bodySize - 1, above = aboveStatus) {
                    Text(author, fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = if (status == null) TextOverflow.Clip else TextOverflow.Ellipsis)
                }
                ProtectedMark(protected)
                Text(TimeFormat.string(createdAt, settings), fontSize = 12.sp, color = secondary)
            }
            if (settings.showVia) client?.let { Text("via $it", fontSize = 11.sp, color = secondary.copy(alpha = 0.7f), maxLines = 1) }
            body()
        }
    }
}

/**
 * The name, then the status (a song or the general one) in what is left of the line: at
 * least half of it if needed. On the same line, so a row stays as high when it comes or goes.
 * `nameSize`, `above`, `below`: see [StatusLine].
 */
@Composable
fun NameAndStatus(modifier: Modifier, status: StatusOf?, nameSize: Float, above: Dp = 7.dp, below: Dp = 1.dp, name: @Composable () -> Unit) {
    Layout({
        name()
        if (status != null) StatusLine(status, nameSize = nameSize, above = above, below = below)
    }, modifier) { parts, limits ->
        val width = limits.maxWidth
        val gap = 6.dp.roundToPx()
        val wanted = parts.getOrNull(1)?.let { it.maxIntrinsicWidth(limits.maxHeight) + gap } ?: 0
        val first = parts[0].measure(Constraints(maxWidth = maxOf(width - wanted, width / 2)))
        val second = parts.getOrNull(1)?.measure(Constraints(maxWidth = maxOf(0, width - first.width - gap)))
        layout(width, first.height) {
            first.placeRelative(0, 0)
            second?.placeRelative(first.width + gap, (first.height - second.height) / 2)
        }
    }
}

/** The note a reply / reaction / repost points at, in a grey box. */
@Composable
fun TargetBox(text: String, settings: Settings, lines: Int) {
    Text(
        text, Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(10.dp)).padding(8.dp),
        fontSize = (settings.bodySize - 2).sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = lines,
    )
}

/** Icon before the name: a reaction's own emoji, or a line icon by kind (iOS badgeSymbol). */
@Composable
private fun Badge(r: FeedRow) {
    val dark = LocalDarkTheme.current
    val accent = MaterialTheme.colorScheme.primary
    val icon: Pair<ImageVector, Color>? = when {
        r.watched -> Ph.BellFill to accent
        r.kind == 6u -> Ph.Repeat to Theme.ok(dark)
        r.kind == 7u -> Ph.HeartFill to Theme.pink
        r.kind == 42u -> Ph.ChatCircleFill to accent
        else -> null
    }
    when {
        r.kind == 7u && r.emojiUrl != null -> ReactionContent(r.content, r.emojiUrl, 18.dp)
        r.kind == 7u && !(r.content == "+" || r.content.isEmpty()) -> Text(r.content.take(2), fontSize = 13.sp)
        icon != null -> Icon(icon.first, null, Modifier.size(14.dp), tint = icon.second)
    }
}

/** The line under the name for notification kinds (iOS action). */
@Composable
private fun action(r: FeedRow): String? = when {
    r.watched -> stringResource(R.string.watched_posted, r.author)
    r.kind == 6u -> stringResource(R.string.repost)
    r.kind == 7u -> stringResource(R.string.reactions)
    r.kind == 42u -> stringResource(R.string.in_channel)
    else -> if (r.target != null) stringResource(R.string.reply) else null
}
