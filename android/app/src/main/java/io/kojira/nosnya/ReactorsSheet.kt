package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.ReactionGroup
import uniffi.nosnya_core.Reactor

/** `focus` for the Zaps (a reaction's key always has a "|") */
const val ZAP_FOCUS = "zap"

/** The same text and the same image (two custom emoji may share a shortcode). */
private val ReactionGroup.key: String get() = content + "|" + (url ?: "")

/**
 * Who zapped and who reacted, by reaction (iOS ReactorsView): a tab per reaction plus "All", newest first.
 * `focus` is the reaction long-pressed to open it; tapping a person opens their profile.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReactorsSheet(noteId: String, focus: String?, onDismiss: () -> Unit) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val dark = LocalDarkTheme.current
    val tick = model.tick
    val groups = remember(noteId, tick) { runCatching { model.engine.noteReactors(noteId) }.getOrDefault(emptyList()) }
    val zaps = remember(noteId, tick) { runCatching { model.engine.noteZappers(noteId) }.getOrDefault(emptyList()) }
    var selected by remember { mutableStateOf(focus) }
    if (selected != null && !(selected == ZAP_FOCUS && zaps.isNotEmpty()) && groups.none { it.key == selected }) selected = null
    val shown = remember(groups, selected) {
        groups.filter { selected == null || it.key == selected }
            .flatMap { g -> g.people.map { Triple(g.content, g.url, it) } }
            .sortedByDescending { it.third.createdAt }
    }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(stringResource(R.string.reactors_title), Modifier.fillMaxWidth().padding(bottom = 8.dp), style = MaterialTheme.typography.titleMedium, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        if (groups.isEmpty() && zaps.isEmpty()) {
            Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.reactors_none), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            return@ModalBottomSheet
        }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            ReactorTab(selected == null, { selected = null }) {
                Text(stringResource(R.string.reactors_all, groups.sumOf { it.people.size } + zaps.size), fontSize = 13.sp, fontWeight = FontWeight.Bold)
            }
            if (zaps.isNotEmpty()) {
                ReactorTab(selected == ZAP_FOCUS, { selected = ZAP_FOCUS }) {
                    Icon(Ph.LightningFill, "Zap", Modifier.size(14.dp), tint = Theme.zap(dark))
                    Text("${zaps.size}", fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
            }
            groups.forEach { g ->
                ReactorTab(selected == g.key, { selected = g.key }) {
                    ReactionContent(g.content, g.url, 16.dp)
                    Text("${g.people.size}", fontSize = 13.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
        LazyColumn(Modifier.heightIn(max = 520.dp)) {
            if (zaps.isNotEmpty() && (selected == null || selected == ZAP_FOCUS)) {
                item(key = "zaps") { ZapHeader(zaps) }
                items(zaps, key = { "zap:" + it.id }) { z -> ZapperRow(z, model.settings) { onDismiss(); actions.openProfile(z.pubkey) } }
            }
            items(shown, key = { it.first + "|" + it.third.pubkey }) { (content, url, p) ->
                ReactorRow(p, content, url, dark) { onDismiss(); actions.openProfile(p.pubkey) }
            }
        }
    }
}

@Composable
private fun ReactorTab(selected: Boolean, onClick: () -> Unit, label: @Composable () -> Unit) {
    val dark = LocalDarkTheme.current
    val accent = MaterialTheme.colorScheme.primary
    Row(
        Modifier
            .background(if (selected) Theme.accentBg(dark) else MaterialTheme.colorScheme.surfaceContainerHigh, CircleShape)
            .border(1.dp, if (selected) accent else androidx.compose.ui.graphics.Color.Transparent, CircleShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) { label() }
}

@Composable
private fun ReactorRow(p: Reactor, content: String, url: String?, dark: Boolean, onClick: () -> Unit) {
    val settings = LocalAppModel.current.settings
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Avatar(p.picture, p.pubkey, p.name, 36.dp, dark)
        Column(Modifier.weight(1f)) {
            Text(if (p.mine) stringResource(R.string.reactor_me, p.name) else p.name, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1)
            Text(TimeFormat.absolute(p.createdAt, settings), fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        ReactionContent(content, url, 20.dp)
    }
}
