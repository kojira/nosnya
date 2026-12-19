package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.PublicPalette

/** The creative tab's palette section: the community palettes, each can start a drawing (iOS PublicPaletteGallery). */
@Composable
fun PublicPaletteGallery(model: AppModel, owner: String, startDrawing: () -> Unit) {
    val book = remember(owner) { PaletteBook(owner) }
    LaunchedEffect(book) { book.refresh() }
    PaletteLibrary(model, book, null, startDrawing) {}
}

/**
 * Palettes: mine (on this device), the community's and favorites, with edit, publish,
 * withdraw and share (iOS PaletteLibrary). `startDrawing` set: the community page only.
 */
@Composable
fun PaletteLibrary(model: AppModel, book: PaletteBook, currentColor: String?, startDrawing: (() -> Unit)?, done: () -> Unit) {
    val scope = rememberCoroutineScope()
    var libraryPage by remember { mutableIntStateOf(0) }
    val page = if (startDrawing == null) libraryPage else 1
    var publicRows by remember { mutableStateOf(listOf<PublicPalette>()) }
    var editing by remember { mutableStateOf<SavedPalette?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var sending by remember { mutableStateOf(false) }
    var removal by remember { mutableStateOf<SavedPalette?>(null) }
    var confirm by remember { mutableStateOf<Pair<SavedPalette, Boolean>?>(null) }
    var sharing by remember { mutableStateOf<PublicPalette?>(null) }
    val canPost = book.owner.isNotEmpty() && model.canPost
    var version by remember { mutableStateOf(0uL) }
    LaunchedEffect(model.tick) { version = model.engine.paletteVersion() }
    LaunchedEffect(page) { if (page == 1) model.read { it.requestPalettes() } }
    LaunchedEffect(page, version) { publicRows = model.read { it.publicPalettes() } }
    val rows = when (page) {
        1 -> publicRows.map(::SavedPalette)
        2 -> book.favorites.filter { it.visible(model.engine) }
        else -> book.mine
    }
    val sent = stringResource(R.string.palette_published)
    val withdrawn = stringResource(R.string.palette_withdrawn)
    val failed = stringResource(R.string.send_failed)
    fun publish(p: SavedPalette, withdraw: Boolean) {
        if (sending) return
        sending = true
        scope.launch {
            message = runCatching { model.read { it.publishPalette(book.owner, p.id, p.name, p.colors, withdraw) } }
                .fold({ if (withdraw) withdrawn else sent }, { failed })
            publicRows = model.read { it.publicPalettes() }
            sending = false
        }
    }
    LazyColumn(Modifier.fillMaxWidth(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp, 8.dp, 16.dp, if (startDrawing != null) 96.dp else 16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (startDrawing == null) item(key = "pages") {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                listOf(R.string.my_palettes, R.string.community_palettes, R.string.favorites).forEachIndexed { i, label ->
                    SegmentedButton(libraryPage == i, { libraryPage = i }, SegmentedButtonDefaults.itemShape(i, 3), icon = {}) { Text(stringResource(label), maxLines = 1) }
                }
            }
        }
        if (page == 0 && currentColor != null) item(key = "new") {
            Column {
                TextButton({ editing = SavedPalette(colors = listOf(currentColor)) }) {
                    Icon(Icons.Outlined.Add, null); Text(stringResource(R.string.palette_new_from_color))
                }
                Text(stringResource(R.string.palette_local_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (sending) item(key = "sending") { CircularProgressIndicator(Modifier.padding(8.dp)) }
        message?.let { m -> item(key = "message") { Text(m, style = MaterialTheme.typography.bodySmall) } }
        if (rows.isEmpty()) item(key = "empty") { Text(stringResource(R.string.no_palettes), color = MaterialTheme.colorScheme.onSurfaceVariant) }
        items(rows, key = { it.key }, contentType = { "palette" }) { p ->
            val published = publicRows.firstOrNull { it.identifier == p.id && it.pubkey == (p.source ?: book.owner) }
            PaletteRow(p, page, book.favorites.any { it.key == p.key }, canPost, published != null && canPost, published?.pubkey == book.owner,
                toggle = { book.toggle(p) }, edit = { editing = it }, remove = { removal = p },
                publish = { confirm = p to it }, share = { sharing = published },
                use = { book.select(p); if (startDrawing != null) startDrawing() else done() })
        }
    }
    editing?.let { p ->
        PaletteEditor(p, currentColor ?: p.colors.firstOrNull() ?: "#000000", { editing = null }) { book.save(it); libraryPage = 0; editing = null }
    }
    removal?.let { p ->
        AlertDialog({ removal = null }, title = { Text(stringResource(R.string.palette_remove_title)) }, text = { Text(stringResource(R.string.palette_remove_note)) },
            confirmButton = { TextButton({ book.remove(p); removal = null }) { Text(stringResource(R.string.palette_remove), color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton({ removal = null }) { Text(stringResource(R.string.cancel)) } })
    }
    confirm?.let { (p, withdraw) ->
        AlertDialog({ confirm = null },
            title = { Text(stringResource(if (withdraw) R.string.palette_withdraw_title else R.string.palette_publish_title)) },
            text = { Text(stringResource(if (withdraw) R.string.palette_withdraw_note else R.string.palette_publish_note)) },
            confirmButton = { TextButton({ confirm = null; publish(p, withdraw) }) { Text(stringResource(if (withdraw) R.string.palette_withdraw else R.string.publish)) } },
            dismissButton = { TextButton({ confirm = null }) { Text(stringResource(R.string.cancel)) } })
    }
    sharing?.let { p -> PaletteShareSheet(model, p, book.owner) { sharing = null } }
}

@Composable
private fun PaletteRow(
    p: SavedPalette, page: Int, favorite: Boolean, canPost: Boolean, published: Boolean, mine: Boolean,
    toggle: () -> Unit, edit: (SavedPalette) -> Unit, remove: () -> Unit, publish: (withdraw: Boolean) -> Unit, share: () -> Unit, use: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(p.name, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, maxLines = 2)
                IconButton(toggle) { Icon(if (favorite) Icons.Filled.Star else Icons.Outlined.StarOutline, stringResource(R.string.favorites)) }
                Box {
                    IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, stringResource(R.string.more)) }
                    DropdownMenu(menu, { menu = false }) {
                        val close = { menu = false }
                        if (page == 0) {
                            PaletteMenuItem(stringResource(R.string.edit), close) { edit(p) }
                            if (canPost) PaletteMenuItem(stringResource(R.string.publish), close) { publish(false) }
                            PaletteMenuItem(stringResource(R.string.palette_remove), close, danger = true, f = remove)
                        }
                        PaletteMenuItem(stringResource(R.string.palette_edit_copy), close) { edit(p.copy()) }
                        if (published) {
                            PaletteMenuItem(stringResource(R.string.palette_share), close, f = share)
                            if (mine) PaletteMenuItem(stringResource(R.string.palette_withdraw), close, danger = true) { publish(true) }
                        }
                    }
                }
            }
            p.author?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            PaletteStrip(p.colors)
            OutlinedButton(use) { Text(stringResource(R.string.use_palette)) }
        }
    }
}

/** the colours side by side (iOS PaletteStrip) */
@Composable
fun PaletteStrip(colors: List<String>) {
    Row(Modifier.fillMaxWidth().height(30.dp).clip(RoundedCornerShape(7.dp))
        .border(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.3f), RoundedCornerShape(7.dp)).clearAndSetSemantics {}) {
        colors.take(32).forEach { c -> Spacer(Modifier.weight(1f).height(30.dp).background(Color(DrawRender.color(c)))) }
    }
}

@Composable
private fun PaletteMenuItem(label: String, close: () -> Unit, danger: Boolean = false, f: () -> Unit) {
    DropdownMenuItem({ Text(label, color = if (danger) MaterialTheme.colorScheme.error else Color.Unspecified) }, { close(); f() })
}
