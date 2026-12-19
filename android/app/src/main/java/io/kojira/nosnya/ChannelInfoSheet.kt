package io.kojira.nosnya

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.outlined.AddCircleOutline
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material.icons.automirrored.outlined.Label
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.ChannelDetail

/** Channel details (NIP-28 kind 40 + newest kind 41) with its ids to copy or share (iOS ChannelInfoSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChannelInfoSheet(model: AppModel, channelId: String, status: String?, onToggleJoin: () -> Unit, close: () -> Unit) {
    var detail by remember { mutableStateOf<ChannelDetail?>(null) }
    var editing by remember { mutableStateOf<ChannelDetail?>(null) }
    var copied by remember { mutableStateOf<String?>(null) }
    var curation by remember { mutableStateOf(false) }
    var curationStatus by remember { mutableStateOf<String?>(null) }
    // not while the edit screen is open: it keeps the values it was opened with
    LaunchedEffect(model.tick, editing) { if (editing == null) detail = model.read { it.channelDetail(channelId) } }
    LaunchedEffect(copied) { if (copied != null) { kotlinx.coroutines.delay(2000); copied = null } }
    val canAct = model.canPost
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            val d = detail
            // only the creator may publish a kind 41
            if (canAct && d != null && d.creator == model.engine.myPubkey()) {
                IconButton(onClick = { editing = d }) { Icon(Icons.Outlined.Edit, stringResource(R.string.edit_channel)) }
            } else {
                Spacer(Modifier.width(48.dp))
            }
            Text(stringResource(R.string.channel_details), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            TextButton(onClick = close) { Text(stringResource(R.string.close)) }
        }
        val d = detail
        if (d == null) {
            Row(Modifier.fillMaxWidth().padding(32.dp), horizontalArrangement = Arrangement.Center) { CircularProgressIndicator() }
        } else {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
                Header(d, model.settings)
                InfoSection(d)
                if (d.relays.isNotEmpty()) {
                    FormSection(header = stringResource(R.string.relays)) {
                        d.relays.forEach { SelectionContainer { Text(it, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) } }
                    }
                }
                IdSection(d) { copied = it }
                if (canAct) {
                    FormSection(header = stringResource(R.string.actions), footer = curationStatus ?: status) {
                        ActionRow(
                            if (d.joined) Icons.Outlined.RemoveCircleOutline else Icons.Outlined.AddCircleOutline,
                            stringResource(if (d.joined) R.string.leave_channel else R.string.join_channel),
                        ) { onToggleJoin(); detail = model.engine.channelDetail(channelId) }
                        Box {
                            ActionRow(Icons.AutoMirrored.Outlined.Label, stringResource(R.string.set_category) + " / " + stringResource(R.string.report)) { curation = true }
                            DropdownMenu(curation, { curation = false }) {
                                ChannelCurationItems(model, channelId, d.myCategory, onStatus = { curationStatus = it }) {
                                    curation = false
                                    detail = model.engine.channelDetail(channelId)
                                }
                            }
                        }
                    }
                }
            }
        }
        copied?.let {
            Text(stringResource(R.string.copied, it), Modifier.fillMaxWidth().padding(8.dp), textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
        }
    }
    editing?.let { e -> ChannelEditSheet(model, e, close = { editing = null }) { _, _ -> } }
}

@Composable
private fun Header(d: ChannelDetail, settings: Settings) {
    val dark = LocalDarkTheme.current
    Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        ChannelIcon(d.picture.ifEmpty { null }, d.id, d.name, 88.dp, dark)
        SelectionContainer {
            Text(d.name.ifEmpty { stringResource(R.string.no_name) }, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
        }
        if (d.nsfw || d.joined) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                if (d.joined) Badge(stringResource(R.string.mode_joined), Icons.Filled.CheckCircle, MaterialTheme.colorScheme.primary)
                if (d.nsfw) Badge(stringResource(R.string.adult), Icons.Filled.Warning, Theme.warning)
            }
        }
        if (d.aboutSegments.isNotEmpty()) {
            Column(Modifier.fillMaxWidth()) {
                InlineText(d.aboutSegments, settings.bodySize - 1, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary)
            }
        }
    }
}

@Composable
private fun Badge(text: String, icon: ImageVector, color: Color) {
    Row(
        Modifier.background(color.copy(alpha = 0.15f), CircleShape).padding(horizontal = 9.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(icon, null, Modifier.size(14.dp), tint = color)
        Text(text, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = color)
    }
}

@Composable
private fun InfoSection(d: ChannelDetail) {
    val dark = LocalDarkTheme.current
    FormSection(header = stringResource(R.string.info)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.created_by), Modifier.weight(1f))
            Avatar(d.creatorPicture, d.creator, d.creatorName, 22.dp, dark)
            Spacer(Modifier.width(6.dp))
            Text(d.creatorName, color = MaterialTheme.colorScheme.primary, maxLines = 1)
        }
        LabeledRow(stringResource(R.string.created_at), TimeFormat.dateTime(d.createdAt))
        d.updatedAt?.let { LabeledRow(stringResource(R.string.updated_at), TimeFormat.dateTime(it)) }
        LabeledRow(stringResource(R.string.category), d.category?.let { categoryLabel(it) } ?: stringResource(R.string.none))
        d.myCategory?.let { LabeledRow(stringResource(R.string.my_category), categoryLabel(it)) }
        LabeledRow(stringResource(R.string.message_count), if (d.messageCountMore) "${d.messageCount}+" else "${d.messageCount}")
    }
}

@Composable
private fun IdSection(d: ChannelDetail, onCopied: (String) -> Unit) {
    val context = LocalContext.current
    FormSection(header = "ID", footer = stringResource(R.string.nevent_footer)) {
        listOf("nevent" to d.nevent, "note" to d.note, "hex" to d.id).forEach { (kind, value) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(kind, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(value, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                IconButton(onClick = { copyText(context, value); onCopied(kind) }) {
                    Icon(Icons.Outlined.ContentCopy, stringResource(R.string.copy_id, kind), tint = MaterialTheme.colorScheme.primary)
                }
            }
        }
        val share = stringResource(R.string.share)
        ActionRow(Icons.Outlined.Share, share) {
            val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "nostr:" + d.nevent)
            context.startActivity(Intent.createChooser(send, share))
        }
    }
}

@Composable
private fun ActionRow(icon: ImageVector, label: String, onClick: () -> Unit) {
    TextButton(onClick = onClick) {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(label)
    }
}
