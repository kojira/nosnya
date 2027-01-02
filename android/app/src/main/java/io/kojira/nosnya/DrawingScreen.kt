package io.kojira.nosnya

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import java.io.File
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.DrawNode
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.DrawingRow
import uniffi.nosnya_core.drawDecode

/**
 * One drawing: the whole picture (with everything it adds onto) drawn in stroke order,
 * its family tree, "add to drawing", a song for it, and copy / share / delete (iOS DrawingView).
 */
@Composable
fun DrawingScreen(model: AppModel, pubkey: String, identifier: String, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val address = "31892:$pubkey:$identifier"
    var row by remember { mutableStateOf<DrawingRow?>(null) }
    var drawing by remember { mutableStateOf<Drawing?>(null) }
    var baseSteps by remember { mutableIntStateOf(0) }
    var total by remember { mutableIntStateOf(0) }
    var pos by remember { mutableDoubleStateOf(0.0) }
    var playing by remember { mutableStateOf(false) }
    var replayRun by remember { mutableIntStateOf(0) }
    var path by remember { mutableStateOf(listOf<DrawingRow>()) }
    var family by remember { mutableStateOf(listOf<DrawNode>()) }
    var version by remember { mutableStateOf("") }
    var canAdd by remember { mutableStateOf(false) }
    var music by remember { mutableStateOf<String?>(null) }
    var mixVersion by remember { mutableStateOf(0uL) }
    var error by remember { mutableStateOf<String?>(null) }
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var tree by remember { mutableStateOf<Pair<String, List<DrawNode>>?>(null) }
    fun replay() { if (!playing && total > 0) { playing = true; replayRun++ } }
    LaunchedEffect(address) { model.read { it.openDrawingFamily(address) } }
    OnCoreChange(model) {
        mixVersion = model.engine.creativeVersion()
        val v = model.engine.drawingFamilyVersion(address)
        if (v == version) return@OnCoreChange
        // the version is kept only once the drawing is read, so a family still arriving is read again
        val r = model.read { it.drawing(pubkey, identifier) } ?: return@OnCoreChange
        val first = row == null
        row = r
        path = model.read { it.drawingPath(address) }
        family = model.read { it.drawingFamily(address) }
        canAdd = model.read { it.canAddToDrawing(address) }
        val (merged, own) = withContext(Dispatchers.Default) { model.engine.drawingMerged(address) to drawDecode(r.content) }
        merged ?: return@OnCoreChange
        version = v
        val changed = drawing?.layers?.size != merged.layers.size
        drawing = merged
        total = DrawRender.steps(merged)
        baseSteps = max(0, total - (own?.let { DrawRender.steps(it) } ?: total))
        if (first || changed) replay() else pos = total.toDouble()
    }
    // the drawings below appear at once; this drawing's strokes are drawn in about 4 s
    LaunchedEffect(replayRun) {
        if (!playing) return@LaunchedEffect
        val start = baseSteps.toDouble()
        pos = start
        for (f in 1..120) { delay(33); pos = start + (total - start) * f / 120 }
        playing = false
    }
    val rowId = row?.id
    LaunchedEffect(rowId) { if (rowId != null) model.read { it.requestMixSources(listOf(rowId)) } }
    LaunchedEffect(rowId, mixVersion) { music = rowId?.let { id -> model.read { it.mixSource(id) } } }
    // what it adds onto is part of the picture
    ShowsPosts { listOfNotNull(row?.id) + path.map { it.id } }
    val drawingsTitle = stringResource(R.string.drawings)
    Scaffold(topBar = {
        BackTopBar(drawingsTitle, onBack) {
            val r = row
            if (r != null) Box {
                IconButton({ menu = true }) { Icon(Ph.DotsThreeCircle, stringResource(R.string.more)) }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text(stringResource(R.string.copy_link)) }, { menu = false; copyText(context, "nostr:" + r.naddr) })
                    drawing?.let { d ->
                        DropdownMenuItem({ Text(stringResource(R.string.share_image)) }, { menu = false; scope.launch { shareDrawing(context, d, r.title.ifEmpty { drawingsTitle }) } })
                    }
                    val me = model.engine.myPubkey()
                    val d = drawing
                    // I drew this and everything it adds onto
                    if (me != null && d != null && model.canPost && path.firstOrNull()?.parent?.isEmpty() == true && path.all { it.pubkey == me }) {
                        DropdownMenuItem(
                            { Text(stringResource(R.string.emoji_from_drawing)) }, { menu = false; model.emojiScreens.show(EmojiScreen.Make(model, context, me, null, d)) },
                            enabled = total > 0,
                        )
                    }
                    if (r.pubkey == me) {
                        DropdownMenuItem({ Text(stringResource(R.string.delete_drawing), color = MaterialTheme.colorScheme.error) }, { menu = false; confirmDelete = true })
                    }
                }
            }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState()).padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            val d = drawing
            Box(
                Modifier.fillMaxWidth().aspectRatio(d?.let { it.width.toFloat() / max(1u, it.height).toFloat() } ?: 1f)
                    .clip(RoundedCornerShape(14.dp)).background(Color.White).clickable { replay() },
                contentAlignment = Alignment.Center,
            ) {
                if (d == null) CircularProgressIndicator()
                else DrawingFrame(d, pos)
            }
            if (total > 0) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TextButton(::replay, enabled = !playing) {
                        Icon(if (playing) Ph.PauseFill else Ph.PlayFill, null)
                        Text(stringResource(if (playing) R.string.playing else R.string.replay_strokes))
                    }
                    Box(Modifier.weight(1f))
                    if (canAdd && d != null) Button({ stack.push(PostRoute.DrawEdit(DrawStart.Add(address, d, music))) }) {
                        Icon(Ph.PlusSquare, null); Text(stringResource(R.string.add_to_drawing), fontWeight = FontWeight.Bold)
                    }
                }
            }
            row?.let { r ->
                music?.let { MixPlayback(model, r.id, it) }
                if (canAdd) TextButton({ model.studio = StudioSession(model.engine.myPubkey() ?: "", StudioDraft(score = StudioScore(scenes = listOf(StudioScene(r.id, 0))))) }) {
                    Text(stringResource(R.string.compose_for_drawing))
                }
                if (r.title.isNotEmpty()) Text(r.title, style = MaterialTheme.typography.titleLarge)
                if (r.summary.isNotEmpty()) Text(r.summary)
                AuthorLine(r.author, r.pubkey, r.picture) { stack.push(PostRoute.Profile(r.pubkey)) }
                Text(TimeFormat.absolute(r.createdAt, model.settings), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                CollabRow(model, r, identifier) { error = it; version = "" }
                if (path.size > 1 || family.size > 1) Lineage(address, path, family, { stack.push(PostRoute.Drawing(it.pubkey, it.identifier)) }) { tree = it }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
    val treeTitle = stringResource(R.string.family_tree)
    tree?.let { (title, nodes) ->
        BranchList(model, title, nodes, title == treeTitle, address, { tree = null }, { tree = null; stack.push(PostRoute.Drawing(it.pubkey, it.identifier)) }) {
            tree = null; stack.push(PostRoute.Profile(it))
        }
    }
    if (confirmDelete) AlertDialog({ confirmDelete = false },
        title = { Text(stringResource(R.string.delete_drawing_title)) }, text = { Text(stringResource(R.string.delete_drawing_note)) },
        confirmButton = {
            TextButton({
                confirmDelete = false
                val r = row ?: return@TextButton
                scope.launch {
                    runCatching { model.read { it.deleteDrawing(r.id, r.identifier) } }.fold({ onBack() }, { error = coreMessage(it) })
                }
            }) { Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton({ confirmDelete = false }) { Text(stringResource(R.string.cancel)) } })
}

/** the drawing fitted in, drawn up to `pos` steps (iOS DrawingFrame) */
@Composable
fun DrawingFrame(d: Drawing, pos: Double) {
    Canvas(Modifier.fillMaxSize()) {
        val s = min(size.width / d.width.toFloat(), size.height / d.height.toFloat())
        val c = drawContext.canvas.nativeCanvas
        c.save()
        c.translate((size.width - d.width.toFloat() * s) / 2, (size.height - d.height.toFloat() * s) / 2)
        c.scale(s, s)
        DrawRender.draw(d, c, pos.toInt(), (pos - floor(pos)).toFloat(), sharp = true)
        c.restore()
    }
}

/** shares the picture as a PNG through the system sheet (iOS ShareLink of DrawRender.image) */
private suspend fun shareDrawing(context: Context, d: Drawing, title: String) {
    val file = withContext(Dispatchers.IO) {
        val dir = File(context.cacheDir, "share").apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val bmp = DrawRender.bitmap(d, 1080f, pixelSharp = true, white = true)
        File(dir, "drawing.png").also { f -> f.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }; bmp.recycle() }
    }
    val uri = FileProvider.getUriForFile(context, context.packageName + ".share", file)
    val send = Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, uri).putExtra(Intent.EXTRA_TITLE, title)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(send, title))
}
