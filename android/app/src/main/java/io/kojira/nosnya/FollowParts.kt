package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Nip05State

/** One person in a follow / follower list (iOS PersonRowLabel); `trailing` holds its button. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun PersonRow(
    pubkey: String, name: String, original: String?, picture: String?, about: String, settings: Settings,
    nip05: String = "", nip05State: Nip05State = Nip05State.UNCHECKED, dimmed: Boolean = false, onLongClick: (() -> Unit)? = null, onClick: () -> Unit, trailing: @Composable RowScope.() -> Unit = {},
) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().combinedClickable(onClick = onClick, onLongClick = onLongClick).padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Avatar(picture, pubkey, name, 40.dp, LocalDarkTheme.current)
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(name, fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (dimmed) secondary else MaterialTheme.colorScheme.onSurface, modifier = Modifier.weight(1f, fill = false))
                    if (original != null && original != name) Text(original, style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 1)
                }
                if (nip05.isNotEmpty()) Nip05Label(nip05, nip05State)
                if (about.isNotEmpty()) Text(about, style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        trailing()
    }
}

/** The filter field over a list of people. */
@Composable
fun PeopleFilter(value: String, onChange: (String) -> Unit) {
    OutlinedTextField(
        value, onChange, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), singleLine = true,
        leadingIcon = { Icon(Ph.MagnifyingGlass, null) }, placeholder = { Text(stringResource(R.string.filter_people)) },
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Text),
    )
}

/** Does any of these fields contain the filter (lower-cased, trimmed)? */
fun matchesFilter(q: String, vararg fields: String?): Boolean = q.isEmpty() || fields.any { it?.lowercase()?.contains(q) == true }

/** A name to show for someone with no profile yet: the start of the npub. */
fun displayName(profileName: String, npub: String): String = profileName.ifEmpty { npub.take(12) + "…" }

/**
 * Profiles are asked for in one batch for the rows that came on screen (300 ms
 * after the first), as iOS FollowListView.appeared.
 */
class ProfileAsker(private val engine: Engine) {
    private val seen = HashSet<String>()
    private val pending = mutableStateListOf<String>()

    fun appeared(pubkey: String, hasName: Boolean) {
        if (!hasName && seen.add(pubkey)) pending.add(pubkey)
    }

    @Composable
    fun Run() {
        val size = pending.size
        LaunchedEffect(size > 0) {
            if (size == 0) return@LaunchedEffect
            delay(300)
            val batch = pending.toList()
            pending.clear()
            engine.requestProfiles(batch)
        }
    }
}

@Composable
fun rememberProfileAsker(engine: Engine) = remember(engine) { ProfileAsker(engine) }

/** Messages for follow edits, resolved in composition (a remote signer's refusal reads as such). */
class FollowMessages(private val signingFailed: String, private val largeDrop: String) {
    fun of(engine: Engine, e: Throwable): String {
        val raw = coreMessage(e)
        val refused = engine.signerKind() == "remote" && engine.signingStatus().lastError != null
        return when {
            raw == LARGE_DROP -> largeDrop
            refused -> signingFailed.replace("%1\$s", raw)
            else -> raw
        }
    }

    fun isLargeDrop(e: Throwable) = coreMessage(e) == LARGE_DROP

    companion object {
        /** the core's message when an edit would shrink the list beyond what was asked */
        const val LARGE_DROP = "フォローが大きく減ります"
    }
}

@Composable
fun followMessages() = FollowMessages(stringResource(R.string.signing_failed), stringResource(R.string.large_drop_title))

/** Our own name for someone (iOS PetnameSheet); empty clears it. */
@Composable
fun PetnameDialog(name: String, current: String, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    var text by remember { mutableStateOf(current) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.petname)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(text, { text = it }, singleLine = true, placeholder = { Text(name) })
                Text(stringResource(R.string.petname_footer), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = { onDone(text.trim()) }) { Text(stringResource(R.string.done_label)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
