package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AddCircleOutline
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.PublicPalette

/** Name and colours of a palette on this device (iOS PaletteEditor). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaletteEditor(start: SavedPalette, current: String, close: () -> Unit, save: (SavedPalette) -> Unit) {
    var value by remember { mutableStateOf(start) }
    var editing by remember { mutableStateOf<Int?>(null) }
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(close) { Text(stringResource(R.string.cancel)) }
            Text(stringResource(R.string.palette), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            val name = value.name.trim()
            TextButton({ save(value) }, enabled = name.isNotEmpty() && value.name.toByteArray().size <= 256 && value.colors.isNotEmpty()) { Text(stringResource(R.string.save)) }
        }
        LazyColumn(Modifier.fillMaxWidth(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item(key = "name") { OutlinedTextField(value.name, { value = value.copy(name = it) }, Modifier.fillMaxWidth(), label = { Text(stringResource(R.string.palette_name)) }, singleLine = true) }
            item(key = "strip") { PaletteStrip(value.colors) }
            item(key = "add") {
                TextButton({ value = value.copy(colors = value.colors + current) }, enabled = value.colors.size < 256) {
                    Icon(Icons.Outlined.AddCircleOutline, null)
                    Text(stringResource(R.string.add_current_color), Modifier.weight(1f).padding(start = 8.dp))
                    Box(Modifier.size(24.dp).clip(CircleShape).background(Color(DrawRender.color(current))).border(1.dp, MaterialTheme.colorScheme.outline, CircleShape))
                }
            }
            itemsIndexed(value.colors, key = { i, c -> "$i$c" }) { i, c ->
                Column {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(30.dp).clip(CircleShape).background(Color(DrawRender.color(c))).border(1.dp, MaterialTheme.colorScheme.outline, CircleShape)
                            .clickable { editing = if (editing == i) null else i })
                        Text(c, Modifier.weight(1f).padding(start = 12.dp))
                        fun move(by: Int) {
                            val l = value.colors.toMutableList()
                            l[i] = l[i + by].also { l[i + by] = l[i] }
                            value = value.copy(colors = l)
                        }
                        IconButton({ move(-1) }, enabled = i > 0) { Icon(Icons.Outlined.KeyboardArrowUp, stringResource(R.string.move_up)) }
                        IconButton({ move(1) }, enabled = i < value.colors.size - 1) { Icon(Icons.Outlined.KeyboardArrowDown, stringResource(R.string.move_down)) }
                        IconButton({ editing = null; value = value.copy(colors = value.colors.filterIndexed { k, _ -> k != i }) }) {
                            Icon(Icons.Outlined.Delete, stringResource(R.string.delete), tint = MaterialTheme.colorScheme.error)
                        }
                    }
                    if (editing == i) HsvPicker(c) { h -> value = value.copy(colors = value.colors.mapIndexed { k, o -> if (k == i) h else o }) }
                }
            }
        }
    }
}

/** Posts the published palette's naddr to the timeline or a chat (iOS PaletteShare). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaletteShareSheet(model: AppModel, palette: PublicPalette, owner: String, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    var failed by remember { mutableStateOf(false) }
    val channels = remember { model.engine.joinedChannels() }
    fun post(channel: String?) {
        val text = "nostr:" + palette.naddr
        if (model.engine.myPubkey() != owner) { failed = true; return }
        scope.launch {
            val ok = runCatching { model.read { e -> if (channel != null) e.postMessage(channel, text, null, null) else e.postNote(text, null, null) } }.isSuccess
            if (ok) close() else failed = true
        }
    }
    ModalBottomSheet(close) {
        LazyColumn(Modifier.fillMaxWidth(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item(key = "title") { Text(palette.name, style = MaterialTheme.typography.titleMedium) }
            item(key = "strip") { PaletteStrip(palette.colors) }
            if (failed) item(key = "failed") { Text(stringResource(R.string.send_failed), color = MaterialTheme.colorScheme.error) }
            item(key = "timeline") { TextButton({ post(null) }) { Text(stringResource(R.string.post_to_timeline)) } }
            item(key = "chat") { Text(stringResource(R.string.post_to_chat), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            items(channels.size, key = { channels[it].id }) { i -> TextButton({ post(channels[i].id) }) { Text(channels[i].name) } }
        }
    }
}
