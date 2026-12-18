package io.kojira.nosnya

import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Repeat
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.FeedRow

/**
 * One row of a feed: an event, or (notifications) reactions / reposts / zaps to one
 * note merged; `grouped` rows show as a group even with one member, as on iOS.
 */
data class FeedItem(val head: FeedRow, val members: List<FeedRow>, val grouped: Boolean) {
    /** keyed by the first member, so the row stays put as the group grows */
    val key: String get() = members.first().id
}

/**
 * Damus-style grouping (iOS NotificationGroup.group): reactions / reposts / zaps to
 * the same note merge within a run of such notifications (a reply or mention ends
 * the run). A group takes the position of its newest event. `rows` are oldest first.
 */
fun groupNotifications(rows: List<FeedRow>): List<FeedItem> {
    val out = ArrayList<FeedItem>()
    val run = LinkedHashMap<String, MutableList<FeedRow>>()
    fun flush() {
        run.values.forEach { g -> out.add(FeedItem(g.last(), g, grouped = true)) }
        run.clear()
    }
    for (r in rows) {
        val target = r.target
        if ((r.kind == 6u || r.kind == 7u || r.kind == 9735u) && target != null && !r.isYo) {
            val k = "${r.kind}:$target"
            // re-inserted: the order follows each group's newest row
            val g = run.remove(k) ?: mutableListOf()
            g.add(r)
            run[k] = g
        } else {
            flush()
            out.add(FeedItem(r, listOf(r), grouped = false))
        }
    }
    flush()
    return out
}

/** "A と B があなたの投稿にリアクションしました", faces, the reactions and the note (iOS GroupedNotificationView). */
@Composable
fun GroupedNotification(rows: List<FeedRow>, settings: Settings) {
    val actions = LocalRichTextActions.current
    val dark = isSystemInDarkTheme()
    val last = rows.last()
    val people = remember(rows) { rows.asReversed().distinctBy { it.pubkey } }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        val (icon, tint) = when (last.kind) {
            6u -> Icons.Outlined.Repeat to Theme.ok(dark)
            9735u -> Icons.Filled.Bolt to Theme.zap(dark)
            else -> Icons.Filled.Favorite to Theme.pink
        }
        Box(Modifier.width(40.dp), contentAlignment = Alignment.Center) { Icon(icon, null, Modifier.size(22.dp), tint = tint) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                people.take(8).forEachIndexed { i, p ->
                    Box(
                        Modifier.offset(x = (-6 * i).dp).border(2.dp, MaterialTheme.colorScheme.surface, CircleShape)
                            .clickable { actions.openProfile(p.pubkey) },
                    ) { Avatar(p.picture, p.pubkey, p.author, 30.dp, dark) }
                }
                if (people.size > 8) Text("+${people.size - 8}", Modifier.offset(x = (-38).dp), fontSize = 11.sp, fontWeight = FontWeight.Bold, color = secondary)
                Spacer(Modifier.weight(1f))
                Text(TimeFormat.string(last.createdAt, settings), fontSize = 12.sp, color = secondary)
            }
            Text(sentence(people.map { it.author }, last.kind), fontSize = (settings.bodySize - 1).sp)
            if (last.kind == 7u) ReactionCounts(rows, settings)
            rows.mapNotNull { it.targetContent }.lastOrNull()?.takeIf { it.isNotEmpty() }?.let {
                Text(it, fontSize = (settings.bodySize - 2).sp, color = secondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun sentence(names: List<String>, kind: UInt): String {
    val who = when (names.size) {
        1 -> names[0]
        2 -> stringResource(R.string.names_two, names[0], names[1])
        else -> pluralStringResource(R.plurals.names_more, names.size - 2, names[0], names[1], names.size - 2)
    }
    return when (kind) {
        6u -> stringResource(R.string.notif_reposted, who)
        9735u -> stringResource(R.string.notif_zapped, who)
        else -> stringResource(R.string.notif_reacted, who)
    }
}

/** Each distinct reaction once, with ×N when repeated. */
@Composable
private fun ReactionCounts(rows: List<FeedRow>, settings: Settings) {
    val counts = remember(rows) {
        val m = LinkedHashMap<String, Pair<String?, Int>>()
        rows.forEach { r ->
            val e = if (r.content == "+" || r.content.isEmpty()) "❤️" else r.content
            m[e] = (m[e]?.first ?: r.emojiUrl) to ((m[e]?.second ?: 0) + 1)
        }
        m.toList()
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        counts.forEach { (e, v) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (v.first != null) ReactionContent(e, v.first, (settings.bodySize + 4).dp) else Text(e, fontSize = settings.bodySize.sp)
                if (v.second > 1) Text("×${v.second}", fontSize = (settings.bodySize - 3).sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

/**
 * A Yo (nostr-yo) to us: the bundled Yo image (the event's URL is never fetched,
 * per the SPEC) and Yo! を返す to the verified author (iOS YoRowView).
 */
@Composable
fun YoRow(r: FeedRow, settings: Settings) {
    val actions = LocalRichTextActions.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Image(painterResource(R.drawable.yo), "Yo!", Modifier.size(40.dp))
        Box(Modifier.clip(CircleShape).clickable { actions.openProfile(r.pubkey) }) { Avatar(r.picture, r.pubkey, r.author, 32.dp, isSystemInDarkTheme()) }
        Column(Modifier.weight(1f)) {
            Text(stringResource(R.string.yo_from, r.author), fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(TimeFormat.string(r.createdAt, settings), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        YoButton(r.pubkey, stringResource(R.string.yo_back))
    }
}

private sealed interface YoState {
    data object Idle : YoState
    data object Sending : YoState
    data object Sent : YoState
    data class Failed(val message: String) : YoState
}

/** Sends a Yo to `pubkey`, only on tap, signed by our key or signer app (iOS YoButton). */
@Composable
fun YoButton(pubkey: String, label: String) {
    val model = LocalAppModel.current
    val scope = rememberCoroutineScope()
    var state by remember { mutableStateOf<YoState>(YoState.Idle) }
    val messages = followMessages()
    Button(
        onClick = {
            state = YoState.Sending
            scope.launch {
                state = runCatching { model.read { it.sendYo(pubkey) } }.fold({ YoState.Sent }, { YoState.Failed(messages.of(model.engine, it)) })
            }
        },
        enabled = model.canPost && state != YoState.Sending,
    ) {
        when (state) {
            YoState.Sending -> CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 2.dp)
            YoState.Sent -> Icon(Icons.Outlined.Check, null, Modifier.size(14.dp))
            is YoState.Failed -> Icon(Icons.Outlined.WarningAmber, (state as YoState.Failed).message, Modifier.size(14.dp))
            YoState.Idle -> {}
        }
        if (state != YoState.Idle) Spacer(Modifier.width(4.dp))
        Text(label, fontWeight = FontWeight.Bold, fontSize = 13.sp)
    }
}
