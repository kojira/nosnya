package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.NowPlayingSong
import uniffi.nosnya_core.nowPlayingField
import uniffi.nosnya_core.nowPlayingText

/** Settings → なうプレ: the ♪ button, its text and the cover, and the songs on the profile (iOS NowPlayingSettingsView). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun NowPlayingSettingsScreen(model: AppModel, onBack: () -> Unit) {
    val s = model.settings
    val first = stringResource(R.string.now_playing_format)
    val current = nowPlayingFormat(s)
    var format by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue(current, TextRange(current.length))) }
    // the first format is not stored: it follows the display language
    fun change(to: TextFieldValue) {
        format = to
        s.nowPlayingFormat = if (to.text == first) "" else to.text
    }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.now_playing), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding().verticalScroll(rememberScrollState())) {
            FormSection(footer = stringResource(R.string.now_playing_footer)) {
                ToggleRow(stringResource(R.string.now_playing_show), s.nowPlayingButton) { s.nowPlayingButton = it }
                ToggleRow(stringResource(R.string.now_playing_cover), s.nowPlayingCover) { s.nowPlayingCover = it }
            }
            MusicStatusSection(model)
            FormSection(header = stringResource(R.string.now_playing_text)) {
                OutlinedTextField(format, ::change, Modifier.fillMaxWidth(), placeholder = { Text(first) }, maxLines = 5)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(R.string.now_playing_title to "{title}", R.string.now_playing_artist to "{artist}", R.string.now_playing_album to "{album}").forEach { (label, field) ->
                        AssistChip(
                            onClick = {
                                val at = format.selection
                                val put = nowPlayingField(field, format.text.substring(0, at.min))
                                change(TextFieldValue(format.text.replaceRange(at.min, at.max, put), TextRange(at.min + put.length)))
                            },
                            label = { Text(stringResource(label)) },
                        )
                    }
                }
                TextButton(onClick = { change(TextFieldValue(first, TextRange(first.length))) }, enabled = s.nowPlayingFormat.isNotEmpty()) { Text(stringResource(R.string.now_playing_reset)) }
            }
            FormSection(header = stringResource(R.string.preview)) {
                Text(nowPlayingText(current, NowPlayingSong(stringResource(R.string.now_playing_sample_title), stringResource(R.string.now_playing_sample_artist), stringResource(R.string.now_playing_sample_album))))
            }
        }
    }
}

/** Whether the profile of this account shows the song being listened to (NIP-38). */
@Composable
private fun MusicStatusSection(model: AppModel) {
    val context = LocalContext.current
    var status by remember { mutableStateOf(model.engine.musicStatus()) }
    var asking by rememberSaveable { mutableStateOf(false) }
    var refused by rememberSaveable { mutableStateOf(false) }
    OnCoreChange(model, model.npub) { status = model.engine.musicStatus() }
    fun set(on: Boolean) {
        model.engine.setMusicStatus(on)
        status = model.engine.musicStatus()
        model.music.update()
    }
    FormSection(footer = stringResource(R.string.now_playing_profile_footer)) {
        ToggleRow(stringResource(R.string.now_playing_profile), status.on, enabled = model.canPost) { if (it) asking = true else set(false) }
        val problem = status.error?.let { stringResource(R.string.now_playing_profile_stopped, it) }
            ?: if (status.on && !NowPlayingAccess.granted(context)) stringResource(R.string.now_playing_access) else null
        problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text(stringResource(R.string.now_playing_profile_ask)) },
            text = { Text(stringResource(R.string.now_playing_profile_ask_text)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = false
                    if (NowPlayingAccess.granted(context)) set(true) else refused = true
                }) { Text(stringResource(R.string.now_playing_profile_on)) }
            },
            dismissButton = { TextButton(onClick = { asking = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    if (refused) NowPlayingProblem(NowPlaying.NoAccess) { refused = false }
}
