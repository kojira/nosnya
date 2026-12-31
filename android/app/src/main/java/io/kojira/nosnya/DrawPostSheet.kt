package io.kojira.nosnya

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.DrawPost
import uniffi.nosnya_core.drawEncode

/**
 * Post sheet: title, caption, tags, who may add to it, and whether it also goes to
 * the timeline as an image with a link (iOS DrawPostSheet). The moving picture is an
 * animated WebP; the still picture a PNG. `posted` gets the drawing's (pubkey, d).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DrawPostSheet(model: AppModel, doc: DrawDocument, close: () -> Unit, posted: (Pair<String, String>?) -> Unit) {
    val s = model.settings
    val scope = rememberCoroutineScope()
    var title by remember { mutableStateOf("") }
    var summary by remember { mutableStateOf("") }
    var tags by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var refused by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<ImageBitmap?>(null) }
    val protection = rememberProtectedChoice(s)
    LaunchedEffect(doc) {
        val d = doc.drawing
        preview = withContext(Dispatchers.Default) { DrawRender.bitmap(d, 540f, pixelSharp = doc.pixelArt, white = true).asImageBitmap() }
    }
    val making = stringResource(R.string.making_animation)
    val preparing = stringResource(R.string.preparing_image)
    val posting = stringResource(R.string.posting)
    val refusedText = stringResource(R.string.anim_refused)
    fun post() {
        busy = true; error = null; refused = false
        val full = doc.drawing
        val d = doc.ownDrawing
        val pixel = doc.pixelArt
        val timeline = s.drawTimeline
        val protected = protection.on
        val anim = timeline && s.drawAnimated && DrawRender.steps(full) > 1
        val server = if (anim) model.animServer else model.blossomServer
        scope.launch {
            try {
                progress = if (anim) making else preparing
                val (url, enc) = withContext(Dispatchers.Default) {
                    val enc = drawEncode(d)
                    // the picture shown is the whole drawing (with what it adds onto)
                    val data = if (anim) DrawAnimation.webp(full, pixel, DrawRender.steps(full) - DrawRender.steps(d)) else DrawAnimation.png(full, pixel)
                    val blob = model.engine.uploadMedia(data, if (anim) "image/webp" else "image/png", server)
                    blob.url to enc
                }
                progress = posting
                val hashtags = tags.split(' ', '　').filter { it.isNotEmpty() }
                val p = DrawPost(doc.id, title, summary, hashtags, s.drawCollab, enc.content, d.width, d.height,
                    d.layers.count { it.visible }.toUInt(), pixel, url, doc.parent, timeline, protected)
                model.read { it.postDrawingWithSong(p, doc.song) }
                posted(model.engine.myPubkey()?.let { it to doc.id })
            } catch (e: Exception) {
                val msg = coreMessage(e)
                if (anim && (msg.contains("not allowed") || msg.contains("type") || msg.contains("（4"))) {
                    error = String.format(refusedText, server.removePrefix("https://"), "WebP", msg)
                    refused = true
                } else error = msg
            }
            progress = null
            busy = false
        }
    }
    ModalBottomSheet({ if (!busy) close() }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(close, enabled = !busy) { Text(stringResource(R.string.give_up)) }
            Text(stringResource(R.string.post_drawing), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            if (busy) CircularProgressIndicator(Modifier.padding(12.dp).size(20.dp), strokeWidth = 2.dp)
            else TextButton(::post) { Text(stringResource(R.string.post), fontWeight = FontWeight.Bold) }
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            Box(Modifier.fillMaxWidth().height(180.dp), contentAlignment = Alignment.Center) {
                preview?.let { Image(it, null, filterQuality = if (doc.pixelArt) FilterQuality.None else FilterQuality.High) } ?: CircularProgressIndicator()
            }
            FormSection(stringResource(R.string.title_and_caption)) {
                OutlinedTextField(title, { title = it }, Modifier.fillMaxWidth(), placeholder = { Text(stringResource(R.string.title_optional)) }, singleLine = true)
                OutlinedTextField(summary, { summary = it }, Modifier.fillMaxWidth(), placeholder = { Text(stringResource(R.string.caption)) }, maxLines = 4)
                OutlinedTextField(tags, { tags = it }, Modifier.fillMaxWidth(), placeholder = { Text(stringResource(R.string.tags_spaced)) }, singleLine = true)
            }
            if (doc.parent.isEmpty()) {
                FormSection(stringResource(R.string.contribution), stringResource(R.string.collab_note)) {
                    ChoiceRows(listOf("follows" to stringResource(R.string.collab_follows), "anyone" to stringResource(R.string.collab_anyone), "none" to stringResource(R.string.collab_none)), s.drawCollab) { s.drawCollab = it }
                }
            } else {
                FormSection { Text(stringResource(R.string.own_layers_note), style = MaterialTheme.typography.bodySmall) }
            }
            val footer = stringResource(if (!s.drawTimeline) R.string.gallery_only else if (s.drawAnimated) R.string.timeline_anim_note else R.string.timeline_still_note)
            FormSection(footer = footer) {
                ToggleRow(stringResource(R.string.show_on_timeline), s.drawTimeline) { s.drawTimeline = it }
                if (s.drawTimeline) {
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        listOf(true to R.string.image_animation, false to R.string.image_finished).forEachIndexed { i, (v, label) ->
                            SegmentedButton(s.drawAnimated == v, { s.drawAnimated = v }, SegmentedButtonDefaults.itemShape(i, 2), icon = {}) { Text(stringResource(label)) }
                        }
                    }
                }
            }
            ProtectedChip(protection.on, enabled = !busy, Modifier.padding(horizontal = 28.dp, vertical = 8.dp)) { protection.on = false }
            progress?.let { p ->
                Row(Modifier.padding(horizontal = 28.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Text(p, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            error?.let { e ->
                FormSection {
                    Text(stringResource(R.string.post_failed), fontWeight = FontWeight.Bold)
                    Text(e, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                    if (refused) TextButton({ s.drawAnimated = false; post() }) { Text(stringResource(R.string.post_still_instead)) }
                }
            }
        }
    }
}
