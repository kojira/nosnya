package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Button
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp

/**
 * "自分" tab (iOS MyProfileTab). Logged in: our own profile with ⚙️ (the settings)
 * at the top left; not logged in: the ways to set up a key (iOS MeView).
 */
@Composable
fun MeTab(model: AppModel) {
    val stack = model.meStack
    val npub = model.npub
    // the nsec of a key just made here, shown at once; never in the saved state (SecretKeyRow shows it later)
    var newNsec by remember { mutableStateOf<String?>(null) }
    if (npub != null) {
        val me = remember(npub) { model.engine.myPubkey() ?: npub }
        PostStackHost(model, model.profileStack) {
            when (val top = stack.top) {
                null -> key(npub) { ProfileScreen(model, me, model.profileStack, onSettings = { stack.push(MeRoute.Settings) }) }
                MeRoute.Settings -> {
                    BackHandler { newNsec = null; stack.pop() }
                    MeScreen(model, newNsec, onLogout = { newNsec = null }, onBack = { newNsec = null; stack.pop() }, onEditProfile = { model.profileStack.push(PostRoute.EditProfile) }) {}
                }
                else -> MeRouteScreen(model, top)
            }
        }
        return
    }
    when (val top = stack.top) {
        // a new key: on to the settings, where it is shown to be written down
        null -> MeScreen(model, onCreated = { newNsec = it; stack.push(MeRoute.Settings) }) { stack.push(MeRoute.RemoteLogin) }
        else -> MeRouteScreen(model, top)
    }
}

/** The screens pushed from the settings (iOS MeView's NavigationLinks). */
@Composable
private fun MeRouteScreen(model: AppModel, r: MeRoute) {
    val stack = model.meStack
    BackHandler { stack.pop() }
    val back = { stack.pop() }
    when (r) {
        MeRoute.RemoteLogin -> RemoteLoginScreen(model, back)
        MeRoute.Display -> DisplaySettingsScreen(model, back)
        MeRoute.Terms -> TermsScreen(back)
        MeRoute.Licenses -> LicensesScreen(back)
        MeRoute.Media -> MediaSettingsScreen(model, back)
        MeRoute.NowPlaying -> NowPlayingSettingsScreen(model, back)
        MeRoute.Relays -> RelayListScreen(model, back)
        MeRoute.Cache -> CacheSettingsScreen(model, back)
        MeRoute.Mute -> MuteSettingsScreen(model, back)
        MeRoute.Push -> model.push?.let { PushSettingsScreen(model, it, back) }
        MeRoute.Cluster -> ClusterScreen(model, back)
        MeRoute.Wallet -> WalletSettingsScreen(model, back)
        MeRoute.Settings -> {}
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MeScreen(
    model: AppModel, newNsec: String? = null, onLogout: () -> Unit = {}, onBack: (() -> Unit)? = null, onEditProfile: () -> Unit = {}, onCreated: (String) -> Unit = {},
    openRemote: () -> Unit,
) {
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    Scaffold(topBar = {
        if (onBack != null) BackTopBar(stringResource(R.string.settings), onBack)
        else CenterAlignedTopAppBar(title = { Text(stringResource(R.string.settings)) }, actions = { SignalButton(model) })
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            val npub = model.npub
            if (npub != null) {
                AccountSection(model, npub, newNsec, onEditProfile) {
                    model.logout()
                    onLogout()
                    model.meStack.routes.clear()
                    model.profileStack.routes.clear()
                }
            } else {
                LoginSections(model, error, onError = { error = it }, onCreated = onCreated, openRemote = openRemote)
            }
            if (npub != null) {
                FormSection(footer = stringResource(R.string.yo_footer)) {
                    NavRow("Yo", leading = { Image(painterResource(R.drawable.yo), null, Modifier.size(28.dp)) }) { model.profileStack.push(PostRoute.Yo) }
                }
            }
            FormSection(header = stringResource(R.string.settings)) {
                NavRow(stringResource(R.string.display), Ph.TextAa) { model.meStack.push(MeRoute.Display) }
                if (npub != null) NavRow(stringResource(R.string.custom_emoji), Ph.Smiley) { model.emojiScreens.show(EmojiScreen.Own(model)) }
                NavRow(stringResource(R.string.media_settings), Ph.Image) { model.meStack.push(MeRoute.Media) }
                NavRow(stringResource(R.string.now_playing), Ph.MusicNote) { model.meStack.push(MeRoute.NowPlaying) }
                NavRow(stringResource(R.string.wallet), Ph.Lightning) { model.meStack.push(MeRoute.Wallet) }
                NavRow(stringResource(R.string.mute), Ph.SpeakerSlash) { model.meStack.push(MeRoute.Mute) }
                if (model.push != null) NavRow(stringResource(R.string.push), Ph.Bell) { model.meStack.push(MeRoute.Push) }
                NavRow(stringResource(R.string.relays), Ph.Broadcast) { model.meStack.push(MeRoute.Relays) }
                NavRow(stringResource(R.string.cache), Ph.HardDrives) { model.meStack.push(MeRoute.Cache) }
                NavRow(stringResource(R.string.cluster), Ph.Graph) { model.meStack.push(MeRoute.Cluster) }
            }
            FormSection {
                NavRow(stringResource(R.string.terms_privacy), Ph.FileText) { model.meStack.push(MeRoute.Terms) }
                NavRow(stringResource(R.string.licenses), Ph.Article) { model.meStack.push(MeRoute.Licenses) }
                LabeledRow(stringResource(R.string.version), "${BuildConfig.VERSION_NAME}（build ${BuildConfig.VERSION_CODE}）")
                LabeledRow(stringResource(R.string.core_version), uniffi.nosnya_core.coreVersion())
            }
        }
    }
}

@Composable
private fun AccountSection(model: AppModel, npub: String, newNsec: String?, onEditProfile: () -> Unit, logout: () -> Unit) {
    val kind = when (model.engine.signerKind()) {
        "remote" -> stringResource(R.string.signer_remote)
        "readonly" -> stringResource(R.string.signer_readonly)
        else -> stringResource(R.string.signer_local)
    }
    FormSection(header = stringResource(R.string.account)) {
        SelectionContainer { Text(npub, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
        LabeledRow(stringResource(R.string.signing), kind)
        if (newNsec != null) {
            Text(stringResource(R.string.backup_private_key), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.error)
            SelectionContainer { Text(newNsec, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
        } else if (model.engine.signerKind() == "local") {
            SecretKeyRow(model)
        }
        if (model.canPost) TextButton(onClick = onEditProfile) {
            Icon(Ph.IdentificationCard, null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.edit_profile))
        }
        TextButton(onClick = logout) { Text(stringResource(R.string.log_out), color = MaterialTheme.colorScheme.error) }
    }
}

/** The secret key (nsec) of a local login, hidden until tapped (iOS SecretKeyRow). */
@Composable
private fun SecretKeyRow(model: AppModel) {
    val context = LocalContext.current
    var shown by remember { mutableStateOf<String?>(null) }
    val nsec = shown
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.secret_key), Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
        IconButton(onClick = { shown = if (nsec == null) model.secretKey() else null }) {
            Icon(if (nsec == null) Ph.Eye else Ph.EyeSlash, stringResource(if (nsec == null) R.string.show_secret else R.string.hide), Modifier.size(20.dp))
        }
        if (nsec != null) {
            IconButton(onClick = { copyText(context, nsec, secret = true) }) { Icon(Ph.Copy, stringResource(R.string.copy), Modifier.size(20.dp)) }
        }
    }
    if (nsec != null) {
        SelectionContainer { Text(nsec, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
        Text(stringResource(R.string.secret_key_warning), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
}

@Composable
private fun LoginSections(model: AppModel, error: String?, onError: (String?) -> Unit, onCreated: (String) -> Unit, openRemote: () -> Unit) {
    var readonly by rememberSaveable { mutableStateOf("") }
    // an nsec: never in the saved state
    var secret by remember { mutableStateOf("") }
    val invalidKey = stringResource(R.string.invalid_key)
    val invalidNpub = stringResource(R.string.invalid_npub)
    FormSection(header = stringResource(R.string.get_started)) {
        TextButton(onClick = model::askToStart) {
            Icon(Ph.Sparkle, null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.get_started))
        }
        TextButton(onClick = {
            runCatching { model.createKey() }.onSuccess(onCreated).onFailure { onError(coreMessage(it)) }
        }) { Text(stringResource(R.string.create_key)) }
    }
    FormSection(footer = stringResource(R.string.remote_login_footer)) {
        TextButton(onClick = openRemote) { Text(stringResource(R.string.remote_login_nip46)) }
    }
    FormSection(header = stringResource(R.string.readonly_header), footer = stringResource(R.string.readonly_footer)) {
        OutlinedTextField(
            readonly, { readonly = it }, Modifier.fillMaxWidth(),
            placeholder = { Text("npub1…") },
            singleLine = true,
            textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
        )
        Button(onClick = {
            runCatching { model.loginReadonly(readonly) }.onSuccess { readonly = ""; onError(null) }.onFailure { onError(invalidNpub) }
        }, enabled = readonly.isNotEmpty()) { Text(stringResource(R.string.start_readonly)) }
    }
    FormSection(header = stringResource(R.string.nsec_header)) {
        SecretInput {
            OutlinedTextField(
                secret, { secret = it }, Modifier.fillMaxWidth(),
                placeholder = { Text("nsec1…") },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = secretKeyboard(),
            )
        }
        Button(onClick = {
            runCatching { model.login(secret) }.onSuccess { secret = ""; onError(null) }.onFailure { onError(invalidKey) }
        }, enabled = secret.isNotEmpty()) { Text(stringResource(R.string.log_in)) }
        if (error != null) Text(error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        Text(stringResource(R.string.key_stored_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 2.dp))
    }
}
