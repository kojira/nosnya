package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * The input bar of a channel or the timeline: the line being replied to ("name: text"),
 * a text field (up to 5 lines) and the send button; long press sends with a content
 * warning (iOS composer). `hint` is shown in the empty field when a key is set.
 * `send` returns true when the post went out (the text is then cleared).
 */
@Composable
fun Composer(model: AppModel, hint: String, replyLine: String?, onCancelReply: () -> Unit, error: String?, send: (String, String?) -> Boolean) {
    var text by rememberSaveable { mutableStateOf("") }
    var asking by rememberSaveable { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val fieldFocus = remember { FocusRequester() }
    // choosing a post to reply to puts the cursor in the field (iOS composerFocused)
    LaunchedEffect(replyLine) { if (replyLine != null && model.npub != null) fieldFocus.requestFocus() }
    val settings = model.settings
    val loggedIn = model.npub != null
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    fun submit(warning: String?) {
        if (text.isBlank()) return
        if (send(text, warning)) { text = ""; focus.clearFocus() }
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            HorizontalDivider(Modifier.padding(bottom = 2.dp), thickness = 0.5.dp)
            replyLine?.let { line ->
                Row(Modifier.height(22.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(3.dp).height(22.dp).background(MaterialTheme.colorScheme.primary))
                    Text(line, Modifier.weight(1f).padding(start = 6.dp), style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 1)
                    IconButton(onClick = onCancelReply, Modifier.size(22.dp)) { Icon(Icons.Filled.Cancel, stringResource(R.string.cancel), tint = secondary) }
                }
            }
            Row(Modifier.padding(horizontal = 10.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val shownHint = if (loggedIn) hint else stringResource(R.string.post_needs_key)
                BasicTextField(
                    text, { text = it },
                    Modifier.weight(1f).heightIn(min = 38.dp).focusRequester(fieldFocus).semantics { contentDescription = shownHint },
                    enabled = loggedIn,
                    maxLines = 5,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontSize = settings.bodySize.sp, color = MaterialTheme.colorScheme.onSurface),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                    decorationBox = { inner ->
                        Box(
                            Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape).padding(horizontal = 14.dp, vertical = 9.dp),
                            contentAlignment = Alignment.CenterStart,
                        ) {
                            if (text.isEmpty()) Text(shownHint, color = secondary, fontSize = settings.bodySize.sp, maxLines = 1)
                            inner()
                        }
                    },
                )
                SendButton(enabled = loggedIn && text.isNotBlank(), send = { submit(null) }, askWarning = { asking = true })
            }
            if (error != null) Text(error, Modifier.padding(horizontal = 14.dp), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error)
        }
    }
    if (asking) ContentWarningSheet(onDismiss = { asking = false }) { reason -> asking = false; submit(reason) }
}

/** ↑ in an accent circle; long press: send with a content warning (iOS SendButton). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun SendButton(enabled: Boolean, send: () -> Unit, askWarning: () -> Unit) {
    val label = stringResource(R.string.send)
    val withWarning = stringResource(R.string.send_with_cw)
    val bg = if (enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.primary.copy(alpha = 0.35f)
    Box(
        Modifier.size(38.dp).background(bg, CircleShape)
            .combinedClickable(enabled = enabled, onClick = send, onLongClick = askWarning)
            .semantics {
                contentDescription = label
                customActions = listOf(CustomAccessibilityAction(withWarning) { askWarning(); true })
            },
        contentAlignment = Alignment.Center,
    ) { Icon(Icons.Filled.ArrowUpward, null, tint = Color.White) }
}

/** Asks for the reason of a content warning (may stay empty) before sending (iOS ContentWarningSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ContentWarningSheet(onDismiss: () -> Unit, confirm: (String) -> Unit) {
    var reason by rememberSaveable { mutableStateOf("") }
    val suggestions = listOf(stringResource(R.string.spoiler), stringResource(R.string.sensitive), "NSFW")
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
                Text(stringResource(R.string.cw_title), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                Button(onClick = { confirm(reason.trim()) }) { Text(stringResource(R.string.send)) }
            }
            OutlinedTextField(reason, { reason = it }, Modifier.fillMaxWidth(), placeholder = { Text(stringResource(R.string.cw_reason_hint)) }, singleLine = true)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                suggestions.forEach { s -> FilterChip(selected = reason == s, onClick = { reason = s }, label = { Text(s) }) }
            }
            Text(stringResource(R.string.cw_footer), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
