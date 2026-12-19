package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.YoRow

/** Yo history (nostr-yo convention): received and sent, newest first (iOS YoListView). */
@Composable
fun YoListScreen(model: AppModel, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val settings = model.settings
    var incoming by rememberSaveable { mutableStateOf(true) }
    var rows by remember { mutableStateOf<List<YoRow>>(emptyList()) }
    LaunchedEffect(Unit) { model.read { it.openYos() } }
    LaunchedEffect(incoming, model.tick) { rows = model.read { it.yos(incoming, 200u) } }
    Scaffold(topBar = { BackTopBar("Yo", onBack) }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner)) {
            item {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    listOf(true to R.string.yo_received, false to R.string.yo_sent).forEachIndexed { i, (v, label) ->
                        SegmentedButton(incoming == v, { incoming = v }, SegmentedButtonDefaults.itemShape(i, 2)) { Text(stringResource(label)) }
                    }
                }
            }
            if (rows.isEmpty()) {
                item {
                    Text(
                        stringResource(if (incoming) R.string.yo_none_received else R.string.yo_none_sent), Modifier.padding(16.dp),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            items(rows, key = { it.id }) { r ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(Modifier.clickable { stack.push(PostRoute.Profile(r.pubkey)) }) {
                        Avatar(r.picture, r.pubkey, r.name, 40.dp, LocalDarkTheme.current)
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(r.name, fontSize = settings.bodySize.sp, fontWeight = FontWeight.Bold, maxLines = 1)
                        Text(TimeFormat.absolute(r.createdAt, settings), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    key(r.id, incoming) { YoButton(r.pubkey, stringResource(if (incoming) R.string.yo_back else R.string.yo_again)) }
                }
                HorizontalDivider()
            }
        }
    }
}
