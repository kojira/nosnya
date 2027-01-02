package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.StatusExpiry

private val EmojiSaver = listSaver<List<CustomEmoji>, String>({ list -> list.flatMap { listOf(it.shortcode, it.url, it.set) } }) { saved ->
    saved.chunked(3) { (shortcode, url, set) -> CustomEmoji(shortcode, url, set) }
}

private enum class ExpiryChoice(val label: Int) {
    KEEP(R.string.status_keep),
    NEVER(R.string.status_never),
    HALF_HOUR(R.string.status_half_hour),
    ONE_HOUR(R.string.status_one_hour),
    FOUR_HOURS(R.string.status_four_hours),
    TODAY(R.string.status_today),
}

/** Write, change or clear our NIP-38 general status (iOS StatusEditView). Stays open until it is signed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StatusEditSheet(model: AppModel, close: () -> Unit) {
    val engine = model.engine
    // whose status it is; null while it is read. What was typed survives a rotation
    var pubkey by rememberSaveable { mutableStateOf<String?>(null) }
    var exists by rememberSaveable { mutableStateOf(false) }
    var keepAt by rememberSaveable { mutableStateOf<Long?>(null) }
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val text = field.text
    /** the emoji of the status as it was */
    var emojis by rememberSaveable(stateSaver = EmojiSaver) { mutableStateOf(emptyList()) }
    // the text as it will look; empty without custom emoji
    var preview by rememberSaveable(stateSaver = StatusSegments.Saver) { mutableStateOf(emptyList()) }
    var expiry by rememberSaveable { mutableStateOf(ExpiryChoice.NEVER) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val signingFailed = stringResource(R.string.signing_failed, "%s")

    LaunchedEffect(Unit) {
        if (pubkey != null) return@LaunchedEffect
        runCatching { model.read { it.myStatus() } }.onSuccess { s ->
            field = TextFieldValue(s.text, TextRange(s.text.length))
            emojis = s.emojis
            exists = s.text.isNotEmpty()
            keepAt = s.expires?.toLong()
            expiry = if (s.expires == null) ExpiryChoice.NEVER else ExpiryChoice.KEEP
            pubkey = s.pubkey
        }.onFailure { error = CoreText.localize(coreMessage(it)) }
    }
    OnCoreChange(model, text, emojis) { preview = model.read { it.statusPreview(text, emojis) } }
    // another account: nothing typed for the one before stays
    OnCoreChange(model) { pubkey?.let { if (engine.myPubkey() != it) close() } }

    fun save(newText: String, choice: ExpiryChoice) {
        val owner = pubkey ?: return
        if (busy) return
        busy = true
        error = null
        val ends = when (choice) {
            ExpiryChoice.KEEP -> keepAt?.let { StatusExpiry.Keep(it.toULong()) } ?: StatusExpiry.Never
            ExpiryChoice.NEVER -> StatusExpiry.Never
            ExpiryChoice.HALF_HOUR -> StatusExpiry.HalfHour
            ExpiryChoice.ONE_HOUR -> StatusExpiry.OneHour
            ExpiryChoice.FOUR_HOURS -> StatusExpiry.FourHours
            ExpiryChoice.TODAY -> StatusExpiry.Today
        }
        scope.launch {
            runCatching { model.read { it.saveStatus(owner, newText, ends) } }
                .onSuccess { busy = false; close() }
                .onFailure {
                    busy = false
                    // the remote signer's own error (it is kept, also after others): say it was not signed
                    val refused = engine.signerKind() == "remote" && engine.signingStatus().lastError == coreMessage(it)
                    val message = CoreText.localize(coreMessage(it))
                    error = if (refused) signingFailed.replace("%s", message) else message
                }
        }
    }

    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = close) { Text(stringResource(R.string.stop)) }
            Text(stringResource(R.string.status), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            if (busy) {
                Box(Modifier.width(64.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) }
            } else {
                TextButton(onClick = { save(text, expiry) }, enabled = pubkey != null && text.isNotBlank()) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
            }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            if (busy && model.signing.waiting > 0u) SigningBanner(model, Modifier.padding(horizontal = 16.dp))
            error?.let { Text(it, Modifier.padding(horizontal = 28.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            if (pubkey == null) {
                if (error == null) Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
                return@Column
            }
            FormSection(footer = stringResource(R.string.status_public)) {
                OutlinedTextField(
                    field, { field = it.copy(text = it.text.replace(Regex("[\\r\\n]"), " ")) }, Modifier.fillMaxWidth(),
                    enabled = !busy, singleLine = true, label = { Text(stringResource(R.string.status)) },
                    trailingIcon = { EmojiPaletteButton(model, text, !busy, emojis, onDelete = { field = EmojiPalette.delete(field) }) { field = EmojiPalette.insert(field, it) } },
                )
                if (preview.isNotEmpty()) {
                    Column(Modifier.fillMaxWidth().padding(top = 8.dp).semantics(mergeDescendants = true) {}) {
                        Text(stringResource(R.string.status_preview), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        StatusText(text, preview, style = MaterialTheme.typography.bodySmall, maxLines = 2)
                    }
                }
                ExpiryRow(expiry, keepAt, model.settings, enabled = !busy) { expiry = it }
            }
            if (exists) {
                val clear = stringResource(R.string.status_clear)
                TextButton(onClick = { save("", ExpiryChoice.NEVER) }, Modifier.padding(horizontal = 16.dp).semantics { contentDescription = clear }, enabled = !busy) {
                    Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
}

@Composable
private fun ExpiryRow(chosen: ExpiryChoice, keepAt: Long?, settings: Settings, enabled: Boolean, onPick: (ExpiryChoice) -> Unit) {
    var open by remember { mutableStateOf(false) }
    @Composable
    fun label(c: ExpiryChoice) =
        if (c == ExpiryChoice.KEEP) stringResource(c.label, TimeFormat.absolute((keepAt ?: 0).toULong(), settings)) else stringResource(c.label)
    Box {
        Row(Modifier.fillMaxWidth().clickable(enabled, role = Role.DropdownList) { open = true }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.status_expiry), Modifier.padding(end = 12.dp))
            Text(label(chosen), Modifier.weight(1f), color = MaterialTheme.colorScheme.primary, textAlign = TextAlign.End)
            Icon(Ph.CaretDownFill, null, Modifier.padding(start = 4.dp).size(14.dp), tint = MaterialTheme.colorScheme.primary)
        }
        DropdownMenu(open, { open = false }) {
            ExpiryChoice.entries.filter { it != ExpiryChoice.KEEP || keepAt != null }.forEach { c ->
                DropdownMenuItem({ Text(label(c)) }, { open = false; onPick(c) })
            }
        }
    }
}
