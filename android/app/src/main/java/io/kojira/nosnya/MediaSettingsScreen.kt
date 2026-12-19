package io.kojira.nosnya

import android.net.Uri
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

/** Blossom servers offered without typing (iOS MediaSettingsView.presets). */
private val PRESETS = listOf("https://share.yabu.me", "https://nostr.build", "https://blossom.primal.net", "https://cdn.satellite.earth")

/** Settings → 画像の投稿: the upload server and the compression (iOS MediaSettingsView). */
@Composable
fun MediaSettingsScreen(model: AppModel, onBack: () -> Unit) {
    val s = model.settings
    var server by rememberSaveable { mutableStateOf("") }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.media_settings), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection(header = stringResource(R.string.upload_server), footer = stringResource(R.string.upload_server_footer)) {
                ChoiceRows(PRESETS.map { it to (Uri.parse(it).host ?: it) }, s.blossomServer) { s.blossomServer = it }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        server, { server = it }, Modifier.weight(1f), placeholder = { Text("https://…") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                    )
                    TextButton(onClick = {
                        val t = server.trim()
                        s.blossomServer = if (t.contains("://")) t else "https://$t"
                        server = ""
                    }, enabled = server.isNotBlank()) { Text(stringResource(R.string.use)) }
                }
                if (s.blossomServer !in PRESETS) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(s.blossomServer, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Icon(Icons.Filled.Check, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                    }
                }
            }
            FormSection(header = stringResource(R.string.anim_server), footer = stringResource(R.string.anim_server_footer)) {
                val anim = if (s.animServer in PRESETS) PRESETS else PRESETS + s.animServer
                ChoiceRows(anim.map { it to (Uri.parse(it).host ?: it) }, s.animServer) { s.animServer = it }
            }
            FormSection(header = stringResource(R.string.image_compression), footer = stringResource(R.string.compression_footer)) {
                ChoiceRows(listOf(
                    0 to stringResource(R.string.compression_low), 1 to stringResource(R.string.compression_medium),
                    2 to stringResource(R.string.compression_high), 3 to stringResource(R.string.compression_original),
                ), s.imageCompression) { s.imageCompression = it }
            }
        }
    }
}
