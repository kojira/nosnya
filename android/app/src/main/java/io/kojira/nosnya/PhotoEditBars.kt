package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage

/** iOS ColorSheet.palette */
private val BASIC_COLORS = listOf(
    0xFF000000, 0xFF222222, 0xFF666666, 0xFFAAAAAA, 0xFFFFFFFF, 0xFFE94560, 0xFFFF6B6B, 0xFFFF9F43, 0xFFFFB648, 0xFFFFE066,
    0xFF3DD6A3, 0xFF2ECC71, 0xFF4D96FF, 0xFF0ABDE3, 0xFF8B7CFF, 0xFFA55EEA, 0xFFF78FB3, 0xFFC8A27C, 0xFF8D5524, 0xFF3C2A21,
).map { it.toInt() }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DrawBar(doc: PhotoEditDoc) {
    var colors by remember { mutableStateOf(false) }
    var brushes by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            ToolButton(doc, PhotoTool.Pen, Ph.PencilSimple, R.string.tool_pen)
            ToolButton(doc, PhotoTool.Eraser, Ph.MagicWand, R.string.tool_eraser)
            ToolButton(doc, PhotoTool.Fill, Ph.PaintBucket, R.string.tool_fill)
            ToolButton(doc, PhotoTool.Mosaic, Ph.GridNine, R.string.tool_mosaic)
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Box(
                    Modifier.size(26.dp).clip(CircleShape).background(Color(doc.color))
                        .border(1.dp, MaterialTheme.colorScheme.outline, CircleShape)
                        .clickable(onClickLabel = stringResource(R.string.ink_color)) { colors = true },
                )
            }
            UndoButtons(doc)
        }
        if (doc.tool == PhotoTool.Mosaic) {
            LabeledSlider(R.string.ink_width, doc.mosaicWidth, 8f..300f) { doc.mosaicWidth = it }
            LabeledSlider(R.string.block_size, doc.blockSize, 6f..90f, steps = 27) { doc.blockSize = it }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box {
                    val brushLabel = stringResource(R.string.brush)
                    OutlinedButton(onClick = { brushes = true }, Modifier.semantics { contentDescription = brushLabel }) { Text(stringResource(doc.ink.label)) }
                    DropdownMenu(brushes, { brushes = false }) {
                        InkBrush.entries.forEach { b ->
                            DropdownMenuItem({ Text(stringResource(b.label), fontWeight = if (b == doc.ink) FontWeight.Bold else null) }, onClick = {
                                doc.ink = b
                                doc.tool = PhotoTool.Pen
                                brushes = false
                            })
                        }
                    }
                }
                Slider(doc.width, { doc.width = it }, Modifier.weight(1f).padding(start = 8.dp), valueRange = 1f..100f)
            }
        }
    }
    if (colors) {
        ModalBottomSheet(onDismissRequest = { colors = false }) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.recent_colors), style = MaterialTheme.typography.labelMedium)
                Swatches(doc.recentColors.toList()) { doc.color = it; colors = false }
                Text(stringResource(R.string.basic_colors), style = MaterialTheme.typography.labelMedium)
                Swatches(BASIC_COLORS) { doc.color = it; colors = false }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Swatches(colors: List<Int>, onPick: (Int) -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        colors.forEach { c ->
            Box(Modifier.size(36.dp).clip(CircleShape).background(Color(c)).border(1.dp, MaterialTheme.colorScheme.outline, CircleShape).clickable { onPick(c) })
        }
    }
}

@Composable
private fun LabeledSlider(label: Int, value: Float, range: ClosedFloatingPointRange<Float>, steps: Int = 0, onChange: (Float) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(label), style = MaterialTheme.typography.bodySmall)
        Slider(value, onChange, Modifier.weight(1f).padding(start = 8.dp), valueRange = range, steps = steps)
    }
}

@Composable
private fun RowScope.ToolButton(doc: PhotoEditDoc, tool: PhotoTool, icon: ImageVector, label: Int) {
    val on = doc.tool == tool
    Box(
        Modifier.weight(1f).padding(2.dp).clip(RoundedCornerShape(8.dp))
            .background(if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.22f) else Color.Transparent)
            .clickable { doc.tool = tool }.padding(vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, stringResource(label)) }
}

@Composable
private fun RowScope.UndoButtons(doc: PhotoEditDoc) {
    IconButton(onClick = doc::undo, Modifier.weight(1f), enabled = doc.canUndo) { Icon(Ph.ArrowUUpLeft, stringResource(R.string.undo)) }
    IconButton(onClick = doc::redo, Modifier.weight(1f), enabled = doc.canRedo) { Icon(Ph.ArrowUUpRight, stringResource(R.string.redo)) }
}

/** recent emoji first, then everyday ones; the chosen one is always there (iOS stampChoices) */
@Composable
fun StampBar(doc: PhotoEditDoc, choose: (ReactionChoice, used: Boolean) -> Unit) {
    val model = LocalAppModel.current
    var more by remember { mutableStateOf(false) }
    val strip = rememberScrollState()
    val recent = RecentReactions.read(model.settings.recentReactions).map { if (it.isCustom) it else ReactionChoice(it.label) }
    val listed = (recent + EmojiCatalog.FREQUENT.map { ReactionChoice(it) }).distinct().take(24)
    val choices = if (doc.stampChoice in listed) listed else listOf(doc.stampChoice) + listed
    // the chosen one stays in sight (it moves to the front once it counts as used)
    val at = choices.indexOf(doc.stampChoice)
    val cell = with(LocalDensity.current) { STAMP_CELL.roundToPx() }
    LaunchedEffect(at, doc.stampChoice) {
        if (at * cell < strip.value) strip.animateScrollTo(at * cell)
        else if ((at + 1) * cell > strip.value + strip.viewportSize) strip.animateScrollTo((at + 1) * cell - strip.viewportSize)
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f).horizontalScroll(strip)) {
                choices.forEach { c -> key(c) { StampChoiceButton(c, c == doc.stampChoice, doc.stampLoad) { choose(c, false) } } }
            }
            IconButton(onClick = { more = true }) { Icon(Ph.PlusCircle, stringResource(R.string.more_emoji)) }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(
                    when (doc.stampLoad) {
                        StampLoad.Loading -> R.string.loading
                        StampLoad.Failed -> R.string.could_not_load
                        StampLoad.Ready -> if (doc.selectedStamp == null) R.string.stamp_hint_place else R.string.stamp_hint_edit
                    },
                ),
                Modifier.weight(2f).semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, minLines = 2, maxLines = 2,
            )
            doc.selectedStamp?.let { id ->
                IconButton(onClick = { doc.deleteStamp(id) }) {
                    Icon(Ph.Trash, stringResource(R.string.delete), tint = MaterialTheme.colorScheme.error)
                }
            }
            UndoButtons(doc)
        }
    }
    if (more) {
        EmojiPicker(onDismiss = { more = false }) { c ->
            choose(if (c.isCustom) c else ReactionChoice(c.label), true)
            more = false
        }
    }
}

private val STAMP_CELL = 44.dp

/** One emoji of the stamp bar; the chosen custom one shows that its picture is being read, or ↻ to read it again. */
@Composable
private fun StampChoiceButton(c: ReactionChoice, chosen: Boolean, load: StampLoad, onClick: () -> Unit) {
    val name = c.content.trim(':')
    val state = when {
        !chosen || load == StampLoad.Ready -> null
        load == StampLoad.Loading -> stringResource(R.string.loading)
        else -> stringResource(R.string.could_not_load)
    }
    Box(
        Modifier.size(STAMP_CELL).clip(RoundedCornerShape(8.dp))
            .background(if (chosen) MaterialTheme.colorScheme.primary.copy(alpha = 0.22f) else Color.Transparent)
            .selectable(chosen, role = Role.RadioButton, onClick = onClick)
            .clearAndSetSemantics {
                contentDescription = name
                selected = chosen
                role = Role.RadioButton
                state?.let { stateDescription = it }
                onClick { onClick(); true }
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.alpha(if (state == null) 1f else 0.35f)) {
            if (c.url != null) AsyncImage(c.url, null, Modifier.size(32.dp)) else Text(c.label, fontSize = 26.sp)
        }
        if (state != null) {
            if (load == StampLoad.Loading) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
            else Icon(Ph.ArrowClockwise, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.error)
        }
    }
}

@Composable
fun CropBar(doc: PhotoEditDoc) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            CropAspect.entries.forEach { a ->
                Text(
                    a.label?.let { stringResource(it) } ?: a.text.orEmpty(),
                    Modifier.clip(CircleShape)
                        .background(if (doc.cropAspect == a) MaterialTheme.colorScheme.primary.copy(alpha = 0.25f) else MaterialTheme.colorScheme.surfaceContainerHighest)
                        .clickable { doc.chooseCropAspect(a) }.padding(horizontal = 12.dp, vertical = 6.dp),
                    style = MaterialTheme.typography.labelLarge,
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = doc::turnCrop, Modifier.weight(1f)) { Icon(Ph.ArrowCounterClockwise, stringResource(R.string.rotate)) }
            TextButton(onClick = doc::resetCrop, Modifier.weight(1f), enabled = doc.markup.crop != null || doc.cropAspect != CropAspect.Free) {
                Text(stringResource(R.string.reset))
            }
            UndoButtons(doc)
        }
    }
}
