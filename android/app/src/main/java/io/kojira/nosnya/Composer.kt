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
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

/**
 * The input bar of a channel or the timeline: the line being replied to ("name: text"),
 * a text field (up to 5 lines) and the send button; long press sends with a content
 * warning (iOS composer). `hint` is shown in the empty field when a key is set,
 * `loggedOutHint` when not; a new `focusKey` puts the cursor in the field.
 * `mentionContext`: people in this conversation, suggested first for `@`;
 * `emojiPalette`: the 😊 button that appends emoji (timeline and channels, as iOS).
 * `replyId`: the post `replyLine` is about; if another is chosen while photos upload, nothing is sent.
 * `send` gets the text, the reason of a content warning and whether the post is protected
 * (NIP-70); it returns true when the post went out (the text is then cleared, protection is as the setting says).
 * `onPollSent`: given for new posts on the home timeline, the send button's long press
 * also offers a poll, starting from the text; once it went out the composer is cleared.
 */
@Composable
fun Composer(
    model: AppModel, hint: String, replyLine: String?, onCancelReply: () -> Unit, error: String?,
    loggedOutHint: String = stringResource(R.string.post_needs_key), focusKey: Int = 0,
    mentionContext: () -> List<String> = { emptyList() }, emojiPalette: Boolean = false, replyId: String? = null, onPollSent: (() -> Unit)? = null, send: (String, String?, Boolean) -> Boolean,
) {
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val text = field.text
    val protection = rememberProtectedChoice(model.settings)
    var asking by rememberSaveable { mutableStateOf(false) }
    var polling by rememberSaveable { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val fieldFocus = remember { FocusRequester() }
    // choosing a post to reply to puts the cursor in the field (iOS composerFocused)
    LaunchedEffect(replyLine) { if (replyLine != null && model.npub != null) fieldFocus.requestFocus() }
    // the reply button of a thread (iOS focused = true)
    LaunchedEffect(focusKey) { if (focusKey != 0 && model.npub != null) fieldFocus.requestFocus() }
    val settings = model.settings
    val loggedIn = model.npub != null
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val tray = rememberComposerTray(model)
    val scope = rememberCoroutineScope()
    val resolver = LocalContext.current.contentResolver
    val labels = uploadLabels()
    val recipientNow by rememberUpdatedState(replyId)
    // photos are uploaded first; the post goes out only with all of them (iOS tray.submit)
    fun submit(warning: String?) {
        if (text.isBlank() && tray.items.isEmpty()) return
        val submitted = text
        val recipient = replyId
        focus.clearFocus()
        scope.launch {
            tray.submit(model, resolver, labels) {
                if (field.text == submitted && recipientNow == recipient && send(tray.compose(submitted), warning, protection.on)) { field = TextFieldValue(""); protection.reset(); tray.clear() }
            }
        }
    }
    AsksToStartWhenSignedOut(model) { Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            HorizontalDivider(Modifier.padding(bottom = 2.dp), thickness = 0.5.dp)
            SigningBanner(model, Modifier.padding(horizontal = 14.dp))
            replyLine?.let { line ->
                Row(Modifier.height(22.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(3.dp).height(22.dp).background(MaterialTheme.colorScheme.primary))
                    Text(line, Modifier.weight(1f).padding(start = 6.dp), style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 1)
                    IconButton(onClick = onCancelReply, Modifier.size(22.dp)) { Icon(Ph.XCircleFill, stringResource(R.string.cancel), tint = secondary) }
                }
            }
            AttachmentStrip(tray)
            MentionSuggestions(model, text, mentionContext) { field = TextFieldValue(it, TextRange(it.length)) }
            ProtectedChip(protection.on, enabled = !tray.sending, Modifier.padding(horizontal = 14.dp)) { protection.on = false }
            Row(Modifier.padding(horizontal = 10.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AttachButton(model, tray)
                if (emojiPalette) EmojiPaletteButton(model, text, loggedIn && !tray.sending) { field = TextFieldValue(it, TextRange(it.length)) }
                val shownHint = if (loggedIn) hint else loggedOutHint
                TakesPastedImages(model, tray) {
                    BasicTextField(
                        field, { field = it },
                        Modifier.weight(1f).heightIn(min = 38.dp).focusRequester(fieldFocus).semantics { contentDescription = shownHint },
                        enabled = loggedIn && !tray.sending,
                        maxLines = 5,
                        textStyle = MaterialTheme.typography.bodyLarge.copy(fontSize = settings.bodySize.sp, color = MaterialTheme.colorScheme.onSurface),
                        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                        decorationBox = { inner ->
                            Row(Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape), verticalAlignment = Alignment.Bottom) {
                                Box(Modifier.weight(1f).padding(horizontal = 14.dp, vertical = 9.dp), contentAlignment = Alignment.CenterStart) {
                                    if (text.isEmpty()) Text(shownHint, color = secondary, fontSize = settings.bodySize.sp, maxLines = 1)
                                    inner()
                                }
                                NowPlayingButton(model, tray, field.text, Modifier.padding(end = 4.dp)) { field = field.withSong(it) }
                            }
                        },
                    )
                }
                SendButton(enabled = loggedIn && (text.isNotBlank() || tray.items.isNotEmpty()) && !tray.busy && !tray.hasFailed, send = { submit(null) }, askWarning = { asking = true },
                    protected = protection.on, toggleProtected = { protection.on = !protection.on },
                    poll = if (onPollSent != null && loggedIn && !tray.sending) ({ focus.clearFocus(); polling = true }) else null,
                )
            }
            if (error != null) Text(error, Modifier.padding(horizontal = 14.dp), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error)
        }
    } }
    if (asking) ContentWarningSheet(onDismiss = { asking = false }) { reason -> asking = false; submit(reason) }
    if (polling && onPollSent != null) {
        PollComposeSheet(model, text, protection, onDismiss = { polling = false }) { field = TextFieldValue(""); protection.reset(); tray.clear(); onPollSent() }
    }
}

/**
 * ↑ in an accent circle; long press opens a menu: send with a content warning, protect the
 * post (iOS SendButton). With `poll` (new posts on the home timeline) it also offers a poll,
 * and stays available while the composer is empty.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun SendButton(enabled: Boolean, send: () -> Unit, askWarning: () -> Unit, protected: Boolean, toggleProtected: () -> Unit, poll: (() -> Unit)? = null) {
    val label = stringResource(R.string.send)
    val withWarning = stringResource(R.string.send_with_cw)
    val createPoll = stringResource(R.string.poll_create)
    val hint = if (poll != null) stringResource(R.string.send_long_press_hint_poll) else withWarning
    val protect = stringResource(R.string.protect_post)
    var menu by remember { mutableStateOf(false) }
    val bg = if (enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.primary.copy(alpha = 0.35f)
    Box {
        Box(
            Modifier.size(38.dp).background(bg, CircleShape)
                .combinedClickable(
                    enabled = enabled || poll != null, onLongClickLabel = hint,
                    onClick = { if (enabled) send() },
                    onLongClick = { menu = true },
                )
                .semantics {
                    contentDescription = label
                    customActions = listOfNotNull(
                        if (enabled) CustomAccessibilityAction(withWarning) { askWarning(); true } else null,
                        if (enabled || poll != null) CustomAccessibilityAction(protect) { toggleProtected(); true } else null,
                        poll?.let { p -> CustomAccessibilityAction(createPoll) { p(); true } },
                    )
                },
            contentAlignment = Alignment.Center,
        ) { Icon(Ph.ArrowUp, null, tint = Color.White) }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(
                text = { Text(withWarning) }, leadingIcon = { Icon(Ph.Warning, null) }, enabled = enabled,
                onClick = { menu = false; askWarning() },
            )
            ProtectedMenuItem(protected) { menu = false; toggleProtected() }
            if (poll != null) {
                DropdownMenuItem(
                    text = { Text(createPoll) }, leadingIcon = { Icon(Ph.ChartBarHorizontal, null) },
                    onClick = { menu = false; poll() },
                )
            }
        }
    }
}

/** Asks for the reason of a content warning (may stay empty) before sending (iOS ContentWarningSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContentWarningSheet(onDismiss: () -> Unit, confirm: (String) -> Unit) {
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

/** The tray's status lines in the current language. */
@Composable
fun uploadLabels(): UploadLabels =
    UploadLabels(stringResource(R.string.uploading), stringResource(R.string.checking), stringResource(R.string.image_conversion_failed))
