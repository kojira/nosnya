package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nosnya_core.MyRelay

/** Offered without typing (iOS RelayListEditor.suggested). */
private val SUGGESTED = listOf("wss://yabu.me/", "wss://r.kojira.io/", "wss://relay-jp.nostr.wirednet.jp/", "wss://nos.lol/", "wss://relay.damus.io/")

private fun display(url: String) = url.removePrefix("wss://").trim('/')

/** Settings → リレー: the relay list editor as a screen. */
@Composable
fun RelayListScreen(model: AppModel, onBack: () -> Unit) {
    Scaffold(topBar = { BackTopBar(stringResource(R.string.edit_relays_title), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) { RelayListContent(model) }
    }
}

/**
 * Edit my relay list (NIP-65, kind 10002; iOS RelayListEditor): each relay is used
 * for reading, writing or both. Saving sends the list to the previous and the new relays.
 */
@Composable
fun ColumnScope.RelayListContent(model: AppModel) {
    val relays = remember { mutableStateListOf<MyRelay>() }
    var original by remember { mutableStateOf(emptyList<MyRelay>()) }
    var loaded by remember { mutableStateOf(false) }
    var hadList by remember { mutableStateOf(false) }
    var newUrl by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var saved by remember { mutableStateOf(false) }
    var reordering by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val readOnly = !model.canPost
    val changed = relays.toList() != original
    val invalid = stringResource(R.string.invalid_relay_url)
    val already = stringResource(R.string.already_added)

    fun load() {
        val l = model.engine.myRelayList()
        hadList = l != null
        relays.clear()
        relays.addAll(l.orEmpty())
        original = relays.toList()
        loaded = true
    }
    fun add() {
        error = null
        val u = model.engine.normalizeRelay(newUrl) ?: run { error = invalid; return }
        if (relays.any { it.url == u }) { error = already; return }
        relays.add(MyRelay(u, read = true, write = true))
        newUrl = ""
    }
    LaunchedEffect(Unit) {
        model.read { it.fetchMyRelayList() }
        load()
        // the newest list may still be on its way
        delay(2000)
        if (relays.toList() == original) load()
    }

    if (!readOnly) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = { reordering = !reordering }) { Text(stringResource(if (reordering) R.string.done else R.string.reorder)) }
            Spacer(Modifier.weight(1f))
            if (saving) {
                CircularProgressIndicator(Modifier.size(24.dp).padding(end = 12.dp))
            } else {
                TextButton(enabled = changed, onClick = {
                    error = null
                    saving = true
                    val list = relays.filter { it.read || it.write }
                    scope.launch {
                        runCatching { model.read { it.saveMyRelayList(list) } }
                            .onSuccess { relays.clear(); relays.addAll(list); original = list; saved = true }
                            .onFailure { error = coreMessage(it) }
                        saving = false
                    }
                }) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
            }
        }
    }
    FormSection(header = stringResource(R.string.your_relays_nip65), footer = stringResource(R.string.relay_list_footer)) {
        if (relays.isEmpty() && loaded) {
            Text(
                stringResource(if (hadList) R.string.relay_list_empty else R.string.no_relay_list_yet),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        relays.toList().forEachIndexed { i, r ->
            key(r.url) {
                val row = @Composable {
                    RelayEditRow(r, readOnly, reordering, onChange = { relays[relays.indexOf(r)] = it }, onMove = { d ->
                        val j = i + d
                        if (j in relays.indices) relays.add(j, relays.removeAt(i))
                    })
                }
                if (readOnly || reordering) {
                    row()
                } else {
                    val state = rememberSwipeToDismissBoxState(confirmValueChange = {
                        if (it == SwipeToDismissBoxValue.EndToStart) relays.remove(r)
                        it == SwipeToDismissBoxValue.EndToStart
                    })
                    SwipeToDismissBox(state, enableDismissFromStartToEnd = false, backgroundContent = {
                        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.error).padding(end = 16.dp), contentAlignment = Alignment.CenterEnd) {
                            Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.onError)
                        }
                    }) { Box(Modifier.background(MaterialTheme.colorScheme.surfaceContainer)) { row() } }
                }
            }
        }
    }
    if (!readOnly) {
        FormSection(header = stringResource(R.string.add_relay)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    newUrl, { newUrl = it }, Modifier.weight(1f), placeholder = { Text("wss://relay.example.com") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { add() }),
                )
                TextButton(onClick = { add() }, enabled = newUrl.isNotBlank()) { Text(stringResource(R.string.add)) }
            }
            val suggestions = SUGGESTED.filter { s -> relays.none { it.url == s } }
            if (suggestions.isNotEmpty()) {
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    suggestions.forEach { s -> OutlinedButton(onClick = { relays.add(MyRelay(s, read = true, write = true)) }) { Text(display(s)) } }
                }
            }
        }
    }
    error?.let { FormSection { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) } }
    val clusterOn = remember(model.tick) { model.engine.clusterInfo().enabled }
    if (clusterOn) {
        FormSection {
            Row {
                Icon(Icons.Outlined.Info, null, Modifier.padding(end = 8.dp).size(18.dp))
                Text(stringResource(R.string.relay_cluster_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    if (saved) {
        AlertDialog(
            onDismissRequest = { saved = false }, confirmButton = { TextButton(onClick = { saved = false }) { Text("OK") } },
            title = { Text(stringResource(R.string.saved)) }, text = { Text(stringResource(R.string.relay_list_saved)) },
        )
    }
}

@Composable
private fun RelayEditRow(r: MyRelay, readOnly: Boolean, reordering: Boolean, onChange: (MyRelay) -> Unit, onMove: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(display(r.url), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                FilterChip(r.read, { onChange(r.copy(read = !r.read)) }, { Text(stringResource(R.string.relay_read)) }, enabled = !readOnly,
                    leadingIcon = { Icon(Icons.Filled.ArrowDownward, null, Modifier.size(16.dp)) })
                FilterChip(r.write, { onChange(r.copy(write = !r.write)) }, { Text(stringResource(R.string.relay_write)) }, enabled = !readOnly,
                    leadingIcon = { Icon(Icons.Filled.ArrowUpward, null, Modifier.size(16.dp)) })
                if (!r.read && !r.write) Text(stringResource(R.string.relay_unused), style = MaterialTheme.typography.labelSmall, color = Color(0xFFFF9500))
            }
        }
        if (reordering) {
            IconButton(onClick = { onMove(-1) }) { Icon(Icons.Filled.ArrowUpward, stringResource(R.string.reorder)) }
            IconButton(onClick = { onMove(1) }) { Icon(Icons.Filled.ArrowDownward, stringResource(R.string.reorder)) }
        }
    }
}
