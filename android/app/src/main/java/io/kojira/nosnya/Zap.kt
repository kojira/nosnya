package io.kojira.nosnya

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.ZapTotal

/** A Lightning wallet app that takes an invoice by URL scheme; the bolt11 invoice is appended to `prefix` (iOS WalletApp). */
data class WalletApp(val id: String, val name: String, val prefix: String) {
    companion object {
        const val ASK = "ask"
        const val SYSTEM = "system"

        val all = listOf(
            WalletApp("strike", "Strike", "strike:lightning:"),
            WalletApp("cashapp", "Cash App", "squarecash://"),
            WalletApp("muun", "Muun", "muun:"),
            WalletApp("bluewallet", "BlueWallet", "bluewallet:lightning:"),
            WalletApp("wos", "Wallet of Satoshi", "walletofsatoshi:lightning:"),
            WalletApp("zebedee", "ZEBEDEE", "zebedee:lightning:"),
            WalletApp("zeus", "Zeus LN", "zeusln:lightning:"),
            WalletApp("phoenix", "Phoenix", "phoenix://"),
            WalletApp("breez", "Breez", "breez:"),
            WalletApp("blink", "Blink", "bitcoinbeach://"),
            WalletApp("alby", "Alby Go", "alby:"),
            WalletApp("coinos", "Coinos", "coinos:lightning:"),
        )

        fun uri(id: String, invoice: String): Uri? =
            if (id == SYSTEM || id == ASK) Uri.parse("lightning:$invoice")
            else all.firstOrNull { it.id == id }?.let { Uri.parse(it.prefix + invoice) }

        /** wallet apps on this device (the schemes are listed under <queries> in the manifest) */
        fun installed(context: Context): List<WalletApp> = all.filter { w ->
            val scheme = w.prefix.substringBefore(':')
            Intent(Intent.ACTION_VIEW, Uri.parse("$scheme://")).resolveActivity(context.packageManager) != null
        }

        /** opens the invoice in a wallet app; false when no app takes it */
        fun open(context: Context, id: String, invoice: String): Boolean {
            val uri = uri(id, invoice) ?: return false
            return runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess
        }
    }
}

/** Who (and which note) a Zap goes to (iOS ZapTarget). */
data class ZapTarget(val pubkey: String, val noteId: String?, val name: String)

/**
 * ⚡ button for note rows: opens the Zap sheet and shows the zapped total (iOS ZapButton).
 * The bolt sits at the left of its [ZapButtonWidth] slot, 7 dp in like the 18 dp icons in 32 dp buttons.
 */
val ZapButtonWidth = 52.dp

@Composable
fun ZapButton(pubkey: String, noteId: String?, name: String) {
    val model = LocalAppModel.current
    var total by remember(noteId) { mutableStateOf<ZapTotal?>(null) }
    if (noteId != null) {
        LaunchedEffect(noteId, model.tick / 8) { total = model.read { it.noteZaps(noteId) } }
    }
    val mine = total?.mine == true
    val color = if (mine) Theme.zap(LocalDarkTheme.current) else MaterialTheme.colorScheme.onSurfaceVariant
    IconButton(onClick = { model.zapTarget = ZapTarget(pubkey, noteId, name) }, enabled = model.canPost, modifier = Modifier.size(width = ZapButtonWidth, height = 32.dp)) {
        Row(Modifier.fillMaxSize().padding(start = 7.dp), horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(if (mine) Icons.Filled.Bolt else Icons.Outlined.Bolt, "Zap", Modifier.size(18.dp), tint = color)
            total?.takeIf { it.sats > 0uL }?.let { Text(shortSats(it.sats), fontSize = 12.sp, color = color) }
        }
    }
}

/** 1234 → "1.2k", 1234567 → "1.2M" (iOS ZapButton.short) */
fun shortSats(s: ULong): String = when {
    s >= 1_000_000uL -> String.format(java.util.Locale.ROOT, "%.1fM", s.toDouble() / 1_000_000)
    s >= 1000uL -> String.format(java.util.Locale.ROOT, "%.1fk", s.toDouble() / 1000)
    else -> s.toString()
}
