package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

private val ZAP_AMOUNTS = listOf(21, 50, 100, 210, 500, 1000, 2100, 5000, 10000)

/** Settings → ウォレット: the NWC connection, the wallet app for invoices and the default amount (iOS WalletSettingsView). */
@Composable
fun WalletSettingsScreen(model: AppModel, onBack: () -> Unit) {
    val s = model.settings
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var input by remember { mutableStateOf("") }
    var connected by remember { mutableStateOf(model.nwcUri != null) }
    var balance by remember { mutableStateOf<ULong?>(null) }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    val installed = remember { WalletApp.installed(context).map { it.id }.toSet() }
    val contacting = stringResource(R.string.nwc_contacting)
    val failed = stringResource(R.string.nwc_failed)

    fun askBalance(uri: String, onOk: (ULong) -> Unit) {
        busy = true
        scope.launch {
            val r = runCatching { model.read { it.nwcBalance(uri) } }
            busy = false
            r.onSuccess { onOk(it); message = null }.onFailure { message = failed.format(coreMessage(it)) }
        }
    }

    Scaffold(topBar = { BackTopBar(stringResource(R.string.wallet), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection(header = stringResource(R.string.nwc_header), footer = stringResource(R.string.nwc_footer)) {
                if (connected) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(Icons.Filled.Bolt, null, Modifier.size(20.dp), tint = Theme.ok(LocalDarkTheme.current))
                        Text(stringResource(R.string.wallet_connected), color = Theme.ok(LocalDarkTheme.current))
                    }
                    balance?.let { LabeledRow(stringResource(R.string.balance), stringResource(R.string.sats_value, it.toString())) }
                    TextButton(onClick = { model.nwcUri?.let { u -> askBalance(u) { balance = it } } }, enabled = !busy) { Text(stringResource(R.string.check_balance)) }
                    TextButton(onClick = { model.nwcUri = null; connected = false; balance = null }) {
                        Text(stringResource(R.string.disconnect), color = MaterialTheme.colorScheme.error)
                    }
                } else {
                    OutlinedTextField(
                        input, { input = it }, Modifier.fillMaxWidth(), placeholder = { Text("nostr+walletconnect://…") },
                        textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace, fontSize = 12.sp),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = {
                            val uri = input.trim()
                            message = contacting
                            askBalance(uri) { model.nwcUri = uri; connected = true; balance = it; input = "" }
                        }, enabled = input.isNotBlank() && !busy, colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary)) {
                            Text(stringResource(R.string.connect))
                        }
                        OutlinedButton(onClick = { input = pasteText(context) }) { Text(stringResource(R.string.paste)) }
                        if (busy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                }
                message?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
            FormSection(header = stringResource(R.string.wallet_for_zaps), footer = stringResource(R.string.wallet_for_zaps_footer)) {
                val installedLabel = stringResource(R.string.installed)
                ChoiceRows(
                    listOf(WalletApp.ASK to stringResource(R.string.wallet_ask), WalletApp.SYSTEM to stringResource(R.string.wallet_system)) +
                        WalletApp.all.map { it.id to if (it.id in installed) "${it.name}　$installedLabel" else it.name },
                    s.zapWallet,
                ) { s.zapWallet = it }
            }
            FormSection {
                MenuPickerRow(stringResource(R.string.zap_default_amount), ZAP_AMOUNTS.map { it to "$it sats" }, s.zapDefaultSats) { s.zapDefaultSats = it }
            }
        }
    }
}
