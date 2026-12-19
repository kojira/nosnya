package io.kojira.nosnya

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.Report
import androidx.compose.material.icons.outlined.CellTower
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Sends a post again to the relays connected now (iOS BroadcastPost), with a short notice. */
fun broadcastPost(context: Context, model: AppModel, id: String) {
    val message = runCatching { model.engine.broadcastPost(id).toInt() }.fold(
        { n -> if (n == 0) context.getString(R.string.broadcast_none) else context.resources.getQuantityString(R.plurals.broadcast_sent, n, n) },
        { coreMessage(it) },
    )
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

/** Deletes my post or message (NIP-09; iOS DeletePost.run). */
fun deletePost(context: Context, model: AppModel, id: String) {
    runCatching { model.engine.deleteEvent(id) }.onFailure {
        Toast.makeText(context, context.getString(R.string.delete_failed, coreMessage(it)), Toast.LENGTH_SHORT).show()
    }
}

/** The confirmation before deleting my post (iOS DeletePost dialog). */
@Composable
fun DeleteConfirm(onDismiss: () -> Unit, onDelete: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.delete_post)) },
        text = { Text(stringResource(R.string.delete_note_footer)) },
        confirmButton = { TextButton(onClick = { onDismiss(); onDelete() }) { Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.error) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/**
 * "…" on posts: copy, broadcast, mute (this device or encrypted), report and
 * delete my own (iOS ModerationMenu).
 */
@Composable
fun ModerationMenu(pubkey: String, name: String, noteId: String?, text: String) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var muteOpen by remember { mutableStateOf(false) }
    var confirmDelete by rememberSaveable { mutableStateOf(false) }
    val notMe = pubkey != model.engine.myPubkey()
    val canPublish = model.canPost
    Box {
        IconButton(onClick = { open = true }, Modifier.size(32.dp)) {
            Icon(Icons.Outlined.MoreHoriz, stringResource(R.string.more), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(open, { open = false }) {
            if (text.isNotEmpty()) {
                DropdownMenuItem({ Text(stringResource(R.string.copy)) }, { open = false; copyText(context, text) }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) })
            }
            if (noteId != null && model.engine.canBroadcast(noteId)) {
                DropdownMenuItem({ Text(stringResource(R.string.broadcast)) }, { open = false; broadcastPost(context, model, noteId) }, leadingIcon = { Icon(Icons.Outlined.CellTower, null) })
            }
            if (notMe) {
                DropdownMenuItem({ Text(stringResource(R.string.mute_person, name)) }, { open = false; muteOpen = true }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.VolumeOff, null) })
            }
            if (canPublish && notMe) {
                DropdownMenuItem(
                    { Text(stringResource(if (noteId == null) R.string.report_person else R.string.report_post), color = MaterialTheme.colorScheme.error) },
                    { open = false; model.reportTarget = ReportTarget(pubkey, name, noteId) },
                    leadingIcon = { Icon(Icons.Outlined.Report, null, tint = MaterialTheme.colorScheme.error) },
                )
            }
            if (canPublish && !notMe && noteId != null) {
                DropdownMenuItem({ Text(stringResource(R.string.delete_post), color = MaterialTheme.colorScheme.error) }, {
                    open = false
                    confirmDelete = true
                }, leadingIcon = { Icon(Icons.Outlined.Delete, null, tint = MaterialTheme.colorScheme.error) })
            }
        }
        // the mute submenu (iOS: a nested Menu)
        DropdownMenu(muteOpen, { muteOpen = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.mute_device_only)) }, {
                muteOpen = false
                runCatching { model.engine.setMutedLocal(pubkey, true) }
            }, leadingIcon = { Icon(Icons.Outlined.PhoneAndroid, null) })
            if (canPublish) {
                DropdownMenuItem({ Text(stringResource(R.string.mute_encrypted)) }, {
                    muteOpen = false
                    scope.launch {
                        model.editPrivateMutes { e, session -> e.setMuted(session, pubkey, true) }?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show() }
                    }
                }, leadingIcon = { Icon(Icons.Outlined.Lock, null) })
            }
        }
    }
    if (confirmDelete && noteId != null) DeleteConfirm({ confirmDelete = false }) { deletePost(context, model, noteId) }
}
