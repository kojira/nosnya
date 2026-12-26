package io.kojira.nosnya

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.DrawingRow
import uniffi.nosnya_core.drawDecode

/** Make a badge, or change the picture, name or description of one (iOS BadgeEditor). */
@Composable
fun BadgeEditorScreen(model: AppModel, making: BadgeMaking, onBack: () -> Unit) {
    // here, not in the form: the photo chosen may arrive after a rotation
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri -> uri?.let(making::photo) }
    LaunchedEffect(making.saved) { if (making.saved) onBack() }
    when (making.step) {
        BadgeStep.Form -> BadgeForm(model, making, { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, onBack)
        BadgeStep.Drawings -> DrawnPictures(model, { making.step = BadgeStep.Form }, making::drawing)
        BadgeStep.Crop -> making.crop?.let { SquareCrop(it, making::endCrop) }
    }
}

@Composable
private fun BadgeForm(model: AppModel, making: BadgeMaking, pickPhoto: () -> Unit, onBack: () -> Unit) {
    var leaving by rememberSaveable { mutableStateOf(false) }
    val back = { if (!making.busy) { if (making.changed) leaving = true else onBack() } }
    BackHandler(enabled = making.busy || making.changed) { back() }
    Scaffold(topBar = {
        BackTopBar(stringResource(if (making.badge == null) R.string.badge_make_title else R.string.badge_edit_title), back) {
            if (making.busy) CircularProgressIndicator(Modifier.padding(horizontal = 16.dp).size(20.dp), strokeWidth = 2.dp)
            else TextButton(onClick = making::save, enabled = making.ready) {
                Text(stringResource(if (making.badge == null) R.string.create else R.string.save), fontWeight = FontWeight.Bold)
            }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding().verticalScroll(rememberScrollState())) {
            BadgeWorkNotice(model, making.busy, making.error)
            Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                PictureChoice(making, pickPhoto)
                OutlinedTextField(making.name, { making.name = it }, Modifier.fillMaxWidth(), enabled = !making.busy, singleLine = true, label = { Text(stringResource(R.string.profile_name)) })
                OutlinedTextField(making.about, { making.about = it }, Modifier.fillMaxWidth(), enabled = !making.busy, minLines = 2, maxLines = 6, label = { Text(stringResource(R.string.badge_description)) })
                if (making.badge != null) Footnote(stringResource(R.string.badge_edit_note))
            }
        }
    }
    if (leaving) AlertDialog(
        onDismissRequest = { leaving = false },
        title = { Text(stringResource(R.string.badge_leave_ask)) },
        confirmButton = { TextButton(onClick = { leaving = false; onBack() }) { Text(stringResource(R.string.discard_changes)) } },
        dismissButton = { TextButton(onClick = { leaving = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun PictureChoice(making: BadgeMaking, pickPhoto: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val label = stringResource(R.string.badge_choose_picture)
    Box {
        Box(
            Modifier.size(140.dp).clickable(!making.busy && !making.reading, role = Role.Button) { open = true }.semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) {
            val picture = making.picture
            when {
                making.reading -> Waiting()
                picture != null -> Image(remember(picture) { picture.asImageBitmap() }, null, Modifier.size(140.dp))
                making.badge != null -> BadgePicture(listOf(making.badge.image, making.badge.thumb), 140.dp)
                else -> Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(28.dp)), contentAlignment = Alignment.Center) {
                    Icon(Ph.Image, null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.primary)
                }
            }
        }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.badge_from_photo)) }, { open = false; pickPhoto() }, leadingIcon = { Icon(Ph.Image, null) })
            DropdownMenuItem({ Text(stringResource(R.string.badge_from_drawing)) }, { open = false; making.step = BadgeStep.Drawings }, leadingIcon = { Icon(Ph.PaintBrush, null) })
        }
    }
}

/** The square part of a picture that becomes the badge. */
@Composable
private fun SquareCrop(doc: PhotoEditDoc, onEnd: (Boolean) -> Unit) {
    BackHandler { onEnd(false) }
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.mode_crop), { onEnd(false) }) {
            TextButton(onClick = { onEnd(true) }) { Text(stringResource(R.string.done_label), fontWeight = FontWeight.Bold) }
        }
    }) { inner -> PhotoCropFrame(doc, doc.photo, Modifier.fillMaxSize().padding(inner)) }
}

/** Our own drawings: drafts and posted ones (iOS DrawnPicturePicker). */
@Composable
private fun DrawnPictures(model: AppModel, onBack: () -> Unit, onChoose: (() -> Drawing?) -> Unit) {
    val found by produceState<Pair<List<String>, List<DrawingRow>>?>(null) {
        value = withContext(Dispatchers.IO) { DrawDrafts.list().map { it.first } to model.engine.drawings("mine", 120u) }
    }
    BackHandler(onBack = onBack)
    Scaffold(topBar = { BackTopBar(stringResource(R.string.badge_drawings), onBack) }) { inner ->
        LazyVerticalGrid(
            GridCells.Adaptive(100.dp), Modifier.fillMaxSize().padding(inner), contentPadding = PaddingValues(16.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            val (drafts, posted) = found ?: return@LazyVerticalGrid
            if (drafts.isEmpty() && posted.isEmpty()) line("none") { Footnote(stringResource(R.string.badge_no_drawings)) }
            items(drafts, key = { "draft:$it" }) { id -> Choice(stringResource(R.string.badge_drawing_draft), { onChoose { DrawDrafts.load(id) } }) { DraftPicture(id) } }
            items(posted, key = { it.id }) { row ->
                Choice(row.title.ifEmpty { stringResource(R.string.untitled) }, { onChoose { drawDecode(row.content) } }) { DrawingThumb(row.content) }
            }
        }
    }
}

@Composable
private fun Choice(label: String, onClick: () -> Unit, picture: @Composable () -> Unit) {
    Box(Modifier.clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest).clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = label }) { picture() }
}

@Composable
private fun DraftPicture(id: String) {
    var img by remember(id) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(id) { img = withContext(Dispatchers.Default) { DrawDrafts.load(id)?.let { DrawRender.bitmap(it, 360f) } } }
    ThumbBox(img)
}
