package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.ProfileRelay

private fun display(url: String) = url.removePrefix("wss://").trim('/')

@Composable
private fun rwText(read: Boolean, write: Boolean): String = stringResource(
    when {
        read && write -> R.string.relay_read_write
        read -> R.string.relay_read
        write -> R.string.relay_write
        else -> R.string.relay_off
    },
)

/**
 * Someone's relays (their NIP-65 list), with whether each is in my list and
 * connected (iOS ProfileRelaysView). Relays can be added to or removed from my
 * list one at a time, after a confirmation. On my own profile the top right
 * opens the relay list editor instead.
 */
@Composable
fun ProfileRelaysScreen(model: AppModel, pubkey: String, isMe: Boolean, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    var relays by remember(pubkey) { mutableStateOf(emptyList<ProfileRelay>()) }
    var confirm by remember { mutableStateOf<ProfileRelay?>(null) }
    // the relay being sent (its row spins)
    var working by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    // bumped after a change, so the list is read again
    var version by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val canEdit = !isMe && model.canPost

    LaunchedEffect(Unit) { model.read { it.fetchMyRelayList() } }
    LaunchedEffect(pubkey, model.tick, version) {
        val l = model.read { it.profileRelays(pubkey) }.orEmpty()
        if (l != relays) relays = l
    }
    fun change(r: ProfileRelay) {
        error = null
        working = r.url
        scope.launch {
            runCatching {
                model.read { if (r.inMine) it.removeMyRelay(r.url) else it.addMyRelay(r.url, r.read, r.write) }
            }.onFailure { error = coreMessage(it) }
            working = null
            version += 1
        }
    }

    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.relays), onBack) {
            if (isMe) IconButton(onClick = { stack.push(PostRoute.EditRelays) }) { Icon(Ph.SlidersHorizontal, stringResource(R.string.edit_relays)) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection(footer = if (canEdit) stringResource(R.string.profile_relays_footer) else null) {
                relays.forEach { r ->
                    ProfileRelayRow(r, isMe, canEdit, working) { confirm = r }
                }
            }
            error?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = 28.dp, vertical = 4.dp))
            }
        }
    }
    confirm?.let { r ->
        val rw = rwText(r.read, r.write)
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text(stringResource(if (r.inMine) R.string.relay_remove_title else R.string.relay_add_title, display(r.url))) },
            text = { Text(if (r.inMine) stringResource(R.string.relay_remove_message) else stringResource(R.string.relay_add_message, rw)) },
            confirmButton = {
                TextButton(onClick = { confirm = null; change(r) }) {
                    Text(
                        stringResource(if (r.inMine) R.string.relay_remove else R.string.relay_add),
                        color = if (r.inMine) MaterialTheme.colorScheme.error else Color.Unspecified,
                    )
                }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
private fun ProfileRelayRow(r: ProfileRelay, isMe: Boolean, canEdit: Boolean, working: String?, onTap: () -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val accent = MaterialTheme.colorScheme.primary
    val connectedLabel = stringResource(if (r.connected) R.string.state_connected else R.string.relay_not_connected)
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(
            Modifier.size(8.dp).background(if (r.connected) Color(0xFF34C759) else secondary.copy(alpha = 0.3f), CircleShape)
                .semantics { contentDescription = connectedLabel },
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(display(r.url), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                val theirs = stringResource(R.string.relay_theirs, rwText(r.read, r.write))
                ReadWrite(r.read, r.write, secondary, Modifier.clearAndSetSemantics { contentDescription = theirs })
                if (r.inMine) {
                    val mine = stringResource(R.string.relay_yours, rwText(r.myRead, r.myWrite))
                    Icon(Ph.CheckCircleFill, stringResource(R.string.relay_in_your_list), Modifier.size(12.dp).semantics { contentDescription = mine }, tint = accent)
                    if (!isMe) ReadWrite(r.myRead, r.myWrite, accent, Modifier.clearAndSetSemantics {})
                }
            }
        }
        if (canEdit) {
            if (working == r.url) {
                CircularProgressIndicator(Modifier.padding(12.dp).size(24.dp), strokeWidth = 2.dp)
            } else {
                IconButton(onClick = onTap, enabled = working == null) {
                    Icon(
                        if (r.inMine) Ph.MinusCircle else Ph.PlusCircle,
                        stringResource(if (r.inMine) R.string.remove_from_my_relays else R.string.add_to_my_relays),
                        Modifier.size(26.dp),
                        tint = if (r.inMine) MaterialTheme.colorScheme.error else accent,
                    )
                }
            }
        }
    }
}

/** ↓ read, ↑ write; the unused one faint. */
@Composable
private fun ReadWrite(read: Boolean, write: Boolean, tint: Color, modifier: Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        Icon(Ph.ArrowDown, null, Modifier.size(12.dp).alpha(if (read) 1f else 0.3f), tint = tint)
        Icon(Ph.ArrowUp, null, Modifier.size(12.dp).alpha(if (write) 1f else 0.3f), tint = tint)
    }
}
