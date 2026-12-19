package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Draw
import androidx.compose.material.icons.outlined.GridOn
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** iOS ColorSheet.palette */
val DRAW_BASIC_COLORS = listOf(
    "#000000", "#222222", "#666666", "#aaaaaa", "#ffffff", "#e94560", "#ff6b6b", "#ff9f43", "#ffb648", "#ffe066",
    "#3dd6a3", "#2ecc71", "#4d96ff", "#0abde3", "#8b7cff", "#a55eea", "#f78fb3", "#c8a27c", "#8d5524", "#3c2a21",
)

/** Layers, top first: visibility, opacity, order, delete, add (iOS DrawEditor.layerList). */
@Composable
fun LayerList(model: AppModel, doc: DrawDocument) {
    val me = stringResource(R.string.me)
    Column(Modifier.padding(start = 10.dp, end = 10.dp, bottom = 8.dp).heightIn(max = 220.dp).verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(4.dp)) {
        val layers = doc.drawing.layers
        for (i in layers.indices.reversed()) {
            val l = layers[i]
            val on = i == doc.active
            val base = doc.isBase(i)
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
                    .background(if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else MaterialTheme.colorScheme.surfaceContainerHigh)
                    .border(1.dp, if (on) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(10.dp))
                    .clickable(enabled = !base) { doc.active = i }.padding(horizontal = 6.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (base) Icon(Icons.Outlined.Lock, null, Modifier.padding(10.dp).size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                else IconButton({ doc.toggleVisible(i) }, Modifier.size(36.dp)) {
                    Icon(if (l.visible) Icons.Outlined.Visibility else Icons.Outlined.VisibilityOff, stringResource(R.string.display), Modifier.size(18.dp))
                }
                Icon(if (l.pixels == null) Icons.Outlined.Draw else Icons.Outlined.GridOn, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                val name = if (base) "${l.name}（${layerAuthor(model, l.author, me)}）" else l.name
                Text(name, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, maxLines = 1)
                val count = l.pixels?.let { g -> g.cells.count { it.toInt() != 0 } } ?: l.strokes.count { it.paint.toInt() and 1 == 0 }
                Text("$count", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Box(Modifier.weight(1f))
                if (!base) {
                    Slider(l.opacity, { doc.setOpacity(i, it) }, Modifier.width(80.dp), onValueChangeFinished = doc::opacityDone)
                    IconButton({ doc.moveLayer(i, 1) }, Modifier.size(32.dp), enabled = i < layers.size - 1) { Icon(Icons.Outlined.KeyboardArrowUp, stringResource(R.string.move_up)) }
                    IconButton({ doc.moveLayer(i, -1) }, Modifier.size(32.dp), enabled = i > doc.baseLayers) { Icon(Icons.Outlined.KeyboardArrowDown, stringResource(R.string.move_down)) }
                    IconButton({ doc.deleteLayer(i) }, Modifier.size(32.dp), enabled = layers.size > doc.baseLayers + 1) {
                        Icon(Icons.Outlined.Delete, stringResource(R.string.delete_layer), tint = if (layers.size > doc.baseLayers + 1) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline)
                    }
                }
            }
        }
        if (layers.size - doc.baseLayers < 8) {
            var menu by remember { mutableStateOf(false) }
            val layerName = stringResource(R.string.layer_n, layers.size + 1)
            Box {
                TextButton({ menu = true }) { Icon(Icons.Outlined.Add, null, Modifier.size(16.dp)); Text(stringResource(R.string.add_layer), style = MaterialTheme.typography.bodySmall) }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text(stringResource(R.string.vector_layer)) }, { menu = false; doc.addLayer(layerName) }, leadingIcon = { Icon(Icons.Outlined.Draw, null) })
                    DropdownMenuItem({ Text(stringResource(R.string.pixel_layer)) }, {
                        menu = false
                        doc.addLayer(layerName, layers.firstNotNullOfOrNull { it.pixels }?.size?.toInt() ?: 32)
                    }, leadingIcon = { Icon(Icons.Outlined.GridOn, null) })
                }
            }
        }
    }
}

/** short name for a layer's author: me, a known name, or the first hex (iOS LayerAuthor) */
fun layerAuthor(model: AppModel, short: String, me: String): String {
    if (short.isEmpty()) return ""
    if (model.engine.myPubkey()?.startsWith(short) == true) return me
    return model.engine.nameByPrefix(short) ?: short
}

/** Colours: recent, the palette in use (and the library), basic, and any colour (iOS ColorSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ColorSheet(model: AppModel, doc: DrawDocument, close: () -> Unit) {
    val owner = model.engine.myPubkey() ?: ""
    val book = remember(owner) { PaletteBook(owner) }
    var library by remember { mutableStateOf(false) }
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = library)) {
        if (library) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton({ library = false }) { Text(stringResource(R.string.back)) }
                Text(stringResource(R.string.palette), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            }
            PaletteLibrary(model, book, doc.color, null) { library = false }
            return@ModalBottomSheet
        }
        Column(Modifier.padding(16.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Label(R.string.recent_colors)
            DrawSwatches(doc.recentColors.toList(), doc.color) { doc.color = it; close() }
            TextButton({ library = true }) { Text(stringResource(R.string.palette) + "  ›", style = MaterialTheme.typography.titleSmall) }
            book.active?.takeIf { it.visible(model.engine) }?.let { p ->
                Text(p.name, style = MaterialTheme.typography.labelMedium)
                DrawSwatches(p.colors, doc.color) { doc.color = it; close() }
            }
            Label(R.string.basic_colors)
            DrawSwatches(DRAW_BASIC_COLORS, doc.color) { doc.color = it; close() }
            Label(R.string.more_colors)
            HsvPicker(doc.color) { doc.color = it }
        }
    }
}

@Composable
private fun Label(text: Int) = Text(stringResource(text), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DrawSwatches(colors: List<String>, current: String, pick: (String) -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        colors.forEach { c ->
            val on = c.equals(current, ignoreCase = true)
            Box(Modifier.size(34.dp).clip(CircleShape).background(Color(DrawRender.color(c)))
                .border(if (on) 3.dp else 1.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline, CircleShape)
                .clickable { pick(c) }.semantics { contentDescription = c })
        }
    }
}

/** hue, saturation and brightness sliders with a preview (the system ColorPicker on iOS) */
@Composable
fun HsvPicker(hex: String, change: (String) -> Unit) {
    val hsv = remember(hex) { FloatArray(3).also { android.graphics.Color.colorToHSV(DrawRender.color(hex), it) } }
    var h by remember(hex) { mutableStateOf(hsv[0]) }
    var s by remember(hex) { mutableStateOf(hsv[1]) }
    var v by remember(hex) { mutableStateOf(hsv[2]) }
    fun emit() = change(DrawRender.hex(android.graphics.Color.HSVToColor(floatArrayOf(h, s, v))))
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.size(44.dp).clip(CircleShape).background(Color(android.graphics.Color.HSVToColor(floatArrayOf(h, s, v))))
            .border(1.dp, MaterialTheme.colorScheme.outline, CircleShape))
        Column(Modifier.weight(1f)) {
            Slider(h, { h = it }, valueRange = 0f..360f, onValueChangeFinished = ::emit)
            Slider(s, { s = it }, onValueChangeFinished = ::emit)
            Slider(v, { v = it }, onValueChangeFinished = ::emit)
        }
    }
}
