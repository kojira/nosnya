package io.kojira.nosnya

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.Profile

/**
 * Find people to follow by npub, nprofile, NIP-05 or name (iOS FollowSearchSheet).
 * 追加 hands the person to the follow list, which keeps it until 保存.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FollowSearchSheet(model: AppModel, following: Set<String>, onDismiss: () -> Unit, onAdd: (Profile) -> Unit) {
    var query by remember { mutableStateOf("") }
    var token by remember { mutableStateOf<ULong?>(null) }
    var people by remember { mutableStateOf(emptyList<Profile>()) }
    var done by remember { mutableStateOf(true) }
    val added = remember { mutableStateListOf<String>() }
    val focus = LocalFocusManager.current

    fun run() {
        val q = query.trim()
        if (q.isEmpty()) return
        people = emptyList()
        done = false
        token = model.engine.search(q, "people", null)
        focus.clearFocus()
    }
    LaunchedEffect(token, model.tick) {
        val t = token ?: return@LaunchedEffect
        val r = model.read { it.searchPeople(t) }
        if (r.items != people) people = r.items
        done = r.done
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.add_people_title), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.done_label)) }
        }
        OutlinedTextField(
            query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            placeholder = { Text(stringResource(R.string.search)) }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, singleLine = true,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { run() }),
        )
        LazyColumn(Modifier.fillMaxWidth()) {
            if (token == null) item(key = "hint", contentType = "note") { Footnote(stringResource(R.string.add_people_hint)) }
            items(people.filter { !it.isMe }, key = { it.pubkey }, contentType = { "person" }) { p ->
                val on = p.pubkey in following || p.pubkey in added
                PersonRow(p.pubkey, p.name, null, p.picture, p.nip05, model.settings, onClick = {}) {
                    if (on) FilledTonalButton(onClick = {}, enabled = false) { Text(stringResource(R.string.following)) }
                    else Button(onClick = { added.add(p.pubkey); onAdd(p) }) { Text(stringResource(R.string.add)) }
                }
            }
            if (token != null && !done) item(key = "loading", contentType = "note") {
                Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }
        }
    }
}
