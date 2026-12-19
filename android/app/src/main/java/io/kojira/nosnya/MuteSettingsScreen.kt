package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.TextFields
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.MuteList

/** Settings → ミュート: local and synced (NIP-51, encrypted) mutes (iOS MuteSettingsView). */
@Composable
fun MuteSettingsScreen(model: AppModel, onBack: () -> Unit) {
    val s = model.settings
    val engine = model.engine
    var list by remember { mutableStateOf(MuteList(emptyList(), emptyList())) }
    var local by remember { mutableStateOf(MuteList(emptyList(), emptyList())) }
    var word by remember { mutableStateOf("") }
    var wordLocal by remember { mutableStateOf(true) }
    var revision by remember { mutableStateOf<String?>(null) }
    var confirming by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var readable by remember { mutableStateOf(true) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val canPublish = model.canPost

    fun reload() {
        revision = engine.publicMuteRevision()
        readable = engine.privateMutesReadable()
        list = engine.muteList()
        local = engine.localMuteList()
    }
    fun update(clearWord: Boolean = false, edit: (Engine, ULong) -> Unit) {
        busy = true
        failure = null
        scope.launch {
            val error = model.editPrivateMutes(edit)
            failure = error
            busy = false
            if (clearWord && error == null) word = ""
            reload()
        }
    }
    LaunchedEffect(model.tick, model.npub) { reload() }

    Scaffold(topBar = { BackTopBar(stringResource(R.string.mute), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            FormSection(footer = stringResource(R.string.hide_stranger_links_footer)) {
                ToggleRow(stringResource(R.string.hide_stranger_links), s.hideStrangerLinks) { s.hideStrangerLinks = it; engine.setHideStrangerLinks(it) }
            }
            FormSection(header = stringResource(R.string.add_word)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(word, { word = it }, Modifier.weight(1f), placeholder = { Text(stringResource(R.string.mute_word_hint)) }, singleLine = true)
                    TextButton(enabled = word.isNotBlank() && !busy, onClick = {
                        if (wordLocal || !canPublish) {
                            runCatching { engine.setMutedWordLocal(word, true) }
                            word = ""
                            reload()
                        } else {
                            val value = word
                            update(clearWord = true) { e, session -> e.setMutedWord(session, value, true) }
                        }
                    }) { Text(stringResource(R.string.add)) }
                }
                if (canPublish) {
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        listOf(true to R.string.this_device_only, false to R.string.encrypted_sync).forEachIndexed { i, (v, label) ->
                            SegmentedButton(wordLocal == v, { wordLocal = v }, SegmentedButtonDefaults.itemShape(i, 2)) { Text(stringResource(label)) }
                        }
                    }
                }
            }
            MuteGroup(stringResource(R.string.this_device_only), stringResource(R.string.local_mutes_footer), local, busy,
                unmutePerson = { runCatching { engine.setMutedLocal(it, false) }; reload() },
                unmuteWord = { runCatching { engine.setMutedWordLocal(it, false) }; reload() })
            if (canPublish) {
                failure?.let { FormSection { Text(it, color = MaterialTheme.colorScheme.error) } }
                if (!readable) FormSection { Text(stringResource(R.string.private_mutes_unreadable)) }
                revision?.let { r ->
                    FormSection(footer = stringResource(R.string.public_items_footer)) {
                        TextButton(onClick = { confirming = r }, enabled = !busy) { Text(stringResource(R.string.move_public_to_private)) }
                    }
                }
                MuteGroup(stringResource(R.string.mute_list_nip51), stringResource(R.string.mute_list_footer), list, busy,
                    unmutePerson = { pk -> update { e, session -> e.setMuted(session, pk, false) } },
                    unmuteWord = { w -> update { e, session -> e.setMutedWord(session, w, false) } })
            }
        }
    }
    confirming?.let { id ->
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(stringResource(R.string.move_public_to_private)) },
            text = { Text(stringResource(R.string.move_public_message)) },
            confirmButton = { TextButton(onClick = { confirming = null; update { e, session -> e.migrateMutes(session, id) } }) { Text(stringResource(R.string.move_to_private)) } },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
private fun MuteGroup(title: String, footer: String, l: MuteList, busy: Boolean, unmutePerson: (String) -> Unit, unmuteWord: (String) -> Unit) {
    FormSection(header = title, footer = footer) {
        l.people.forEach { p ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Avatar(p.picture, p.pubkey, p.name, 32.dp, LocalDarkTheme.current)
                Spacer(Modifier.width(10.dp))
                Text(p.name, Modifier.weight(1f), maxLines = 1)
                OutlinedButton(onClick = { unmutePerson(p.pubkey) }, enabled = !busy) { Text(stringResource(R.string.unmute)) }
            }
        }
        l.words.forEach { w ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(Icons.Outlined.TextFields, null, Modifier.size(20.dp))
                Text(w, Modifier.weight(1f))
                OutlinedButton(onClick = { unmuteWord(w) }, enabled = !busy) { Text(stringResource(R.string.unmute)) }
            }
        }
        if (l.people.isEmpty() && l.words.isEmpty()) Text(stringResource(R.string.none_items), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
