package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Brush
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.DrawingRow
import uniffi.nosnya_core.PublicPalette

/** A posted drawing in a post: its picture; a tap opens the drawing (iOS DrawingCard). */
@Composable
fun DrawingCard(pubkey: String, identifier: String) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val key = "$pubkey:$identifier"
    var row by remember(key) { mutableStateOf<DrawingRow?>(null) }
    LaunchedEffect(key, model.tick) { if (row == null) model.read { it.drawing(pubkey, identifier) }?.let { row = it } }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().card().clickable { actions.openNote("draw:$key") }.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.Brush, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
            Text(stringResource(R.string.vector), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = secondary)
            row?.title?.takeIf { it.isNotEmpty() }?.let { Text(it, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            Spacer(Modifier.weight(1f))
            Icon(Icons.Outlined.PlayCircle, null, Modifier.size(18.dp), tint = secondary)
        }
        val r = row
        if (r != null) DrawingThumb(r.content, Modifier.widthIn(max = 260.dp), side = 480f)
        else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
            Text(stringResource(R.string.loading), style = MaterialTheme.typography.bodySmall, color = secondary)
        }
    }
}

/** A published palette in a post: name, author, colours and "use this palette" (iOS PaletteCard). */
@Composable
fun PaletteCard(pubkey: String, identifier: String, relays: List<String>) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val key = "$pubkey:$identifier"
    var palette by remember(key) { mutableStateOf<PublicPalette?>(null) }
    var choosing by remember { mutableStateOf(false) }
    LaunchedEffect(key) { model.read { it.requestPalette(pubkey, identifier, relays) } }
    LaunchedEffect(key, model.tick) { model.read { it.paletteAt(pubkey, identifier) }?.let { palette = it } }
    Column(Modifier.fillMaxWidth().card().padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val p = palette
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.Palette, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
            Text(p?.name ?: stringResource(R.string.palette), style = if (p != null) MaterialTheme.typography.titleSmall else MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (p != null) {
            Text(p.author, style = MaterialTheme.typography.labelSmall, maxLines = 1)
            PaletteStrip(p.colors)
            OutlinedButton({ choosing = true }) { Text(stringResource(R.string.use_palette)) }
        }
    }
    val p = palette
    if (choosing && p != null) NewDrawingSheet({ choosing = false }) { pixel, grid ->
        choosing = false
        PaletteBook(model.engine.myPubkey() ?: "").select(SavedPalette(p))
        actions.startDrawing(pixel, grid)
    }
}
