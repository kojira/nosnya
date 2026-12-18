package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** What a quote points at: a note, posted to the timeline (channelId null) or into a channel (iOS QuoteTarget). */
data class QuoteTarget(val channelId: String?, val noteId: String, val author: String, val preview: String)

/**
 * Quote a note into the timeline or a channel message into the same channel.
 * "Notify the author" is remembered for next time (iOS QuoteSheet).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuoteSheet(model: AppModel, target: QuoteTarget, close: () -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val settings = model.settings
    val focus = remember { FocusRequester() }
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = close) { Text(stringResource(R.string.stop)) }
                Text(stringResource(R.string.quote), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                Button(onClick = {
                    runCatching {
                        val channelId = target.channelId
                        if (channelId != null) model.engine.quoteMessage(channelId, target.noteId, text, settings.quoteNotify)
                        else model.engine.quoteNote(target.noteId, text, settings.quoteNotify)
                    }
                        .onSuccess { close() }
                        .onFailure { error = coreMessage(it) }
                }) { Text(stringResource(R.string.post)) }
            }
            OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().focusRequester(focus), placeholder = { Text(stringResource(R.string.caption)) }, minLines = 3, maxLines = 10)
            Column(Modifier.fillMaxWidth().card().padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(target.author, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Bold)
                Text(target.preview, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 4)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(if (settings.quoteNotify) Icons.Outlined.Notifications else Icons.Outlined.NotificationsOff, null)
                Text(stringResource(R.string.notify_author), Modifier.weight(1f))
                Switch(settings.quoteNotify, { settings.quoteNotify = it })
            }
            Text(
                stringResource(if (settings.quoteNotify) R.string.notify_on else R.string.notify_off, target.author),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            error?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        }
    }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
}
