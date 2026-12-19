package io.kojira.nosnya

import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Settings → クラスタ (iOS ClusterView). */
@Composable
fun ClusterScreen(model: AppModel, onBack: () -> Unit) {
    Scaffold(topBar = { BackTopBar(stringResource(R.string.cluster), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) { ClusterContent(model) }
    }
}

/** The cluster: its state, the members and the settings; also shown inside the relay sheet. */
@Composable
fun ColumnScope.ClusterContent(model: AppModel) {
    val info = rememberClusterInfo(model) ?: return
    val dark = LocalDarkTheme.current
    FormSection {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(info.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text(
                stringResource(if (info.usingCluster) R.string.in_use else R.string.not_in_use), fontSize = 11.sp, fontWeight = FontWeight.Bold,
                color = if (info.usingCluster) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.background(if (info.usingCluster) Theme.accentBg(dark) else MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape)
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            )
        }
        Text(CoreText.localize(info.status), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val header = when {
        info.usingCluster -> R.string.cluster_members
        info.enabled -> R.string.connected_relays
        else -> R.string.connected_relays_list
    }
    FormSection(header = stringResource(header)) { info.relays.forEach { RelayRowView(it) } }
    FormSection(header = stringResource(R.string.settings), footer = stringResource(R.string.cluster_footer)) {
        ToggleRow(stringResource(R.string.use_cluster), info.enabled) {
            model.settings.useCluster = it
            model.engine.setClusterEnabled(it)
            model.bump()
        }
        LabeledRow(stringResource(R.string.connect_count), "3")
        LabeledRow(stringResource(R.string.seed_relay), Uri.parse(info.seed).host ?: info.seed)
        TextButton(onClick = { model.engine.refreshCluster() }) { Text(stringResource(R.string.reload_announcements)) }
    }
}
