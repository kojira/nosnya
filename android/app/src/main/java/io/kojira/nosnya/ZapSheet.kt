package io.kojira.nosnya

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private val PRESETS = listOf(21, 100, 500, 1000, 5000, 10000)

/** Where the Zap sheet is: input → (working) → confirm (NWC) / pick a wallet app → done or failed (iOS ZapSheet.Stage). */
private sealed interface ZapStage {
    data object Input : ZapStage
    data class Working(val text: String) : ZapStage
    data object Confirm : ZapStage
    data object PickWallet : ZapStage
    data class Done(val text: String) : ZapStage
    data class Failed(val text: String) : ZapStage
}

/**
 * Amount + caption, then pay via NWC (after a confirmation) or open a wallet app (iOS ZapSheet).
 * Presented from the root for `model.zapTarget`.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ZapSheetHost(model: AppModel) {
    val target = model.zapTarget ?: return
    val s = model.settings
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val dark = LocalDarkTheme.current
    var sats by remember(target) { mutableStateOf(s.zapDefaultSats) }
    var custom by remember(target) { mutableStateOf("") }
    var comment by remember(target) { mutableStateOf("") }
    var stage by remember(target) { mutableStateOf<ZapStage>(ZapStage.Input) }
    var invoice by remember(target) { mutableStateOf<String?>(null) }
    val amount = custom.toIntOrNull() ?: sats
    val close = { model.zapTarget = null }
    val requesting = stringResource(R.string.zap_requesting)
    val paying = stringResource(R.string.zap_paying)
    val doneText = stringResource(R.string.zap_done, amount.toString())
    val openFailed = stringResource(R.string.zap_open_failed)

    fun open(walletId: String) {
        val inv = invoice ?: return
        if (WalletApp.open(context, walletId, inv)) close() else stage = ZapStage.Failed(openFailed)
    }

    fun start() {
        stage = ZapStage.Working(requesting)
        scope.launch {
            runCatching { model.read { it.zapInvoice(target.pubkey, target.noteId, amount.toULong(), comment) } }
                .onSuccess { inv ->
                    invoice = inv
                    when {
                        model.nwcUri != null -> stage = ZapStage.Confirm
                        s.zapWallet == WalletApp.ASK -> stage = ZapStage.PickWallet
                        else -> open(s.zapWallet)
                    }
                }
                .onFailure { stage = ZapStage.Failed(coreMessage(it)) }
        }
    }

    fun payNwc() {
        val inv = invoice ?: return
        val uri = model.nwcUri ?: return
        stage = ZapStage.Working(paying)
        scope.launch {
            runCatching { model.read { it.nwcPay(uri, inv) } }
                .onSuccess { stage = ZapStage.Done(doneText); delay(1400); close() }
                .onFailure { stage = ZapStage.Failed(coreMessage(it)) }
        }
    }

    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = close) { Text(stringResource(R.string.close)) }
            Text(stringResource(R.string.zap_title, target.name), Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1)
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            when (val st = stage) {
                ZapStage.Input -> {
                    FormSection(header = stringResource(R.string.zap_amount)) {
                        PRESETS.chunked(3).forEach { row ->
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                row.forEach { v -> PresetButton(v, amount == v, dark, Modifier.weight(1f)) { sats = v; custom = "" } }
                            }
                        }
                        OutlinedTextField(
                            custom, { t -> custom = t.filter(Char::isDigit) }, Modifier.fillMaxWidth(), singleLine = true,
                            placeholder = { Text(stringResource(R.string.zap_other_amount)) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        )
                    }
                    FormSection(header = stringResource(R.string.zap_caption)) {
                        OutlinedTextField(comment, { comment = it }, Modifier.fillMaxWidth(), maxLines = 4, placeholder = { Text(stringResource(R.string.zap_optional)) })
                    }
                    FormSection(footer = stringResource(if (model.nwcUri != null) R.string.zap_footer_nwc else R.string.zap_footer_app)) {
                        ZapActionButton(stringResource(R.string.zap_send, amount.toString()), amount > 0, dark) { start() }
                    }
                }
                is ZapStage.Working -> Row(Modifier.padding(24.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    Text(st.text, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                ZapStage.Confirm -> {
                    FormSection {
                        LabeledRow(stringResource(R.string.zap_recipient), target.name)
                        LabeledRow(stringResource(R.string.zap_amount), stringResource(R.string.sats_value, amount.toString()))
                        if (comment.isNotEmpty()) LabeledRow(stringResource(R.string.zap_caption), comment)
                    }
                    FormSection {
                        ZapActionButton(stringResource(R.string.zap_pay), true, dark) { payNwc() }
                        TextButton(onClick = { stage = ZapStage.PickWallet }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.zap_open_wallet)) }
                    }
                }
                ZapStage.PickWallet -> {
                    val apps = remember { WalletApp.installed(context) }
                    FormSection(header = stringResource(R.string.zap_choose_wallet)) {
                        apps.forEach { w -> TextButton(onClick = { open(w.id) }) { Text(w.name) } }
                        TextButton(onClick = { open(WalletApp.SYSTEM) }) { Text(stringResource(R.string.wallet_system)) }
                        if (apps.isEmpty()) Text(stringResource(R.string.zap_no_wallet), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    invoice?.let { inv ->
                        FormSection {
                            TextButton(onClick = { copyText(context, inv) }) {
                                Icon(Icons.Outlined.ContentCopy, null, Modifier.size(18.dp))
                                Text(stringResource(R.string.copy_invoice), Modifier.padding(start = 6.dp))
                            }
                        }
                    }
                }
                is ZapStage.Done -> Column(Modifier.fillMaxWidth().padding(vertical = 20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(Icons.Filled.Bolt, null, Modifier.size(54.dp), tint = Theme.zap(dark))
                    Text(st.text, style = MaterialTheme.typography.titleMedium)
                }
                is ZapStage.Failed -> FormSection {
                    Text(st.text, color = MaterialTheme.colorScheme.error)
                    TextButton(onClick = { stage = ZapStage.Input }) { Text(stringResource(R.string.zap_redo)) }
                }
            }
        }
    }
}

@Composable
private fun PresetButton(value: Int, selected: Boolean, dark: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val zap = Theme.zap(dark)
    Surface(
        onClick = onClick, modifier = modifier, shape = RoundedCornerShape(10.dp),
        color = if (selected) zap.copy(alpha = 0.25f) else MaterialTheme.colorScheme.surfaceContainerHighest,
        border = if (selected) BorderStroke(1.dp, zap) else null,
    ) {
        Row(Modifier.padding(vertical = 8.dp), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Filled.Bolt, null, Modifier.size(14.dp))
            Text("$value", fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun ZapActionButton(label: String, enabled: Boolean, dark: Boolean, onClick: () -> Unit) {
    Button(
        onClick = onClick, enabled = enabled, modifier = Modifier.fillMaxWidth(),
        colors = ButtonDefaults.buttonColors(containerColor = Theme.zap(dark), contentColor = Color.White),
    ) {
        Icon(Icons.Filled.Bolt, null, Modifier.size(18.dp))
        Text(label, Modifier.padding(start = 6.dp), fontWeight = FontWeight.SemiBold)
    }
}
