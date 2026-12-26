package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** longest side custom emoji are read at for stamps (smaller ones keep their own size) */
private const val STAMP_PX = 1024

/** The photo editor's three modes (iOS PhotoEditMode). */
enum class PhotoEditMode { Draw, Crop, Stamp }

/**
 * Full-screen photo editor for an attachment (iOS PhotoEditor): draw (pen,
 * eraser, fill, mosaic), crop (free / original / square / ratios, rotate) and
 * emoji stamps, with undo / redo. Done hands back the edited preview; the
 * markup is applied again to the photo at upload size.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhotoEditor(doc: PhotoEditDoc, onCancel: () -> Unit, onDone: (Bitmap) -> Unit) {
    var mode by remember { mutableStateOf(if (doc.tool == PhotoTool.Stamp) PhotoEditMode.Stamp else PhotoEditMode.Draw) }
    var drawTool by remember { mutableStateOf(if (doc.tool == PhotoTool.Stamp) PhotoTool.Pen else doc.tool) }
    var stampMenu by remember { mutableStateOf<Long?>(null) }
    // photo with markup, uncropped, under the crop frame
    var cropImage by remember { mutableStateOf<Bitmap?>(null) }
    // Done was accepted: another tap while the screen closes does nothing
    var finished by remember { mutableStateOf(false) }
    val tooMany = stringResource(R.string.over_limit)
    fun switch(to: PhotoEditMode) {
        if (mode == PhotoEditMode.Stamp) doc.selectedStamp = null
        if (mode == PhotoEditMode.Draw) drawTool = doc.tool
        mode = to
        doc.tool = if (to == PhotoEditMode.Stamp) PhotoTool.Stamp else drawTool
    }
    val settings = LocalAppModel.current.settings
    val context = LocalContext.current
    // of the editor, not of the stamp bar: reading goes on in the other modes
    val scope = rememberCoroutineScope()
    fun chooseStamp(c: ReactionChoice, used: Boolean) {
        scope.launch {
            val ready = doc.chooseStamp(c) { stillPicture(context, it, STAMP_PX) }
            if (ready && used) RecentReactions.noteUsed(settings, c)
        }
    }
    // the last edit ended before the picture was there
    LaunchedEffect(doc) { if (doc.stampLoad == StampLoad.Failed) chooseStamp(doc.stampChoice, false) }
    LaunchedEffect(mode, doc.markup.lines, doc.markup.masks, doc.markup.stamps) {
        if (mode == PhotoEditMode.Crop) cropImage = withContext(Dispatchers.Default) { uncropped(doc) }
    }
    BackHandler(onBack = onCancel)
    Dialog(onCancel, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).safeDrawingPadding()) {
            CenterAlignedTopAppBar(
                title = { Text(stringResource(R.string.photo_edit)) },
                navigationIcon = { TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) } },
                actions = {
                    TextButton(onClick = {
                        if (finished) return@TextButton
                        finished = true
                        doc.selectedStamp = null
                        onDone(doc.markup.export(doc.photo, 1f))
                    }) { Text(stringResource(R.string.done)) }
                },
            )
            Column(Modifier.weight(1f).padding(start = 8.dp, end = 8.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    val modes = listOf(
                        Triple(PhotoEditMode.Draw, Ph.PencilSimple, R.string.mode_draw),
                        Triple(PhotoEditMode.Crop, Ph.Crop, R.string.mode_crop),
                        Triple(PhotoEditMode.Stamp, Ph.Smiley, R.string.mode_stamp),
                    )
                    modes.forEachIndexed { i, (m, icon, label) ->
                        SegmentedButton(
                            selected = mode == m, onClick = { switch(m) }, shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                            icon = { Icon(icon, null) },
                        ) { Text(stringResource(label)) }
                    }
                }
                val area = Modifier.fillMaxWidth().weight(1f)
                when (mode) {
                    PhotoEditMode.Crop -> {
                        val image = cropImage
                        if (image != null) PhotoCropFrame(doc, image, area) else Column(area.background(MaterialTheme.colorScheme.scrim)) {}
                        CropBar(doc)
                    }
                    else -> {
                        PhotoCanvas(doc, tooMany, area) { stampMenu = it }
                        doc.notice?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
                        if (mode == PhotoEditMode.Draw) DrawBar(doc) else StampBar(doc, ::chooseStamp)
                    }
                }
            }
        }
        stampMenu?.let { id ->
            AlertDialog(
                onDismissRequest = { stampMenu = null },
                confirmButton = { TextButton(onClick = { doc.duplicateStamp(id); stampMenu = null }) { Text(stringResource(R.string.duplicate)) } },
                dismissButton = {
                    TextButton(onClick = { doc.deleteStamp(id); stampMenu = null }) {
                        Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.error)
                    }
                },
                title = { Text(stringResource(R.string.mode_stamp)) },
            )
        }
    }
}

/** the photo with mosaics, drawing and stamps, uncropped (at most 1600 px) */
private fun uncropped(doc: PhotoEditDoc): Bitmap {
    val m = doc.markup
    val k = minOf(1f, 1600f / maxOf(m.width, m.height))
    val out = Bitmap.createBitmap(maxOf(1, (m.width * k).toInt()), maxOf(1, (m.height * k).toInt()), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(out)
    canvas.scale(k, k)
    val tiles = HashMap<Float, Bitmap>()
    m.copy(crop = null).paint(doc.photo, canvas, tiles)
    tiles.values.forEach { it.recycle() }
    return out
}
