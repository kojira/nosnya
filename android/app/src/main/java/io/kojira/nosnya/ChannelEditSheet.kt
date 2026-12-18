package io.kojira.nosnya

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.ChannelDetail

/**
 * Create a public chat channel (NIP-28), or edit our own (`editing`: kind 41).
 * The chosen category is labelled (NIP-32) so it shows under 見つける; a new
 * channel is joined (iOS NewChannelView). The icon picker comes with image upload.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChannelEditSheet(model: AppModel, editing: ChannelDetail?, close: () -> Unit, onCreated: (id: String, name: String) -> Unit) {
    // taken once when the screen opens; later updates of the channel do not overwrite the typing
    var name by rememberSaveable { mutableStateOf(editing?.name ?: "") }
    var about by rememberSaveable { mutableStateOf(editing?.about ?: "") }
    var category by rememberSaveable { mutableStateOf(editing?.myCategory ?: "") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var picking by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val engine = model.engine
    val categories = remember { engine.categoriesList() }
    val dark = isSystemInDarkTheme()
    val signingFailed = stringResource(R.string.signing_failed, "%s")
    fun save() {
        busy = true
        error = null
        val picture = editing?.picture ?: ""
        val (n, a, c) = Triple(name.trim(), about, category.ifEmpty { null })
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    if (editing != null) {
                        engine.updateChannel(editing.id, n, a, picture)
                        if (c != editing.myCategory) engine.setChannelCategory(editing.id, c)
                        null
                    } else {
                        engine.createChannel(n, a, picture, c)
                    }
                }
            }.onSuccess { id ->
                busy = false
                close()
                if (id != null) onCreated(id, n)
            }.onFailure {
                busy = false
                // a remote signer refused or did not answer: say it was not signed
                val refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != null
                error = if (refused) signingFailed.replace("%s", coreMessage(it)) else coreMessage(it)
            }
        }
    }
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = close) { Text(stringResource(R.string.stop)) }
            Text(stringResource(if (editing == null) R.string.create_channel else R.string.edit_channel), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            if (busy) {
                Box(Modifier.width(64.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) }
            } else {
                TextButton(onClick = ::save, enabled = name.isNotBlank()) { Text(stringResource(if (editing == null) R.string.create else R.string.save)) }
            }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            FormSection {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    ChannelIcon(editing?.picture?.ifEmpty { null }, editing?.id ?: "new", name.ifEmpty { "?" }, 64.dp, dark)
                    Spacer(Modifier.width(14.dp))
                    OutlinedTextField(name, { name = it }, Modifier.weight(1f), placeholder = { Text(stringResource(R.string.channel_name)) }, singleLine = true, textStyle = MaterialTheme.typography.titleMedium)
                }
                OutlinedTextField(about, { about = it }, Modifier.fillMaxWidth(), placeholder = { Text(stringResource(R.string.channel_about)) }, minLines = 2, maxLines = 5)
            }
            FormSection(footer = stringResource(R.string.category_footer)) {
                Box {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(stringResource(R.string.category))
                        TextButton(onClick = { picking = true }) {
                            Text(if (category.isEmpty()) stringResource(R.string.choose_none) else categoryLabel(category))
                            Icon(Icons.Filled.ArrowDropDown, null)
                        }
                    }
                    DropdownMenu(picking, { picking = false }, Modifier.align(Alignment.TopEnd)) {
                        DropdownMenuItem({ Text(stringResource(R.string.choose_none)) }, { category = ""; picking = false })
                        categories.forEach { c -> DropdownMenuItem({ Text(categoryLabel(c)) }, { category = c; picking = false }) }
                    }
                }
            }
            error?.let { Text(it, Modifier.padding(horizontal = 28.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        }
    }
}
