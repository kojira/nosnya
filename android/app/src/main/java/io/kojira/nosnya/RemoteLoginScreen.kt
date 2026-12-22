package io.kojira.nosnya

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipDescription
import android.content.Intent
import android.graphics.Bitmap
import android.os.Build
import android.os.PersistableBundle
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import kotlinx.coroutines.launch

/** NIP-46 login: show a nostrconnect:// QR / link for the signer app, or paste a bunker:// URI (iOS RemoteLoginView). `onDone`: signed in. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteLoginScreen(model: AppModel, close: () -> Unit, onDone: () -> Unit = close) {
    var mode by rememberSaveable { mutableIntStateOf(0) }
    var bunker by rememberSaveable { mutableStateOf("") }
    var connectUri by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    DisposableEffect(Unit) { onDispose { if (model.npub == null) model.engine.cancelNostrconnect() } }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.remote_login_title), close) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                listOf(R.string.qr_link, R.string.bunker_uri).forEachIndexed { i, label ->
                    SegmentedButton(selected = mode == i, onClick = { mode = i }, shape = SegmentedButtonDefaults.itemShape(i, 2)) { Text(stringResource(label)) }
                }
            }
            if (mode == 0) {
                FormSection(footer = stringResource(R.string.qr_footer)) {
                    val uri = connectUri
                    if (uri != null) {
                        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            val qr = remember(uri) { qrBitmap(uri) }
                            Image(
                                qr.asImageBitmap(), null,
                                Modifier.size(240.dp).clip(RoundedCornerShape(12.dp)).background(Color.White).padding(10.dp),
                                filterQuality = FilterQuality.None,
                            )
                            Button(onClick = {
                                try { context.startActivity(Intent(Intent.ACTION_VIEW, uri.toUri())) } catch (_: ActivityNotFoundException) { }
                            }) { Text(stringResource(R.string.open_signer)) }
                            TextButton(onClick = { copyText(context, uri) }) { Text(stringResource(R.string.copy_uri)) }
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                                Text(stringResource(R.string.waiting_approval), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    } else {
                        TextButton(onClick = {
                            error = null
                            runCatching { model.beginNostrConnect() }.onSuccess { u ->
                                connectUri = u
                                scope.launch {
                                    runCatching { model.waitNostrConnect() }
                                        .onSuccess { onDone() }
                                        .onFailure { error = coreMessage(it); connectUri = null }
                                }
                            }.onFailure { error = coreMessage(it) }
                        }, enabled = !busy) { Text(stringResource(R.string.make_qr)) }
                    }
                }
            } else {
                FormSection(footer = stringResource(R.string.bunker_footer)) {
                    OutlinedTextField(
                        bunker, { bunker = it }, Modifier.fillMaxWidth(),
                        placeholder = { Text("bunker://…") },
                        minLines = 2, maxLines = 5,
                        textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                    )
                    Button(onClick = {
                        busy = true
                        error = null
                        scope.launch {
                            runCatching { model.loginBunker(bunker) }.onSuccess { onDone() }.onFailure { error = coreMessage(it) }
                            busy = false
                        }
                    }, enabled = !busy && bunker.startsWith("bunker://")) {
                        if (busy) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = MaterialTheme.colorScheme.onPrimary)
                        Text(stringResource(if (busy) R.string.waiting_approval else R.string.connect), Modifier.padding(start = if (busy) 8.dp else 0.dp))
                    }
                    TextButton(onClick = { bunker = pasteText(context) }) { Text(stringResource(R.string.paste)) }
                }
            }
            error?.let { FormSection { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) } }
        }
    }
}

/** QR code with error correction M, as on iOS. */
private fun qrBitmap(text: String): Bitmap {
    val m = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0, mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M, EncodeHintType.MARGIN to 0))
    val px = IntArray(m.width * m.height) { i -> if (m[i % m.width, i / m.width]) 0xFF000000.toInt() else 0xFFFFFFFF.toInt() }
    return Bitmap.createBitmap(px, m.width, m.height, Bitmap.Config.ARGB_8888)
}

/** `secret`: the system does not show it in its clipboard preview (Android 13 and later). */
fun copyText(context: android.content.Context, text: String, secret: Boolean = false) {
    val cm = context.getSystemService(android.content.ClipboardManager::class.java)
    val clip = ClipData.newPlainText("nosnya", text)
    if (secret && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
    }
    cm.setPrimaryClip(clip)
}

fun pasteText(context: android.content.Context): String {
    val cm = context.getSystemService(android.content.ClipboardManager::class.java)
    return cm.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString() ?: ""
}
