package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.SheetState
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

/** The floating + of the "+ button" posting style (iOS FeedView overlay). */
@Composable
fun ComposeFab(modifier: Modifier = Modifier, onClick: () -> Unit) {
    FloatingActionButton(
        onClick, modifier.padding(end = 18.dp, bottom = 18.dp).size(58.dp), shape = CircleShape,
        containerColor = MaterialTheme.colorScheme.primary, contentColor = Color.White,
    ) { Icon(Ph.Plus, stringResource(R.string.compose_post), Modifier.size(28.dp)) }
}

/**
 * Compose screen for the "+ button" posting style (iOS ComposeSheet): the text,
 * mentions, photos and the emoji palette; send (long press: with a content warning, protected).
 * `send` returns true when the post went out.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ComposeSheet(
    model: AppModel, replyTo: NoteRef?, error: String?, onCancelReply: () -> Unit, onDismiss: () -> Unit,
    send: (String, String?, Boolean) -> Boolean,
) {
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val protection = rememberProtectedChoice(model.settings)
    var asking by remember { mutableStateOf(false) }
    val tray = rememberComposerTray(model)
    val scope = rememberCoroutineScope()
    val resolver = LocalContext.current.contentResolver
    val labels = uploadLabels()
    val settings = model.settings
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val focus = remember { FocusRequester() }
    val recipientNow by rememberUpdatedState(replyTo?.id)
    fun submit(warning: String?) {
        val submitted = field.text
        val recipient = replyTo?.id
        if (submitted.isBlank() && tray.items.isEmpty()) return
        scope.launch {
            tray.submit(model, resolver, labels) {
                if (field.text == submitted && recipientNow == recipient && send(tray.compose(submitted), warning, protection.on)) { field = TextFieldValue(""); protection.reset(); tray.clear() }
            }
        }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberSheetState(tray), properties = sheetProperties(tray)) {
        // in here: a sheet restored after a rotation has no field yet when the code around it runs
        LaunchedEffect(Unit) { focus.requestFocus() }
        Column(Modifier.fillMaxWidth().imePadding().padding(horizontal = 16.dp).padding(bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = onDismiss, enabled = !tray.sending) { Text(stringResource(R.string.close)) }
                Text(stringResource(if (replyTo == null) R.string.post else R.string.reply), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                SendButton(
                    enabled = (field.text.isNotBlank() || tray.items.isNotEmpty()) && !tray.busy && !tray.hasFailed,
                    send = { submit(null) }, askWarning = { asking = true },
                    protected = protection.on, toggleProtected = { protection.on = !protection.on },
                )
            }
            replyTo?.let { r ->
                Row(Modifier.height(34.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(3.dp).height(34.dp).background(MaterialTheme.colorScheme.primary))
                    Text("${r.author}: ${r.text}", Modifier.weight(1f).padding(start = 6.dp), style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 2)
                    IconButton(onClick = onCancelReply, Modifier.size(24.dp)) { Icon(Ph.XCircleFill, stringResource(R.string.cancel), tint = secondary) }
                }
            }
            val hint = stringResource(R.string.whats_happening)
            TakesPastedImages(model, tray) {
                BasicTextField(
                    field, { field = it },
                    Modifier.fillMaxWidth().heightIn(min = 120.dp).focusRequester(focus).semantics { contentDescription = hint },
                    enabled = !tray.sending,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontSize = (settings.bodySize + 1).sp, color = MaterialTheme.colorScheme.onSurface),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                    decorationBox = { inner ->
                        Box {
                            if (field.text.isEmpty()) Text(hint, color = secondary, fontSize = (settings.bodySize + 1).sp)
                            inner()
                        }
                    },
                )
            }
            MentionSuggestions(model, field.text, { listOfNotNull(replyTo?.pubkey) }) { field = TextFieldValue(it, TextRange(it.length)) }
            SigningBanner(model)
            AttachmentStrip(tray)
            ProtectedChip(protection.on, enabled = !tray.sending) { protection.on = false }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AttachButton(model, tray)
                EmojiPaletteButton(model, field.text, !tray.sending) { field = TextFieldValue(it, TextRange(it.length)) }
                NowPlayingButton(model, tray, field.text) { field = field.withSong(it) }
                Spacer(Modifier.weight(1f))
            }
            if (error != null) Text(error, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error)
        }
    }
    if (asking) ContentWarningSheet(onDismiss = { asking = false }) { reason -> asking = false; submit(reason) }
}

/** A sheet with a tray stays open while its photos upload: no swipe, tap outside or back (iOS interactiveDismissDisabled). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun rememberSheetState(tray: AttachmentTray): SheetState =
    rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { it != SheetValue.Hidden || !tray.sending })

@OptIn(ExperimentalMaterial3Api::class)
fun sheetProperties(tray: AttachmentTray) = ModalBottomSheetProperties(shouldDismissOnBackPress = !tray.sending)
