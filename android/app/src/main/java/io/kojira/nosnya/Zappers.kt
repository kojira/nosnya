package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.NumberFormat
import java.util.Locale
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.ZapInfo
import uniffi.nosnya_core.zapSumSats

/** 1234567 -> "1,234,567" */
fun groupedNumber(n: ULong): String = NumberFormat.getIntegerInstance(Locale.US).format(n.toLong())

/** "1,000 sats", "1 sat" */
fun satsText(n: ULong): String = if (n == 1uL) "1 sat" else groupedNumber(n) + " sats"

/** Several Zaps together; null when none of them names an amount (iOS ZapText.total). */
@Composable
fun zapTotalText(zaps: List<ZapInfo>): String? {
    val msats = zaps.mapNotNull { it.msat }
    if (msats.isEmpty()) return null
    val n = zapSumSats(msats)
    return if (n == 0uL) stringResource(R.string.zap_under_one_sat) else satsText(n)
}

/** The author's name; a nameless Zap says so in the app's language. */
@Composable
fun FeedRow.shownAuthor(): String = if (zap?.anonymous == true) stringResource(R.string.zap_anonymous) else author

/** A person's face. A nameless Zap's sender is a key used once: no picture, no profile to open (iOS ZapperIcon). */
@Composable
fun ZapperIcon(pubkey: String, name: String, picture: String?, anonymous: Boolean, size: Dp) {
    if (anonymous) {
        Box(Modifier.size(size).background(MaterialTheme.colorScheme.surfaceContainerHigh, CircleShape), contentAlignment = Alignment.Center) {
            Icon(Ph.UserFill, null, Modifier.size(size * 0.5f), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    } else {
        Avatar(picture, pubkey, name, size, LocalDarkTheme.current)
    }
}

/** One Zap in the notifications: who, how much, their comment and the post (iOS ZapNotificationView). */
@Composable
fun ZapNotification(r: FeedRow, settings: Settings) {
    val actions = LocalRichTextActions.current
    val zapColor = Theme.zap(LocalDarkTheme.current)
    val anonymous = r.zap?.anonymous == true
    val name = r.shownAuthor()
    val amount = zapTotalText(listOfNotNull(r.zap)) ?: "Zap"
    val time = TimeFormat.string(r.createdAt, settings)
    val target = r.targetContent.orEmpty()
    val label = listOf(name, amount, r.content, target, time).filter { it.isNotEmpty() }.joinToString(stringResource(R.string.list_separator))
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(if (anonymous) Modifier else Modifier.opensProfile(name) { actions.openProfile(r.pubkey) }) {
            ZapperIcon(r.pubkey, r.author, r.picture, anonymous, 40.dp)
        }
        Column(Modifier.weight(1f).clearAndSetSemantics { contentDescription = label }, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(Ph.LightningFill, null, Modifier.size(14.dp), tint = zapColor)
                Text(name, Modifier.weight(1f), fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(time, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(amount, fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.SemiBold, color = zapColor)
            if (r.content.isNotEmpty()) Text(r.content, fontSize = settings.bodySize.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (target.isNotEmpty()) TargetBox(target, settings, 3)
        }
    }
}
