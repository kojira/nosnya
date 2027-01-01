package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** What a quote points at: a note, posted to the timeline (channelId null) or into a channel (iOS QuoteTarget). */
data class QuoteTarget(val channelId: String?, val noteId: String, val author: String, val preview: String) {
    companion object {
        /** the sheet stays open when the screen is rotated */
        val Saver = listSaver<QuoteTarget?, String?>({ q -> if (q == null) emptyList() else listOf(q.channelId, q.noteId, q.author, q.preview) }) { QuoteTarget(it[0], it[1]!!, it[2]!!, it[3]!!) }
    }
}

/**
 * Quote a note into the timeline or a channel message into the same channel.
 * "Notify the author" is remembered for next time (iOS QuoteSheet).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuoteSheet(model: AppModel, target: QuoteTarget, close: () -> Unit) {
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val text = field.text
    val protection = rememberProtectedChoice(model.settings)
    var error by remember { mutableStateOf<String?>(null) }
    val settings = model.settings
    val focus = remember { FocusRequester() }
    val tray = rememberComposerTray(model)
    val scope = rememberCoroutineScope()
    val resolver = LocalContext.current.contentResolver
    val labels = uploadLabels()
    fun publish() {
        runCatching {
            val content = tray.compose(field.text)
            val channelId = target.channelId
            if (channelId != null) model.engine.quoteMessage(channelId, target.noteId, content, settings.quoteNotify, protection.on)
            else model.engine.quoteNote(target.noteId, content, settings.quoteNotify, protection.on)
        }
            .onSuccess { close() }
            .onFailure { error = coreMessage(it) }
    }
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberSheetState(tray), properties = sheetProperties(tray)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = close, enabled = !tray.sending) { Text(stringResource(R.string.stop)) }
                Text(stringResource(R.string.quote), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                PostButton(enabled = !tray.busy && !tray.hasFailed, protection.on, toggleProtected = { protection.on = !protection.on }) {
                    val submitted = text
                    scope.launch { tray.submit(model, resolver, labels) { if (field.text == submitted) publish() } }
                }
            }
            AttachmentStrip(tray)
            if (tray.hasFailed) {
                Text(stringResource(R.string.remove_failed_attachments), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    NowPlayingButton(model, tray, field.text) { field = field.withSong(it) }
                    AttachButton(model, tray)
                }
                TakesPastedImages(model, tray) {
                    OutlinedTextField(
                        field, { field = it }, Modifier.weight(1f).focusRequester(focus), enabled = !tray.sending,
                        placeholder = { Text(stringResource(R.string.caption)) }, minLines = 3, maxLines = 10,
                    )
                }
            }
            MentionSuggestions(model, text, { emptyList() }) { field = TextFieldValue(it, TextRange(it.length)) }
            ProtectedChip(protection.on, enabled = !tray.sending) { protection.on = false }
            Column(Modifier.fillMaxWidth().card().padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(target.author, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Bold)
                Text(target.preview, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 4)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(if (settings.quoteNotify) Ph.Bell else Ph.BellSlash, null)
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

/** The filled 投稿 button; Material's own takes no long press, which opens the protection switch. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PostButton(enabled: Boolean, protected: Boolean, toggleProtected: () -> Unit, post: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val protect = stringResource(R.string.protect_post)
    val colors = ButtonDefaults.buttonColors()
    Box {
        Surface(
            Modifier.minimumInteractiveComponentSize(), shape = ButtonDefaults.shape,
            color = if (enabled) colors.containerColor else colors.disabledContainerColor,
            contentColor = if (enabled) colors.contentColor else colors.disabledContentColor,
        ) {
            Box(
                Modifier
                    .combinedClickable(enabled = enabled, role = Role.Button, onLongClickLabel = protect, onLongClick = { menu = true }, onClick = post)
                    .semantics { if (enabled) customActions = listOf(CustomAccessibilityAction(protect) { toggleProtected(); true }) }
                    .heightIn(min = ButtonDefaults.MinHeight).padding(ButtonDefaults.ContentPadding),
                contentAlignment = Alignment.Center,
            ) { Text(stringResource(R.string.post), style = MaterialTheme.typography.labelLarge) }
        }
        DropdownMenu(menu, { menu = false }) { ProtectedMenuItem(protected) { menu = false; toggleProtected() } }
    }
}
