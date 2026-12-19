package io.kojira.nosnya

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Who or what is reported; `noteId` null reports the person (iOS ReportTarget). */
data class ReportTarget(val pubkey: String, val name: String, val noteId: String?)

/** NIP-56 report types and their labels (iOS ReportSheet.types). */
private val REPORT_TYPES = listOf(
    "spam" to R.string.report_spam, "profanity" to R.string.report_profanity, "nudity" to R.string.report_nudity,
    "illegal" to R.string.report_illegal, "impersonation" to R.string.report_impersonation,
    "malware" to R.string.report_malware, "other" to R.string.report_other,
)

/**
 * NIP-56 report: a reason and an optional comment; offers to mute too (iOS ReportSheet).
 * Presented from the root for `model.reportTarget`.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReportSheetHost(model: AppModel) {
    val target = model.reportTarget ?: return
    val s = model.settings
    var type by remember(target) { mutableStateOf("spam") }
    var comment by remember(target) { mutableStateOf("") }
    var alsoMute by remember(target) { mutableStateOf(true) }
    var error by remember(target) { mutableStateOf<String?>(null) }
    var done by remember(target) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val close = { model.reportTarget = null }

    fun send() {
        runCatching {
            if (target.noteId != null) model.engine.reportNote(target.noteId, target.pubkey, type, comment)
            else model.engine.reportUser(target.pubkey, type, comment)
        }.onFailure { error = coreMessage(it); return }
        if (alsoMute) {
            if (s.muteLocalByDefault) {
                runCatching { model.engine.setMutedLocal(target.pubkey, true) }
            } else {
                scope.launch { error = model.editPrivateMutes { e, session -> e.setMuted(session, target.pubkey, true) } }
            }
        }
        done = true
    }

    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = close) { Text(stringResource(if (done) R.string.close else R.string.cancel)) }
            Text(
                if (target.noteId == null) stringResource(R.string.report_person_title, target.name) else stringResource(R.string.report_post_title),
                Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center, maxLines = 1,
            )
            if (!done) TextButton(onClick = { send() }) { Text(stringResource(R.string.send), fontWeight = FontWeight.Bold) }
            else TextButton(onClick = {}, enabled = false) { Text("") }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            if (done) {
                Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(Icons.Filled.CheckCircle, null, Modifier.size(44.dp), tint = Theme.ok(LocalDarkTheme.current))
                    Text(stringResource(R.string.reported), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 10.dp))
                    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
                    Text(
                        stringResource(R.string.reported_footer), Modifier.padding(top = 10.dp), style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                    )
                }
                return@Column
            }
            FormSection(header = stringResource(R.string.report_reason)) {
                ChoiceRows(REPORT_TYPES.map { (k, label) -> k to stringResource(label) }, type) { type = it }
            }
            FormSection(header = stringResource(R.string.report_details)) {
                OutlinedTextField(comment, { comment = it }, Modifier.fillMaxWidth(), minLines = 2, maxLines = 5)
            }
            FormSection(footer = stringResource(R.string.also_mute_footer)) {
                ToggleRow(stringResource(R.string.also_mute, target.name), alsoMute) { alsoMute = it }
                if (alsoMute) {
                    MenuPickerRow(
                        stringResource(R.string.mute_destination),
                        listOf(false to stringResource(R.string.encrypted_sync), true to stringResource(R.string.this_device_only)),
                        s.muteLocalByDefault,
                    ) { s.muteLocalByDefault = it }
                }
            }
            error?.let { Text(it, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        }
    }
}
