package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** Posts opened from behind a warning in this session (by event id). */
object RevealedWarnings {
    val ids = mutableStateListOf<String>()
}

/**
 * Covers the body of a post with a NIP-36 content warning until tapped (stays open
 * for this session; iOS ContentWarningCover). Nothing is covered when `reason` is
 * null or the user chose to show such posts.
 */
@Composable
fun ContentWarningCover(id: String, reason: String?, settings: Settings, onAccent: Boolean = false, content: @Composable () -> Unit) {
    if (reason == null || settings.showContentWarnings) {
        content()
        return
    }
    val title = if (reason.isEmpty()) stringResource(R.string.cw_post) else stringResource(R.string.cw_reason, reason)
    val orange = Theme.warning
    if (id !in RevealedWarnings.ids) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp)
                .background(if (onAccent) Color.Black.copy(alpha = 0.18f) else orange.copy(alpha = 0.12f), RoundedCornerShape(10.dp))
                .border(1.dp, if (onAccent) Color.White.copy(alpha = 0.5f) else orange.copy(alpha = 0.5f), RoundedCornerShape(10.dp))
                .clickable { RevealedWarnings.ids.add(id) }
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(Icons.Filled.Warning, null, tint = if (onAccent) Color.White else orange)
            Text(title, Modifier.weight(1f), color = if (onAccent) Color.White else MaterialTheme.colorScheme.onSurface, maxLines = 3)
            Text(
                stringResource(R.string.tap_to_reveal),
                fontWeight = FontWeight.Bold,
                color = if (onAccent) MaterialTheme.colorScheme.primary else Color.White,
                modifier = Modifier.background(if (onAccent) Color.White else MaterialTheme.colorScheme.primary, CircleShape).padding(horizontal = 10.dp, vertical = 5.dp),
            )
        }
    } else {
        // opened: a small bar above the post hides it again
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                Modifier.fillMaxWidth().clickable { RevealedWarnings.ids.remove(id) },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(Icons.Filled.Warning, null, Modifier.size(14.dp), tint = if (onAccent) Color.White else orange)
                Text(title, Modifier.weight(1f), style = MaterialTheme.typography.labelSmall, maxLines = 1, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Icon(Icons.Outlined.VisibilityOff, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
                Text(stringResource(R.string.hide), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
            }
            content()
        }
    }
}
