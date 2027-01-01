package io.kojira.nosnya

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The photo button of a composer: the system photo picker for photos and videos, up to [AttachmentTray.MAX] in all (iOS AttachButton). */
@Composable
fun AttachButton(model: AppModel, tray: AttachmentTray) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun add(uris: List<Uri>) { if (uris.isNotEmpty()) scope.launch { tray.add(uris, context) } }
    val left = AttachmentTray.MAX - tray.items.size
    // (the contract for several wants at least two)
    val several = remember(left) { PickInOrder(maxOf(2, left)) }
    val pick = rememberLauncherForActivityResult(several) { add(it) }
    val pickOne = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { add(listOfNotNull(it)) }
    val enabled = model.canPost && tray.canAdd
    Box(
        Modifier.size(38.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = stringResource(R.string.attach_photo)) {
                (if (left == 1) pickOne else pick).launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            },
        contentAlignment = Alignment.Center,
    ) {
        val tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = if (enabled) 1f else 0.4f)
        Icon(Ph.Image, stringResource(R.string.attach_photo), Modifier.size(20.dp), tint = tint)
    }
}

/** The picker numbers the picks and returns them in that order, where the system's picker can (iOS selectionBehavior .ordered). */
private class PickInOrder(max: Int) : ActivityResultContracts.PickMultipleVisualMedia(max) {
    // MediaStore.EXTRA_PICK_IMAGES_IN_ORDER, newer than our minSdk; other pickers ignore it
    override fun createIntent(context: Context, input: PickVisualMediaRequest): Intent =
        super.createIntent(context, input).putExtra("android.provider.extra.PICK_IMAGES_IN_ORDER", true)
}

private val THUMB = 84.dp
private val THUMB_GAP = 10.dp

/** Thumbnails above the text field, scrolling sideways; × removes one, also while sending; tap a failed one to try it again (iOS AttachmentStrip). */
@Composable
fun AttachmentStrip(tray: AttachmentTray) {
    if (tray.coverMissing) {
        Text(stringResource(R.string.now_playing_cover_missing), Modifier.padding(horizontal = 14.dp), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (tray.items.isEmpty()) return
    val model = LocalAppModel.current
    val context = LocalContext.current
    val labels = uploadLabels()
    var editing by remember { mutableStateOf<PhotoEditDoc?>(null) }
    var editingFor by remember { mutableStateOf<Attachment?>(null) }
    val scope = rememberCoroutineScope()
    fun edit(a: Attachment) {
        scope.launch {
            val photo = withContext(Dispatchers.IO) { ImageCompressor.decode(context.contentResolver, a.uri, AttachmentTray.EDIT_PX) } ?: return@launch
            if (tray.sending) return@launch
            editingFor = a
            editing = PhotoEditDoc(photo, a.edits)
        }
    }
    val doc = editing
    val target = editingFor
    if (doc != null && target != null) {
        PhotoEditor(doc, onCancel = { editing = null }) { image -> tray.apply(doc, image, target); editing = null }
        // the edits stay, the decoded photo goes
        DisposableEffect(doc) { onDispose { doc.dropPhoto() } }
    }
    val scroll = rememberScrollState()
    val step = with(LocalDensity.current) { (THUMB + THUMB_GAP).roundToPx() }
    // while sending, follow the one being uploaded; afterwards, show the one that failed
    val follow = tray.items.indexOfFirst { if (tray.sending) it.status != null else it.error != null }
    LaunchedEffect(follow, tray.sending) {
        if (follow < 0) return@LaunchedEffect
        val end = (follow + 1) * step - scroll.viewportSize + step / 2
        if (scroll.value > follow * step) scroll.animateScrollTo(follow * step) else if (scroll.value < end) scroll.animateScrollTo(end)
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.horizontalScroll(scroll).padding(start = 14.dp, end = 14.dp, top = 8.dp), horizontalArrangement = Arrangement.spacedBy(THUMB_GAP)) {
            tray.items.forEachIndexed { i, a ->
                key(a) {
                    AttachmentThumb(
                        a, "${i + 1} / ${tray.items.size}", tray.sending, onEdit = { edit(a) },
                        onRetry = { scope.launch { tray.retry(a, model, context, labels) } },
                    ) { tray.remove(a) }
                }
            }
        }
        tray.uploadError?.let {
            Text(it, Modifier.padding(horizontal = 14.dp), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error, maxLines = 2)
        }
    }
}

/** `place`: "3 / 10", read out with what it is doing. */
@Composable
private fun AttachmentThumb(a: Attachment, place: String, sending: Boolean, onEdit: () -> Unit, onRetry: () -> Unit, onRemove: () -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    val failed = a.error != null
    val label = listOfNotNull(place, a.error ?: a.status ?: if (a.url != null) stringResource(R.string.uploaded) else null).joinToString(", ")
    Box {
        Box(
            Modifier.size(THUMB).clip(shape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
                .semantics { contentDescription = label }
                .then(if (failed) Modifier.clickable(role = Role.Button, onClickLabel = stringResource(R.string.try_again), onClick = onRetry) else Modifier),
            contentAlignment = Alignment.Center,
        ) {
            val p = a.preview
            if (p != null) {
                Image(p.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            }
            when {
                a.busy -> Column(
                    Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.45f)),
                    verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CircularProgressIndicator(Modifier.size(20.dp), color = Color.White, strokeWidth = 2.dp)
                    a.status?.let { Text(it, Modifier.clearAndSetSemantics {}, fontSize = 9.sp, fontWeight = FontWeight.Bold, color = Color.White) }
                }
                failed -> Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                    Icon(Ph.ArrowClockwise, null, Modifier.size(26.dp), tint = Color(0xFFFFCC00))
                }
                // waiting for its turn
                sending && a.url == null -> Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.45f)))
            }
            if (a.isVideo && !a.busy) VideoLength(a.seconds, Modifier.align(Alignment.BottomStart))
            if (a.url != null) {
                Icon(
                    Ph.CheckCircleFill, null,
                    Modifier.align(Alignment.BottomEnd).padding(4.dp).size(20.dp).background(Color.White, CircleShape), tint = Theme.ok(false),
                )
            }
        }
        if (!sending && a.editable && !a.busy && !failed) {
            Box(
                Modifier.align(Alignment.BottomStart).padding(4.dp).size(34.dp).clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.65f)).clickable(onClick = onEdit),
                contentAlignment = Alignment.Center,
            ) { Icon(Ph.PencilSimpleFill, stringResource(R.string.photo_edit), Modifier.size(18.dp), tint = Color.White) }
        }
        Icon(
            Ph.XCircleFill, stringResource(R.string.remove_photo),
            Modifier.align(Alignment.TopEnd).offset(6.dp, (-6).dp).size(22.dp).clip(CircleShape).background(Color.White)
                .clickable(role = Role.Button, onClick = onRemove),
            tint = Color.Black.copy(alpha = 0.7f),
        )
    }
}

/** ▶ and the length in the corner of a video thumbnail. */
@Composable
private fun VideoLength(seconds: Double, modifier: Modifier) {
    val s = seconds.toInt()
    Row(
        modifier.padding(4.dp).background(Color.Black.copy(alpha = 0.6f), CircleShape).padding(horizontal = 5.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Ph.PlayFill, null, Modifier.size(11.dp), tint = Color.White)
        if (s > 0) Text("%d:%02d".format(s / 60, s % 60), fontSize = 10.sp, fontWeight = FontWeight.Bold, color = Color.White)
    }
}
