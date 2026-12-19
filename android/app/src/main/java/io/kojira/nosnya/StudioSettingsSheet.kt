package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import kotlin.math.max

/** The song's title, loop range for listening, tags, publishing loop and collab (iOS StudioEditor settings). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StudioSettingsSheet(s: StudioState, close: () -> Unit) {
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.settings), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                TextButton(close) { Text(stringResource(R.string.done)) }
            }
            OutlinedTextField(s.score.title, { t -> s.edit { it.copy(title = t) } }, Modifier.fillMaxWidth(), label = { Text(stringResource(R.string.song_title)) }, singleLine = true)
            ToggleRow(stringResource(R.string.loop_selected_bars), s.loop) { s.loop = it }
            if (s.loop) {
                val upTo = max(s.bar, s.through)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.through_bar, upTo + 1), Modifier.weight(1f))
                    IconButton({ s.through = upTo - 1 }, enabled = upTo > s.bar) { Icon(Icons.Outlined.Remove, stringResource(R.string.previous_bar)) }
                    IconButton({ s.through = upTo + 1 }, enabled = upTo < s.score.bars - 1) { Icon(Icons.Outlined.Add, stringResource(R.string.next_bar)) }
                }
            }
            OutlinedTextField(s.score.tagText, { t -> s.edit { it.copy(tagText = t) } }, Modifier.fillMaxWidth(), label = { Text(stringResource(R.string.tags_spaced)) },
                singleLine = true, keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false))
            Text(stringResource(R.string.song_tags_note), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            ToggleRow(stringResource(R.string.loop_published), s.score.looping) { v -> s.edit { it.copy(looping = v) } }
            if (s.score.parent == null) ToggleRow(stringResource(R.string.allow_collab), s.score.collab) { v -> s.edit { it.copy(collab = v) } }
            Box(Modifier.padding(top = 4.dp)) {
                Text(stringResource(R.string.studio_settings_note), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}
