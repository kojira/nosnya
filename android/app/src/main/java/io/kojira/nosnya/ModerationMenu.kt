package io.kojira.nosnya

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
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
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch

/** Sends a post again to the relays connected now (iOS BroadcastPost), with a short notice. */
fun broadcastPost(context: Context, model: AppModel, id: String) {
    val message = runCatching { model.engine.broadcastPost(id).toInt() }.fold(
        { n -> if (n == 0) context.getString(R.string.broadcast_none) else context.resources.getQuantityString(R.plurals.broadcast_sent, n, n) },
        { coreMessage(it) },
    )
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

/**
 * Pins my own post to my profile, or takes it off (iOS PinPost). Reads the list from the
 * relays and may wait for a remote signer; the row it was asked from may go meanwhile.
 */
fun pinPost(context: Context, model: AppModel, id: String, pin: Boolean) {
    if (model.engine.signerKind() == "remote") Toast.makeText(context, R.string.awaiting_approval, Toast.LENGTH_SHORT).show()
    MainScope().launch {
        val message = runCatching { model.read { it.setPinned(id, pin) } }.fold(
            { context.getString(if (pin) R.string.pinned_done else R.string.unpinned_done) },
            { pinMessage(context, coreMessage(it)) },
        )
        Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
    }
}

/** The core's messages about pins, in the app's language. */
private fun pinMessage(context: Context, raw: String): String = when (raw) {
    "今のピン留めをリレーで確かめられませんでした。変更は保存していません。もう一度試してください" -> context.getString(R.string.pin_err_not_read)
    "保存している間に、別の端末でピン留めが変わりました。もう一度試してください" -> context.getString(R.string.pin_err_changed)
    "ピン留めの一覧が大きすぎて保存できません" -> context.getString(R.string.pin_err_too_big)
    "この投稿はピン留めできません" -> context.getString(R.string.pin_err_unpinnable)
    else -> raw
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
 * "…" on posts: copy, who reacted, broadcast, bookmark, pin my own, mute (this device or encrypted), report and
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
    var showReactors by remember(noteId) { mutableStateOf(false) }
    val notMe = pubkey != model.engine.myPubkey()
    val canPublish = model.canPost
    Box {
        IconButton(onClick = { open = true }, Modifier.size(LocalPostButtons.current.size)) {
            Icon(Ph.DotsThree, stringResource(R.string.more), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(open, { open = false }) {
            if (text.isNotEmpty()) {
                DropdownMenuItem({ Text(stringResource(R.string.copy)) }, { open = false; copyText(context, text) }, leadingIcon = { Icon(Ph.Copy, null) })
            }
            if (noteId != null) {
                DropdownMenuItem({ Text(stringResource(R.string.reactors_title)) }, { open = false; showReactors = true }, leadingIcon = { Icon(Ph.Users, null) })
            }
            if (noteId != null && model.engine.canBroadcast(noteId)) {
                DropdownMenuItem({ Text(stringResource(R.string.broadcast)) }, { open = false; broadcastPost(context, model, noteId) }, leadingIcon = { Icon(Ph.Broadcast, null) })
            }
            if (noteId != null) BookmarkMenuItem(noteId) { open = false }
            if (noteId != null && model.engine.canPin(noteId)) {
                val pinned = model.engine.isPinned(noteId)
                DropdownMenuItem(
                    { Text(stringResource(if (pinned) R.string.unpin else R.string.pin_to_profile)) },
                    { open = false; pinPost(context, model, noteId, !pinned) },
                    leadingIcon = { Icon(if (pinned) Ph.PushPinSlash else Ph.PushPin, null) },
                )
            }
            if (notMe) {
                DropdownMenuItem({ Text(stringResource(R.string.mute_person, name)) }, { open = false; muteOpen = true }, leadingIcon = { Icon(Ph.SpeakerSlash, null) })
            }
            if (canPublish && notMe) {
                DropdownMenuItem(
                    { Text(stringResource(if (noteId == null) R.string.report_person else R.string.report_post), color = MaterialTheme.colorScheme.error) },
                    { open = false; model.reportTarget = ReportTarget(pubkey, name, noteId) },
                    leadingIcon = { Icon(Ph.WarningOctagon, null, tint = MaterialTheme.colorScheme.error) },
                )
            }
            if (canPublish && !notMe && noteId != null) {
                DropdownMenuItem({ Text(stringResource(R.string.delete_post), color = MaterialTheme.colorScheme.error) }, {
                    open = false
                    confirmDelete = true
                }, leadingIcon = { Icon(Ph.Trash, null, tint = MaterialTheme.colorScheme.error) })
            }
        }
        // the mute submenu (iOS: a nested Menu)
        DropdownMenu(muteOpen, { muteOpen = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.mute_device_only)) }, {
                muteOpen = false
                runCatching { model.engine.setMutedLocal(pubkey, true) }
            }, leadingIcon = { Icon(Ph.DeviceMobile, null) })
            if (canPublish) {
                DropdownMenuItem({ Text(stringResource(R.string.mute_encrypted)) }, {
                    muteOpen = false
                    scope.launch {
                        model.editPrivateMutes { e, session -> e.setMuted(session, pubkey, true) }?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show() }
                    }
                }, leadingIcon = { Icon(Ph.Lock, null) })
            }
        }
    }
    if (showReactors && noteId != null) ReactorsSheet(noteId, null) { showReactors = false }
    if (confirmDelete && noteId != null) DeleteConfirm({ confirmDelete = false }) { deletePost(context, model, noteId) }
}
