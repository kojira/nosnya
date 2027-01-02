package io.kojira.nosnya

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.SimpleDateFormat
import java.util.Date
import uniffi.nosnya_core.AddrSummary
import uniffi.nosnya_core.Bookmarked
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.ZapTotal

/** The note itself, large, with the full date, the relays it came from and its buttons (iOS NoteView.main). */
@Composable
fun MainNote(n: FeedRow, status: StatusOf?, reactions: List<ReactionCount>, zaps: ZapTotal?, seenOn: List<String>, bookmarked: Bookmarked, settings: Settings, onReply: () -> Unit, onChooseRecipients: () -> Unit, onQuote: () -> Unit) {
    val actions = LocalRichTextActions.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.clickable { actions.openProfile(n.pubkey) }) { Avatar(n.picture, n.pubkey, n.author, 44.dp, LocalDarkTheme.current) }
            Column {
                val via = settings.showVia && n.client != null
                NameAndStatus(Modifier, status, settings.bodySize, above = 10.dp, below = if (via) 1.dp else 10.dp) {
                    Text(n.author, fontSize = settings.bodySize.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = if (status == null) TextOverflow.Clip else TextOverflow.Ellipsis)
                }
                if (settings.showVia) n.client?.let { Text("via $it", fontSize = 11.sp, color = secondary.copy(alpha = 0.7f), maxLines = 1) }
            }
        }
        ContentWarningCover(n.id, n.contentWarning, settings) {
            RichContent(n.segments, settings.bodySize + 2, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, settings = settings)
        }
        if (n.kind == 1068u) PollCard(n.id, settings)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(fullDate(n.createdAt, settings), style = MaterialTheme.typography.bodySmall, color = secondary)
            ProtectedMark(n.protected)
            BookmarkMark(bookmarked)
            // (a channel message is in no timeline)
            if (n.kind != 42u) {
                IconButton(onClick = { actions.openMoment(n) }, Modifier.size(48.dp)) {
                    Icon(Ph.ClockCounterClockwise, stringResource(R.string.timeline_around_post), Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                }
            }
        }
        SeenOn(seenOn)
        ReactionRow(reactions, n.id, n.pubkey, zaps = zaps)
        val zappable = !n.mine && n.zappable
        EvenPostButtons(if (zappable) 6 else 5) {
            NoteButtons(n.id, n.pubkey, n.author, n.content, reactions.any { it.mine }, zappable, settings, onReply, onChooseRecipients, onQuote, showsZapTotal = false)
        }
    }
}

/** A reaction / Yo / profile event: who, what, to whom (iOS NoteView.eventCard). */
@Composable
fun EventCard(model: AppModel, n: FeedRow, seenOn: List<String>, bookmarked: Bookmarked, showJson: () -> Unit) {
    val actions = LocalRichTextActions.current
    val settings = model.settings
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val anonymous = n.zap?.anonymous == true
    var recipient by remember(n.id) { mutableStateOf<Pair<String, String>?>(null) }
    var summary by remember(n.id) { mutableStateOf<AddrSummary?>(null) }
    OnCoreChange(model, n.id) {
        val r = model.read { e -> e.eventRecipient(n.id)?.let { it to e.authorName(it) } }
        if (r != recipient) recipient = r
        if (n.kind != 7u && n.kind != 0u && !n.isYo) {
            val s = model.read { it.eventSummary(n.id) }
            if (s != summary) summary = s
        }
    }
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.clickable(enabled = !anonymous) { actions.openProfile(n.pubkey) }) { ZapperIcon(n.pubkey, n.author, n.picture, anonymous, 44.dp) }
            Column {
                Text(n.shownAuthor(), fontSize = settings.bodySize.sp, fontWeight = FontWeight.Bold, maxLines = 1)
                Text(kindLabel(n), style = MaterialTheme.typography.bodySmall, color = secondary)
            }
        }
        when {
            n.isYo -> Text("Yo!", style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Bold)
            n.kind == 7u -> Box(Modifier.opensEmoji(reactionEmoji(n.content, n.emojiUrl), LocalOpenEmoji.current)) {
                ReactionContent(if (n.content == "+" || n.content.isEmpty()) "❤️" else n.content, n.emojiUrl, 48.dp)
            }
            n.kind == 0u -> Text(stringResource(R.string.profile_update), style = MaterialTheme.typography.titleMedium)
            else -> summary?.let { a ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(a.title, style = MaterialTheme.typography.titleMedium)
                    if (a.summary.isNotEmpty()) Text(a.summary, style = MaterialTheme.typography.bodyMedium, color = secondary, maxLines = 6)
                }
            }
        }
        recipient?.let { (pk, name) ->
            Row(Modifier.clickable { actions.openProfile(pk) }) {
                Text(stringResource(R.string.to_label), color = secondary)
                Text(name, fontWeight = FontWeight.Bold)
            }
        }
        val target = n.target
        if (n.kind == 7u && !n.isYo && target != null) {
            TextButton(onClick = { actions.openNote(target) }) {
                Icon(Ph.ArrowSquareOut, null, Modifier.size(16.dp))
                Text(stringResource(R.string.open_reacted_note), Modifier.padding(start = 6.dp))
            }
        }
        Text(fullDate(n.createdAt, settings), style = MaterialTheme.typography.bodySmall, color = secondary)
        BookmarkMark(bookmarked)
        SeenOn(seenOn)
        TextButton(onClick = showJson) {
            Icon(Ph.BracketsCurly, null, Modifier.size(16.dp))
            Text(stringResource(R.string.view_json), Modifier.padding(start = 6.dp))
        }
    }
}

@Composable
private fun kindLabel(n: FeedRow): String = when {
    n.isYo -> "Yo（kind 7 / nostr-yo）"
    n.kind == 7u -> stringResource(R.string.kind_reaction)
    n.kind == 0u -> stringResource(R.string.kind_profile)
    n.kind == 30078u -> stringResource(R.string.kind_app_data)
    n.kind == 30030u -> stringResource(R.string.kind_emoji_set)
    else -> "kind ${n.kind}"
}

/** "受信したリレー": how many relays sent this event; tap lists them (iOS SeenOn). */
@Composable
private fun SeenOn(relays: List<String>) {
    if (relays.isEmpty()) return
    var open by rememberSaveable { mutableStateOf(false) }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.animateContentSize(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.clickable { open = !open }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            Icon(Ph.Broadcast, null, Modifier.size(14.dp), tint = secondary)
            Text(pluralStringResource(R.plurals.seen_on_count, relays.size, relays.size), style = MaterialTheme.typography.bodySmall, color = secondary)
            if (!open) {
                val hosts = relays.take(2).joinToString("、") { host(it) } + if (relays.size > 2) stringResource(R.string.and_more) else ""
                Text(if (hosts.length > 40) hosts.take(38) + "…" else hosts, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = secondary.copy(alpha = 0.6f), maxLines = 1)
            }
            Icon(if (open) Ph.CaretUp else Ph.CaretDown, null, Modifier.size(14.dp), tint = secondary)
        }
        if (open) relays.forEach {
            Text(it, Modifier.padding(start = 22.dp), style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = secondary)
        }
    }
}

private fun host(u: String): String = runCatching { java.net.URI(u).host }.getOrNull() ?: u

/** "2025/01/02 12:34:56" in the clock style of the settings (iOS NoteView.fullDate). */
private fun fullDate(ts: ULong, settings: Settings): String =
    SimpleDateFormat(if (settings.use24h) "yyyy/MM/dd HH:mm:ss" else "yyyy/MM/dd h:mm:ss a", appLocale).format(Date(ts.toLong() * 1000))
