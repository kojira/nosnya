package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Article
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.EmojiEmotions
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.LibraryMusic
import androidx.compose.material.icons.outlined.Sensors
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.AddrEvent
import uniffi.nosnya_core.Segment

/** Card for an addressable event (naddr): kind, title, summary, author (iOS AddrCard). */
@Composable
fun AddrCard(addr: Segment.Addr, settings: Settings) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val key = addr.kind.toString() + ":" + addr.pubkey + ":" + addr.identifier
    var ev by remember(key) { mutableStateOf<AddrEvent?>(null) }
    var waited by remember(key) { mutableStateOf(false) }
    LaunchedEffect(key, model.tick) {
        if (ev == null) model.read { it.addressable(addr.kind, addr.pubkey, addr.identifier, addr.relays) }?.let { ev = it }
    }
    LaunchedEffect(key) { delay(10_000); if (ev == null) waited = true }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier.fillMaxWidth().card().clickable { ev?.let { actions.openNote(it.id) } }.padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(addrIcon(addr.kind), null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
            Text(addrKindName(addr.kind), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = secondary)
        }
        val e = ev
        when {
            e != null -> {
                Text(e.title, fontSize = settings.bodySize.sp, fontWeight = FontWeight.Bold, maxLines = 2)
                if (e.summary.isNotEmpty()) Text(e.summary, fontSize = (settings.bodySize - 2).sp, color = secondary, maxLines = 3)
                Row(
                    Modifier.clickable { actions.openProfile(e.pubkey) },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Avatar(e.picture, e.pubkey, e.author, 18.dp, LocalDarkTheme.current)
                    Text(e.author, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                    Text("· " + TimeFormat.absolute(e.createdAt, settings), style = MaterialTheme.typography.labelSmall, color = secondary)
                }
            }
            waited -> Text(stringResource(R.string.addr_not_found, addr.identifier), style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 2)
            else -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
                Text(addr.identifier, style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 1)
            }
        }
    }
}

@Composable
private fun addrKindName(kind: UInt): String = when (kind) {
    30023u -> stringResource(R.string.kind_article)
    30024u -> stringResource(R.string.kind_draft)
    30030u -> stringResource(R.string.kind_emoji_set)
    30311u -> stringResource(R.string.kind_live)
    31922u, 31923u -> stringResource(R.string.kind_calendar, kind.toInt())
    30402u -> stringResource(R.string.kind_listing)
    30078u -> stringResource(R.string.kind_app_data)
    else -> "kind $kind"
}

private fun addrIcon(kind: UInt): ImageVector = when (kind) {
    30023u, 30024u -> Icons.AutoMirrored.Outlined.Article
    30030u -> Icons.Outlined.EmojiEmotions
    30311u -> Icons.Outlined.Sensors
    31922u, 31923u -> Icons.Outlined.CalendarMonth
    30078u -> Icons.Outlined.LibraryMusic
    else -> Icons.Outlined.Layers
}
