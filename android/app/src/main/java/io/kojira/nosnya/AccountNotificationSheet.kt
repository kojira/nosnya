package io.kojira.nosnya

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** The bell on a profile (iOS AuthorPushBell): this person's posts, or the settings while push is not working. */
@Composable
fun AuthorPushBell(push: PushNotifications, pubkey: String, openSettings: () -> Unit) {
    var choosing by remember { mutableStateOf(false) }
    val watching = pubkey in push.authors
    val state = stringResource(if (watching) R.string.push_on else R.string.push_off)
    FilledTonalButton(
        onClick = { if (push.confirmed && !push.busy && (watching || push.authors.size < PushRules.AUTHORS_MAX)) choosing = true else openSettings() },
        modifier = Modifier.semantics { stateDescription = state },
    ) {
        Icon(
            if (watching) Ph.BellFill else Ph.Bell, stringResource(R.string.push_account), Modifier.size(18.dp),
            tint = if (watching) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
        )
    }
    if (choosing) AccountNotificationSheet(push.authors[pubkey], { push.setAuthor(pubkey, it) }) { choosing = false }
}

/** `flags`: null is off, bit 1 adds replies, bit 2 public chat (iOS AccountNotificationSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AccountNotificationSheet(flags: Int?, onChange: (Int?) -> Unit, onClose: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(start = 24.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.push_account), Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            IconButton(onClick = onClose) { Icon(Ph.X, stringResource(R.string.close)) }
        }
        HorizontalDivider()
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
            listOf(null to R.string.none, 0 to R.string.push_all_posts, 1 to R.string.push_all_replies).forEach { (replies, label) ->
                val value = replies?.let { ((flags ?: 0) and 1.inv()) or it }
                Row(
                    Modifier.fillMaxWidth().selectable(flags == value, role = Role.RadioButton) { if (flags != value) onChange(value) }.padding(vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(stringResource(label), Modifier.weight(1f))
                    RadioButton(flags == value, null)
                }
            }
            HorizontalDivider(Modifier.padding(bottom = 10.dp))
            ToggleRow(stringResource(R.string.push_include_chat), (flags ?: 0) and 2 != 0, enabled = flags != null) { on ->
                if (flags != null) onChange(if (on) flags or 2 else flags and 2.inv())
            }
        }
    }
}
