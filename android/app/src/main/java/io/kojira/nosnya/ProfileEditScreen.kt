package io.kojira.nosnya

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import kotlinx.coroutines.launch
import uniffi.nosnya_core.EditableProfile

/**
 * Edit our kind 0 (iOS ProfileEditView). Fields not shown here are kept as they
 * are. The icon and banner upload as soon as they are picked; 保存 waits for them.
 */
@Composable
fun ProfileEditScreen(model: AppModel, close: () -> Unit) {
    val engine = model.engine
    var p by remember { mutableStateOf(EditableProfile("", "", "", "", "", "", "", "", 0u, 0u, 0u)) }
    var loaded by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var editingStatus by rememberSaveable { mutableStateOf(false) }
    val icon = rememberAttachmentTray()
    val banner = rememberAttachmentTray()
    val uploading = (icon.items + banner.items).any { it.url == null && it.error == null }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val labels = uploadLabels()
    val messages = followMessages()

    LaunchedEffect(Unit) {
        runCatching { model.read { it.myProfileFields() } }.onSuccess { p = it }.onFailure { error = coreMessage(it) }
        loaded = true
    }
    fun picker(tray: AttachmentTray) = { uri: Uri? ->
        if (uri != null) scope.launch { tray.replace(uri, model, context, labels) }
    }
    val pickIcon = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia(), picker(icon))
    val pickBanner = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia(), picker(banner))
    val imageOnly = PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
    fun save() {
        var q = p.copy()
        icon.items.lastOrNull()?.url?.let { q = q.copy(picture = it) }
        banner.items.lastOrNull()?.url?.let { q = q.copy(banner = it) }
        if (q.birthMonth == 0u || q.birthDay == 0u) q = q.copy(birthYear = 0u, birthMonth = 0u, birthDay = 0u)
        busy = true
        error = null
        scope.launch {
            runCatching { model.read { it.updateProfile(q) } }
                .onSuccess { busy = false; close() }
                .onFailure { busy = false; error = messages.of(engine, it) }
        }
    }

    BackHandler(onBack = close)
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.edit_profile), close) {
            TextButton(onClick = ::save, enabled = loaded && !uploading && !busy) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding().verticalScroll(rememberScrollState())) {
            if (busy && engine.signerKind() == "remote") Footnote(stringResource(R.string.awaiting_approval))
            error?.let { Text(it, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            (icon.items + banner.items).firstNotNullOfOrNull { it.error }?.let {
                Text(it, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            if (!loaded) {
                LoadingNote(stringResource(R.string.loading_profile))
                return@Column
            }
            Images(p, icon, banner, onBanner = { pickBanner.launch(imageOnly) }, onIcon = { pickIcon.launch(imageOnly) })
            if (uploading) LoadingNote(stringResource(R.string.uploading_image))
            FormSection(header = stringResource(R.string.profile_name)) {
                Field(p.displayName, stringResource(R.string.display_name)) { p = p.copy(displayName = it) }
                Field(p.name, stringResource(R.string.username), KeyboardType.Ascii) { p = p.copy(name = it) }
            }
            FormSection(header = stringResource(R.string.about)) {
                OutlinedTextField(p.about, { p = p.copy(about = it) }, Modifier.fillMaxWidth(), minLines = 3, maxLines = 12, placeholder = { Text(stringResource(R.string.about)) })
            }
            FormSection {
                Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { editingStatus = true }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.status), Modifier.weight(1f))
                    Icon(Ph.CaretRight, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            FormSection(header = stringResource(R.string.links)) {
                Field(p.website, stringResource(R.string.website), KeyboardType.Uri) { p = p.copy(website = it) }
                Nip05Field(model, p.nip05) { p = p.copy(nip05 = it) }
                Field(p.lud16, stringResource(R.string.lud16_hint), KeyboardType.Email) { p = p.copy(lud16 = it) }
            }
            BirthdaySection(p) { p = it }
        }
    }
    if (editingStatus) StatusEditSheet(model) { editingStatus = false }
}

@Composable
private fun Field(value: String, label: String, keyboard: KeyboardType = KeyboardType.Text, onChange: (String) -> Unit) {
    OutlinedTextField(
        value, onChange, Modifier.fillMaxWidth(), singleLine = true, label = { Text(label) },
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = keyboard == KeyboardType.Text, keyboardType = keyboard),
    )
}

/** Banner with the icon over its corner; tap either to pick a new one. */
@Composable
private fun Images(p: EditableProfile, icon: AttachmentTray, banner: AttachmentTray, onBanner: () -> Unit, onIcon: () -> Unit) {
    val placeholder = MaterialTheme.colorScheme.surfaceContainerHighest
    Box(Modifier.fillMaxWidth().padding(bottom = 44.dp)) {
        Box(Modifier.fillMaxWidth().height(110.dp).background(placeholder).clickable(onClick = onBanner), contentAlignment = Alignment.Center) {
            val preview = banner.items.lastOrNull()?.preview
            when {
                preview != null -> Image(preview.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                p.banner.isNotEmpty() -> AsyncImage(model = p.banner, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                else -> Icon(Ph.Image, stringResource(R.string.banner), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Box(
            Modifier.padding(start = 16.dp).offset(y = 74.dp).size(72.dp).clip(CircleShape).background(placeholder)
                .border(3.dp, MaterialTheme.colorScheme.surface, CircleShape).clickable(onClick = onIcon),
            contentAlignment = Alignment.Center,
        ) {
            val preview = icon.items.lastOrNull()?.preview
            when {
                preview != null -> Image(preview.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                p.picture.isNotEmpty() -> Avatar(p.picture, p.picture, p.displayName, 72.dp, LocalDarkTheme.current)
                else -> Icon(Ph.CameraPlus, stringResource(R.string.profile_icon), tint = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

/** Month and day (each may be なし), then an optional year (iOS birthday pickers). */
@Composable
private fun BirthdaySection(p: EditableProfile, onChange: (EditableProfile) -> Unit) {
    val none = stringResource(R.string.none)
    FormSection(header = stringResource(R.string.birthday), footer = stringResource(R.string.birthday_footer)) {
        NumberMenu(stringResource(R.string.month), p.birthMonth, 12, none) { onChange(p.copy(birthMonth = it)) }
        if (p.birthMonth > 0u) {
            NumberMenu(stringResource(R.string.day), p.birthDay, 31, none) { onChange(p.copy(birthDay = it)) }
            OutlinedTextField(
                if (p.birthYear == 0u) "" else p.birthYear.toString(),
                { t -> onChange(p.copy(birthYear = t.filter(Char::isDigit).take(4).toUIntOrNull() ?: 0u)) },
                Modifier.fillMaxWidth(), singleLine = true, label = { Text(stringResource(R.string.birth_year)) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            )
        }
    }
}

/** "label ... value ▾": 0 is なし, then 1…max. */
@Composable
private fun NumberMenu(label: String, value: UInt, max: Int, none: String, onPick: (UInt) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(Modifier.fillMaxWidth().clickable { open = true }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(label, Modifier.weight(1f))
            Text(if (value == 0u) none else value.toString(), color = MaterialTheme.colorScheme.primary)
        }
        DropdownMenu(open, { open = false }) {
            (0..max).forEach { n ->
                DropdownMenuItem({ Text(if (n == 0) none else n.toString()) }, { open = false; onPick(n.toUInt()) })
            }
        }
    }
}
