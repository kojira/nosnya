package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** The raw event, selectable, with a copy-all button (iOS EventJSONView). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EventJsonSheet(model: AppModel, id: String, close: () -> Unit) {
    val context = LocalContext.current
    var json by remember(id) { mutableStateOf<String?>(null) }
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(id) { json = model.read { it.eventJson(id) } }
    LaunchedEffect(copied) { if (copied) { delay(1500); copied = false } }
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = close) { Text(stringResource(R.string.close)) }
                Text("JSON", Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                TextButton(onClick = { json?.let { copyText(context, it); copied = true } }, enabled = json != null) {
                    Text(stringResource(if (copied) R.string.copied_done else R.string.copy_all))
                }
            }
            val j = json
            if (j == null) {
                LoadingNote(stringResource(R.string.loading), Modifier.padding(40.dp))
            } else {
                SelectionContainer(Modifier.verticalScroll(rememberScrollState())) {
                    Text(j, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                }
            }
        }
    }
}
