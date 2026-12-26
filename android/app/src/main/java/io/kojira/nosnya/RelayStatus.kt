package io.kojira.nosnya

import android.net.Uri
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.ClusterInfo
import uniffi.nosnya_core.RelayRow

/** The relays we send and receive on (active or fallback). */
val ClusterInfo.targets: List<RelayRow> get() = relays.filter { it.role == "active" || it.role == "fallback" }

/** The cluster / relay state, re-read on every change (iOS: clusterInfo on model.tick). */
@Composable
fun rememberClusterInfo(model: AppModel): ClusterInfo? {
    var info by remember { mutableStateOf<ClusterInfo?>(null) }
    OnCoreChange(model) {
        val n = model.read { it.clusterInfo() }
        if (n != info) info = n
    }
    return info
}

/**
 * Four-bar "signal strength" of the relay connections, top right of each tab
 * (iOS SignalButton): the share of target relays connected. While nothing is
 * connected yet but it is trying, the bars sweep like a phone searching for signal.
 * Tapping opens the relay connection screen.
 */
@Composable
fun SignalButton(model: AppModel) {
    val info = rememberClusterInfo(model)
    val targets = info?.targets.orEmpty()
    // relays that stopped retrying do not count against the bars
    val live = targets.filter { it.state != "gaveup" }
    val total = if (live.isEmpty()) targets.size else live.size
    val connected = targets.count { it.state == "connected" }
    val level = when {
        total == 0 -> 0
        connected == total -> 4
        connected == 0 -> 0
        else -> maxOf(1, connected * 4 / total)
    }
    val searching = level == 0 && (targets.any { it.state == "connecting" } || targets.isEmpty())
    val label = stringResource(R.string.relay_connection_count, connected, total)
    IconButton(onClick = { model.showRelaySheet = true }, Modifier.semantics { contentDescription = label }) {
        SignalBars(level, searching)
    }
}

@Composable
private fun SignalBars(level: Int, searching: Boolean) {
    val dark = LocalDarkTheme.current
    var sweep by remember { mutableIntStateOf(0) }
    LaunchedEffect(searching) {
        while (searching) { delay(350); sweep = (sweep + 1) % 5 }
    }
    val dim = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.25f)
    Row(Modifier.size(26.dp, 22.dp).padding(bottom = 2.dp), horizontalArrangement = Arrangement.spacedBy(2.5.dp), verticalAlignment = Alignment.Bottom) {
        repeat(4) { i ->
            val color = when {
                searching -> if (i < sweep) Theme.ok(dark).copy(alpha = 0.55f) else dim
                i >= level -> dim
                level == 4 -> Theme.ok(dark)
                level >= 2 -> Theme.zap(dark)
                else -> Color.Red
            }
            val h by animateFloatAsState((6 + i * 4).toFloat(), label = "bar")
            Box(Modifier.width(4.dp).height(h.dp).background(color, RoundedCornerShape(1.5.dp)))
        }
    }
}

/**
 * Which relays are in use and why, or that they are being replaced (iOS ClusterStatusText).
 * `announce`: TalkBack says what it became once that is decided.
 */
@Composable
fun ClusterStatusText(info: ClusterInfo, announce: Boolean = false) {
    // turning it off can be decided before a "switching" state was ever read
    val enabledBefore = remember { info.enabled }
    var switchedBefore by remember { mutableStateOf(false) }
    val switched = switchedBefore || info.switching || info.enabled != enabledBefore
    LaunchedEffect(switched) { switchedBefore = switched }
    val color = MaterialTheme.colorScheme.onSurfaceVariant
    val text = if (info.switching) stringResource(R.string.relays_switching) else CoreText.localize(info.status)
    // only this is spoken, not a status that changes later without a switch (iOS too)
    val decided = remember(info.switching, info.enabled) { text }
    // one node for both states: TalkBack speaks a live region when its description changes
    Row(
        Modifier.clearAndSetSemantics {
            contentDescription = text
            if (announce && switched && !info.switching && text == decided) liveRegion = LiveRegionMode.Polite
        },
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        if (info.switching) CircularProgressIndicator(Modifier.size(12.dp), color = color, strokeWidth = 1.5.dp)
        Text(text, style = MaterialTheme.typography.bodySmall, color = color)
    }
}

/** One relay: state dot, host, note / connect time, load bar and role (iOS RelayRowView). */
@Composable
fun RelayRowView(r: RelayRow) {
    val dark = LocalDarkTheme.current
    val dot = when (r.state) {
        "connected" -> Theme.ok(dark)
        "connecting" -> Theme.zap(dark)
        else -> if (r.role == "busy") Theme.zap(dark) else Color.Gray
    }
    val label = when (r.role) {
        "active", "fallback" -> stringResource(
            when (r.state) {
                "connected" -> R.string.state_connected
                "connecting" -> R.string.state_connecting
                "gaveup" -> R.string.state_paused
                else -> R.string.state_waiting
            },
        )
        "standby" -> stringResource(R.string.role_standby)
        "busy" -> stringResource(R.string.role_busy)
        else -> stringResource(R.string.role_excluded)
    }
    val detail = listOfNotNull(r.note.ifEmpty { null }?.let(CoreText::localize), r.connectMs?.let { "${it}ms" }).joinToString(" · ")
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(9.dp).background(dot, CircleShape))
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(Uri.parse(r.url).host ?: r.url, maxLines = 1)
            if (detail.isNotEmpty()) Text(detail, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
        r.load?.let { l ->
            LinearProgressIndicator(
                { l.toInt() / 100f }, Modifier.width(44.dp).padding(end = 6.dp),
                color = if (l.toInt() >= 80) Theme.zap(dark) else Theme.ok(dark),
            )
        }
        Text(
            label, fontSize = 11.sp, fontWeight = FontWeight.Bold,
            modifier = Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 3.dp),
        )
    }
}
