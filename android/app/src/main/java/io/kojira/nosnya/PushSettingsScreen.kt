package io.kojira.nosnya

import android.content.Intent
import android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS
import android.provider.Settings.EXTRA_APP_PACKAGE
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.ChannelRow

/** the UnifiedPush project's own list of apps that can receive */
private const val DISTRIBUTORS_URL = "https://unifiedpush.org/users/distributors/"

/** Settings → プッシュ通知 (iOS PushSettings), and which app receives. */
@Composable
fun PushSettingsScreen(model: AppModel, push: PushNotifications, onBack: () -> Unit) {
    var joined by remember { mutableStateOf(emptyList<ChannelRow>()) }
    OnCoreChange(model, model.npub) { joined = model.read { it.joinedChannels() } }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.push), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection(footer = listOf(R.string.push_footer_kinds, R.string.push_footer_relays, R.string.push_footer_privacy).map { stringResource(it) }.joinToString("\n\n")) {
                ToggleRow(stringResource(R.string.push), push.enabled, onChange = push::setPushEnabled)
                if (push.enabled) Status(push)
            }
            if (push.enabled && push.account != null) {
                Distributors(push)
                if (!push.denied && push.distributor != null) {
                    AuthorList(model, push)
                    KeywordList(push)
                }
            }
            if (push.enabled && push.confirmed) {
                FormSection(footer = stringResource(R.string.push_images_footer)) {
                    ToggleRow(stringResource(R.string.push_images), push.images, enabled = !push.busy, onChange = push::setLoadImages)
                }
                FormSection(header = stringResource(R.string.push_channels)) {
                    joined.forEach { ch -> ToggleRow(ch.name, ch.id in push.channels, enabled = !push.busy) { push.setChannel(ch.id, it) } }
                    if (joined.isEmpty()) Text(stringResource(R.string.none_items), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
private fun Status(push: PushNotifications) {
    val context = LocalContext.current
    if (push.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    when {
        push.account == null -> Text(stringResource(R.string.push_needs_account))
        push.denied -> {
            Text(stringResource(R.string.push_denied))
            TextButton(onClick = {
                context.startActivity(Intent(ACTION_APP_NOTIFICATION_SETTINGS).putExtra(EXTRA_APP_PACKAGE, context.packageName))
            }) { Text(stringResource(R.string.push_open_system)) }
        }
        push.failed -> {
            Text(stringResource(if (push.undelivered) R.string.push_undelivered else R.string.push_failed), color = MaterialTheme.colorScheme.error)
            TextButton(onClick = push::retry) { Text(stringResource(R.string.push_retry)) }
        }
        push.confirmed -> Text(stringResource(R.string.push_ready))
        // the section below says what to do
        push.distributor == null || push.problem != null -> {}
        else -> Text(stringResource(R.string.push_pending))
    }
}

/** The app that receives: which one, what is wrong with it, and where to get one. */
@Composable
private fun Distributors(push: PushNotifications) {
    val found = push.distributors ?: return
    val uri = LocalUriHandler.current
    FormSection(header = stringResource(R.string.push_app), footer = stringResource(R.string.push_app_footer)) {
        val problem = when (push.problem) {
            PushProblem.Gone -> R.string.push_app_gone
            PushProblem.Ended -> R.string.push_app_ended
            PushProblem.Refused -> R.string.push_app_refused
            null -> null
        }
        problem?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
        when {
            found.isEmpty() -> Text(stringResource(R.string.push_app_none))
            push.distributor == null -> Text(stringResource(R.string.push_app_choose))
        }
        if (found.isNotEmpty()) {
            ChoiceRows(found.map { it.id to it.name }, push.distributor) { id -> if (id != null && id != push.distributor && !push.busy) push.use(id) }
        }
        val current = push.distributor
        if (push.problem != null && found.any { it.id == current } && current != null) {
            TextButton(onClick = { push.use(current) }, enabled = !push.busy) { Text(stringResource(R.string.push_app_again)) }
        }
        TextButton(onClick = { runCatching { uri.openUri(DISTRIBUTORS_URL) } }) {
            Icon(Ph.ArrowSquareOut, null, Modifier.padding(end = 8.dp).size(20.dp))
            Text(stringResource(R.string.push_app_link))
        }
    }
}

@Composable
private fun AuthorList(model: AppModel, push: PushNotifications) {
    var npub by remember { mutableStateOf("") }
    var invalid by remember { mutableStateOf(false) }
    var opened by remember { mutableStateOf<String?>(null) }
    val editable = push.confirmed && !push.busy
    fun add() {
        val input = npub.trim().lowercase()
        val p = if (input.startsWith("npub1") && input.length == 63) model.engine.profile(input) else null
        invalid = p == null || p.npub != input || p.isMe
        if (p == null || invalid) return
        if (p.pubkey !in push.authors) push.setAuthor(p.pubkey, 0)
        npub = ""
    }
    FormSection(header = stringResource(R.string.push_authors), footer = stringResource(R.string.push_authors_footer, PushRules.AUTHORS_MAX)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                npub, { npub = it }, Modifier.weight(1f), enabled = editable, label = { Text("npub") }, singleLine = true,
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
            )
            TextButton(onClick = ::add, enabled = editable && npub.isNotBlank() && push.authors.size < PushRules.AUTHORS_MAX) { Text(stringResource(R.string.add)) }
        }
        if (invalid) Text(stringResource(R.string.push_author_invalid), color = MaterialTheme.colorScheme.error)
        push.authors.toSortedMap().forEach { (key, flags) ->
            val p = remember(key) { model.engine.profile(key) }
            Row(Modifier.fillMaxWidth().clickable { opened = if (opened == key) null else key }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(p.name, Modifier.weight(1f), maxLines = 1)
                Icon(if (opened == key) Ph.CaretDown else Ph.CaretRight, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (opened == key) {
                SelectionContainer { Text(p.npub, style = MaterialTheme.typography.bodySmall) }
                ToggleRow(stringResource(R.string.push_author_replies), flags and 1 != 0, editable) { push.setAuthor(key, if (it) flags or 1 else flags and 1.inv()) }
                ToggleRow(stringResource(R.string.push_author_chat), flags and 2 != 0, editable) { push.setAuthor(key, if (it) flags or 2 else flags and 2.inv()) }
                TextButton(onClick = { push.setAuthor(key, null) }, enabled = editable) { Text(stringResource(R.string.push_author_stop), color = MaterialTheme.colorScheme.error) }
            }
        }
    }
}

@Composable
private fun KeywordList(push: PushNotifications) {
    var selected by remember { mutableStateOf<String?>(null) }
    var draft by remember { mutableStateOf("") }
    var limited by remember { mutableStateOf(false) }
    val editable = push.confirmed && !push.busy
    val term = draft.trim()
    val scopes = listOf(false to stringResource(R.string.push_everyone), true to stringResource(R.string.push_following))
    fun reset() {
        selected = null
        draft = ""
        limited = false
    }
    FormSection(header = stringResource(R.string.push_keywords, PushRules.KEYWORDS_MAX), footer = stringResource(R.string.push_keywords_footer)) {
        push.keywords.toSortedMap().forEach { (word, followed) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f).clickable(enabled = editable) { selected = word; draft = word; limited = followed }.padding(vertical = 8.dp)) {
                    Text(word, Modifier.weight(1f))
                    Text(scopes.first { it.first == followed }.second, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                IconButton(onClick = { push.changeKeywords(push.keywords - word); reset() }, enabled = editable) {
                    Icon(Ph.Trash, stringResource(R.string.push_keyword_delete, word), Modifier.size(20.dp))
                }
            }
        }
        if (selected != null || push.keywords.size < PushRules.KEYWORDS_MAX) {
            OutlinedTextField(
                draft, { draft = it }, Modifier.fillMaxWidth(), enabled = editable, singleLine = true, label = { Text(stringResource(R.string.push_keyword)) },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
            )
            MenuPickerRow(stringResource(R.string.push_scope), scopes, limited) { limited = it }
            Row {
                TextButton(
                    onClick = { push.changeKeywords(push.keywords - setOfNotNull(selected) + (term to limited)); reset() },
                    enabled = editable && PushRules.validKeyword(term, push.keywords.keys - setOfNotNull(selected)),
                ) { Text(stringResource(if (selected == null) R.string.add else R.string.save)) }
                if (selected != null) TextButton(onClick = ::reset) { Text(stringResource(R.string.cancel)) }
            }
        }
    }
}
