package io.kojira.nosnya

import android.content.Intent
import android.widget.Toast
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.Report
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Profile

/** ⋮ on a profile: copy keys, JSON, petname, mute / unmute, report and share (iOS ProfileView toolbar menu). */
@Composable
fun ProfileMenu(model: AppModel, p: Profile, showJson: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    val messages = followMessages()
    val share = stringResource(R.string.share)
    fun editSynced(mute: Boolean) {
        scope.launch {
            model.editPrivateMutes { e, session -> e.setMuted(session, p.pubkey, mute) }?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show() }
            model.bump()
        }
    }
    IconButton(onClick = { open = true }) { Icon(Icons.Outlined.MoreVert, stringResource(R.string.more)) }
    DropdownMenu(open, { open = false }) {
        DropdownMenuItem({ Text(stringResource(R.string.copy_npub)) }, { open = false; copyText(context, p.npub) })
        DropdownMenuItem({ Text(stringResource(R.string.copy_hex)) }, { open = false; copyText(context, p.pubkey) })
        p.eventId?.let { id -> DropdownMenuItem({ Text(stringResource(R.string.view_profile_json)) }, { open = false; showJson(id) }) }
        if (!p.isMe && p.followedByMe && model.canPost) {
            DropdownMenuItem({ Text(stringResource(R.string.petname)) }, { open = false; naming = true })
        }
        if (!p.isMe) {
            HorizontalDivider()
            val state = remember(model.tick, open) { model.engine.muteState(p.pubkey) }
            if (state == "local" || state == "both") {
                DropdownMenuItem({ Text(stringResource(R.string.unmute_device)) }, {
                    open = false; runCatching { model.engine.setMutedLocal(p.pubkey, false) }; model.bump()
                }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.VolumeUp, null) })
            } else {
                DropdownMenuItem({ Text(stringResource(R.string.mute_device_only)) }, {
                    open = false; runCatching { model.engine.setMutedLocal(p.pubkey, true) }; model.bump()
                }, leadingIcon = { Icon(Icons.Outlined.PhoneAndroid, null) })
            }
            if (model.canPost) {
                if (state == "synced" || state == "both") {
                    DropdownMenuItem({ Text(stringResource(R.string.remove_from_mute_list)) }, { open = false; editSynced(false) },
                        leadingIcon = { Icon(Icons.AutoMirrored.Outlined.VolumeUp, null) })
                } else {
                    DropdownMenuItem({ Text(stringResource(R.string.mute_encrypted)) }, { open = false; editSynced(true) },
                        leadingIcon = { Icon(Icons.Outlined.Lock, null) })
                }
                DropdownMenuItem({ Text(stringResource(R.string.report_person), color = MaterialTheme.colorScheme.error) },
                    { open = false; model.reportTarget = ReportTarget(p.pubkey, p.name, null) },
                    leadingIcon = { Icon(Icons.Outlined.Report, null, tint = MaterialTheme.colorScheme.error) })
            }
        }
        DropdownMenuItem({ Text(share) }, {
            open = false
            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "nostr:" + p.npub), share))
        })
    }
    if (naming) {
        PetnameDialog(p.profileName.ifEmpty { p.name }, p.petname ?: "", onDismiss = { naming = false }) { name ->
            naming = false
            scope.launch {
                runCatching { model.read { it.setPetname(p.pubkey, name) } }
                    .onFailure { Toast.makeText(context, messages.of(model.engine, it), Toast.LENGTH_SHORT).show() }
                model.bump()
            }
        }
    }
}
