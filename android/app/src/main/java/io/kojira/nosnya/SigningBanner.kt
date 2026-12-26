package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri

/**
 * Over a text field: signatures (posts, relay logins) the remote signer has not approved yet,
 * with the page it wants opened, or why the last post was not signed (iOS SigningBanner).
 */
@Composable
fun SigningBanner(model: AppModel, modifier: Modifier = Modifier) {
    val status = model.signing
    val error = status.lastError
    val style = MaterialTheme.typography.bodySmall
    if (status.waiting > 0u) {
        val uri = LocalUriHandler.current
        // the signer chooses this address: web pages only
        val page = model.signerAuthUrl?.takeIf { it.toUri().scheme?.lowercase() in setOf("https", "http") }
        Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            Text(pluralStringResource(R.plurals.signer_approve, status.waiting.toInt(), status.waiting.toInt()), Modifier.weight(1f), style = style)
            if (page != null) {
                Text(
                    stringResource(R.string.open),
                    Modifier.clickable(role = Role.Button) { runCatching { uri.openUri(page) } }.padding(horizontal = 8.dp, vertical = 6.dp),
                    style = style, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    } else if (error != null) {
        Text(stringResource(R.string.signing_failed, error), modifier, style = style, color = MaterialTheme.colorScheme.error)
    }
}
