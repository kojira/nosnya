package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.Upload
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

private enum class RelayPage { Status, Editor, Cluster }

/**
 * Which relays we use and whether each one is connected (iOS RelayStatusSheet),
 * from the signal button of any tab. Relay editing and the cluster open inside it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RelayStatusSheet(model: AppModel) {
    if (!model.showRelaySheet) return
    var page by remember { mutableStateOf(RelayPage.Status) }
    val close = { model.showRelaySheet = false }
    ModalBottomSheet(onDismissRequest = close) {
        if (page != RelayPage.Status) BackHandler { page = RelayPage.Status }
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (page != RelayPage.Status) {
                IconButton(onClick = { page = RelayPage.Status }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back)) }
            } else {
                TextButton(onClick = {}, enabled = false) { Text("") }
            }
            val title = when (page) {
                RelayPage.Status -> R.string.relay_connection
                RelayPage.Editor -> R.string.relays
                RelayPage.Cluster -> R.string.cluster
            }
            Text(stringResource(title), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            TextButton(onClick = close) { Text(stringResource(R.string.close)) }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            when (page) {
                RelayPage.Status -> StatusContent(model, openEditor = { page = RelayPage.Editor }, openCluster = { page = RelayPage.Cluster })
                RelayPage.Editor -> RelayListContent(model)
                RelayPage.Cluster -> ClusterContent(model)
            }
        }
    }
}

@Composable
private fun StatusContent(model: AppModel, openEditor: () -> Unit, openCluster: () -> Unit) {
    val info = rememberClusterInfo(model) ?: return
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val live = info.targets.filter { it.state != "gaveup" }
    FormSection {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val name = when {
                info.usingCluster -> "◎ ${info.name}"
                info.status.contains("NIP-65") -> stringResource(R.string.your_relays_nip65)
                else -> stringResource(R.string.default_relays)
            }
            Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.connected_count, live.count { it.state == "connected" }, live.size), color = secondary)
        }
        Text(CoreText.localize(info.status), style = MaterialTheme.typography.bodySmall, color = secondary)
    }
    FormSection(header = stringResource(R.string.relays_in_use)) { live.forEach { RelayRowView(it) } }
    val gaveUp = info.targets.filter { it.state == "gaveup" }
    if (gaveUp.isNotEmpty()) {
        FormSection(header = stringResource(R.string.paused_relays), footer = stringResource(R.string.paused_footer)) {
            gaveUp.forEach { RelayRowView(it) }
            TextButton(onClick = { model.engine.retryRelays() }) { Text(stringResource(R.string.reconnect)) }
        }
    }
    val others = info.relays.filter { it.role != "active" && it.role != "fallback" }
    if (others.isNotEmpty()) FormSection(header = stringResource(R.string.standby_excluded)) { others.forEach { RelayRowView(it) } }
    val unsent = remember(model.tick) { model.engine.unsentCount().toInt() }
    if (unsent > 0) {
        FormSection {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.Upload, null, Modifier.padding(end = 8.dp))
                Text(stringResource(R.string.unsent_count, unsent), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    FormSection {
        NavRow(stringResource(R.string.edit_relays), onClick = openEditor)
        NavRow(stringResource(R.string.cluster_settings), onClick = openCluster)
    }
}
