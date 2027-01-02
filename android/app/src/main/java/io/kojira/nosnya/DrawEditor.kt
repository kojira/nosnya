package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.drawBudget

/** Opens the document a route asks for (iOS DrawDocument inits and DrawDocument.draft). */
fun openDrawDocument(start: DrawStart, firstLayer: String, addLayer: String): DrawDocument = when (start) {
    is DrawStart.New -> DrawDocument(drawing = DrawDocument.blank(firstLayer, if (start.pixel) start.grid else null)).also { doc ->
        start.song?.let { doc.song = it; DrawDrafts.saveMeta(doc.id, DrawDraftMeta("", 0, it)) }
    }
    is DrawStart.Draft -> {
        val d = DrawDrafts.load(start.id) ?: DrawDocument.blank(firstLayer, null)
        DrawDocument(start.id, d).also { doc ->
            DrawDrafts.meta(start.id)?.let { m -> doc.parent = m.parent; doc.baseLayers = m.baseLayers; doc.song = m.song }
            doc.active = maxOf(d.layers.size - 1, doc.baseLayers)
        }
    }
    is DrawStart.Add -> {
        val pixel = start.base.layers.lastOrNull()?.pixels?.size?.toInt()
        val d = start.base.copy(layers = start.base.layers + DrawDocument.newLayer(addLayer, pixel))
        DrawDocument(drawing = d).also { doc ->
            doc.parent = start.parent
            doc.baseLayers = start.base.layers.size
            doc.active = d.layers.size - 1
            doc.song = start.song
            DrawDrafts.saveMeta(doc.id, DrawDraftMeta(start.parent, doc.baseLayers, start.song))
        }
    }
}

/** The drawing editor: canvas, tools, layers and posting (iOS DrawEditor). */
@Composable
fun DrawEditor(model: AppModel, start: DrawStart, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val context = LocalContext.current
    val firstLayer = stringResource(R.string.layer_n, 1)
    val addLayer = stringResource(R.string.contribution)
    val doc = remember(start) { openDrawDocument(start, firstLayer, addLayer) }
    var showLayers by remember { mutableStateOf(true) }
    var showColors by remember { mutableStateOf(false) }
    var showPost by remember { mutableStateOf(false) }
    var showPlayer by remember { mutableStateOf(false) }
    // budget off the main thread, then the draft file; one at a time, the latest wins
    var saveTick by remember { mutableIntStateOf(0) }
    LaunchedEffect(doc) { doc.onSaved = { saveTick++ } }
    val resources = LocalContext.current.resources
    LaunchedEffect(doc, resources) { doc.words = { id, n -> resources.getString(id, n) } }
    // the draft has the text too, should the app not come back
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { if (doc.text != null) DrawDrafts.save(doc.id, doc.drawingWithText) }
    val leave = {
        val placing = doc.text != null
        if (doc.finishText()) {
            if (placing) DrawDrafts.save(doc.id, doc.drawing)
            onBack()
        }
    }
    BackHandler(enabled = doc.text != null) { if (doc.typingText) doc.endTyping() else leave() }
    LaunchedEffect(doc, saveTick) {
        delay(if (saveTick == 0) 0 else 150)
        val d = doc.drawing
        val own = doc.ownDrawing
        doc.budget = withContext(Dispatchers.Default) { drawBudget(own) }
        withContext(Dispatchers.IO) { DrawDrafts.save(doc.id, d) }
    }
    LaunchedEffect(doc.notice) { if (doc.notice != null) { delay(2500); doc.notice = null } }
    val title = stringResource(if (doc.parent.isNotEmpty()) R.string.contribution else if (doc.pixelArt) R.string.pixel_art else R.string.vector)
    val canPost = model.canPost && (DrawRender.steps(doc.ownDrawing) > 0 || doc.text != null) && doc.budget <= 1f
    Scaffold(topBar = {
        BackTopBar(title, leave) {
            val me = model.engine.myPubkey()
            if (me != null && model.canPost && doc.isOnlyBy(me)) Box {
                var menu by remember { mutableStateOf(false) }
                IconButton({ menu = true }) { Icon(Ph.DotsThreeCircle, stringResource(R.string.more)) }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem(
                        { Text(stringResource(R.string.emoji_from_drawing)) }, { menu = false; if (doc.finishText()) model.emojiScreens.show(EmojiScreen.Make(model, context, me, null, doc.drawing)) },
                        leadingIcon = { Icon(Ph.Smiley, null) }, enabled = DrawRender.steps(doc.drawing) > 0 || doc.text != null,
                    )
                }
            }
            TextButton({ if (doc.finishText()) showPost = true }, enabled = canPost) { Text(stringResource(R.string.post)) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).consumeWindowInsets(inner).imePadding()) {
            doc.song?.let { MixPlayback(model, null, it) }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                DrawCanvas(doc, stringResource(R.string.over_limit), stringResource(R.string.palette_full, DrawDocument.MAX_PALETTE), Modifier.fillMaxSize())
                doc.notice?.let {
                    Surface(Modifier.align(Alignment.TopCenter).padding(top = 8.dp), shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest) {
                        Text(it, Modifier.padding(horizontal = 12.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
                if (doc.typingText) DrawTextInputBar(doc) else Column {
                    DrawToolbar(model, doc, showLayers, { showColors = true }, { if (doc.finishText()) showPlayer = true }) { showLayers = !showLayers }
                    if (showLayers) LayerList(model, doc)
                }
            }
        }
    }
    if (showColors) ColorSheet(model, doc) { showColors = false }
    if (showPlayer) StrokePlayer(doc.drawing) { showPlayer = false }
    if (showPost) DrawPostSheet(model, doc, { showPost = false }) { address ->
        showPost = false
        DrawDrafts.markPosted(doc.id)
        onBack()
        if (address != null) stack.push(PostRoute.Drawing(address.first, address.second))
    }
}

@Composable
private fun DrawToolbar(model: AppModel, doc: DrawDocument, layersShown: Boolean, colors: () -> Unit, play: () -> Unit, layers: () -> Unit) {
    Column(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        BoxWithConstraints { val tool = minOf(38.dp, (maxWidth - 11.dp) / 10); Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(1.dp)) {
            ToolButton(if (doc.activeIsPixel) Ph.StopFill else Ph.PencilSimple, R.string.tool_pen, doc.tool == DrawTool.Pen, modifier = Modifier.width(tool)) { doc.tool = DrawTool.Pen }
            ToolButton(Ph.MagicWand, R.string.tool_eraser, doc.tool == DrawTool.Eraser, modifier = Modifier.width(tool)) { doc.tool = DrawTool.Eraser }
            ToolButton(Ph.PaintBucket, R.string.tool_fill, doc.tool == DrawTool.Fill, modifier = Modifier.width(tool)) { doc.tool = DrawTool.Fill }
            ToolButton(Ph.Eyedropper, R.string.tool_picker, doc.tool == DrawTool.Picker, modifier = Modifier.width(tool)) { doc.tool = DrawTool.Picker }
            ToolButton(Ph.TextT, R.string.tool_text, doc.tool == DrawTool.Text, modifier = Modifier.width(tool)) { doc.tool = DrawTool.Text }
            val colorLabel = stringResource(R.string.ink_color)
            Box(Modifier.width(tool).height(38.dp).clickable(onClickLabel = colorLabel, onClick = colors).semantics { contentDescription = colorLabel }, contentAlignment = Alignment.Center) {
                Box(Modifier.size(26.dp).clip(CircleShape).background(Color(DrawRender.color(doc.color))).border(1.dp, MaterialTheme.colorScheme.outline, CircleShape))
            }
            Spacer(Modifier.weight(1f))
            ToolButton(Ph.ArrowUUpLeft, R.string.undo, false, Modifier.width(tool), doc.canUndo) { doc.undo() }
            ToolButton(Ph.ArrowUUpRight, R.string.redo, false, Modifier.width(tool), doc.canRedo) { doc.redo() }
            ToolButton(Ph.PlayFill, R.string.replay_strokes, false, Modifier.width(tool), DrawRender.steps(doc.drawing) > 0 || doc.text != null, onClick = play)
            ToolButton(Ph.Stack, R.string.layers, layersShown, modifier = Modifier.width(tool), onClick = layers)
        } }
        if (doc.tool == DrawTool.Text) DrawTextControls(model, doc) else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (doc.activeIsPixel) {
                val sizeLabel = stringResource(R.string.pen_size)
                SingleChoiceSegmentedButtonRow(Modifier.width(150.dp).semantics { contentDescription = sizeLabel }) {
                    (1..4).forEach { n -> SegmentedButton(doc.brush == n, { doc.brush = n }, SegmentedButtonDefaults.itemShape(n - 1, 4), icon = {}) { Text("$n") } }
                }
                ToolButton(Ph.GridFour, R.string.grid_lines, doc.showGrid, Modifier.width(38.dp)) { doc.showGrid = !doc.showGrid }
                ToolButton(Ph.FlipHorizontal, R.string.mirror, doc.mirror, Modifier.width(38.dp)) { doc.mirror = !doc.mirror }
                Spacer(Modifier.weight(1f))
                doc.activeLayer?.pixels?.let { g ->
                    Text(stringResource(R.string.colors_used, g.palette.size, DrawDocument.MAX_PALETTE), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            } else {
                BrushPicker(doc)
                Slider(doc.width, { doc.width = it }, Modifier.weight(1f), valueRange = 1f..40f)
                Text("${doc.width.toInt()}", Modifier.width(24.dp), style = MaterialTheme.typography.labelMedium)
            }
        }
        // size budget (100 KB)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val over = doc.budget > 1f
            LinearProgressIndicator({ doc.budget.coerceAtMost(1f) }, Modifier.weight(1f),
                color = if (doc.budget > 0.85f) Theme.warning else MaterialTheme.colorScheme.primary)
            Text(if (over) stringResource(R.string.over_limit) else stringResource(R.string.percent_left, maxOf(0, ((1 - doc.budget) * 100).toInt())),
                style = MaterialTheme.typography.labelSmall, color = if (over) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun ToolButton(icon: ImageVector, label: Int, on: Boolean, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    val text = stringResource(label)
    Box(
        modifier.height(38.dp).clip(RoundedCornerShape(10.dp))
            .background(if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHighest)
            .clickable(enabled = enabled, onClick = onClick).semantics { contentDescription = text },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, null, Modifier.size(20.dp),
            tint = when { on -> MaterialTheme.colorScheme.onPrimary; enabled -> MaterialTheme.colorScheme.onSurface; else -> MaterialTheme.colorScheme.outline })
    }
}

/** the brush menu: each shape's name (iOS BrushSheet) */
@Composable
private fun BrushPicker(doc: DrawDocument) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton({ open = true }) { Text(stringResource(doc.ink.label), maxLines = 1) }
        DropdownMenu(open, { open = false }) {
            InkBrush.entries.forEach { b ->
                DropdownMenuItem({ Text(stringResource(b.label), color = if (b == doc.ink) MaterialTheme.colorScheme.primary else Color.Unspecified) },
                    { doc.ink = b; doc.tool = DrawTool.Pen; open = false })
            }
        }
    }
}
