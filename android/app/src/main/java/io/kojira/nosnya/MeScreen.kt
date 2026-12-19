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
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.outlined.Badge
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material.icons.outlined.CellTower
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.FormatSize
import androidx.compose.material.icons.outlined.Hub
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material3.Icon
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
import androidx.compose.ui.Modifier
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
    if (npub != null) {
        val me = remember(npub) { model.engine.myPubkey() ?: npub }
        PostStackHost(model, model.profileStack) {
            when (val top = stack.top) {
                null -> key(npub) { ProfileScreen(model, me, model.profileStack, onSettings = { stack.push(MeRoute.Settings) }) }
                MeRoute.Settings -> {
                    BackHandler { stack.pop() }
                    MeScreen(model, onBack = { stack.pop() }, onEditProfile = { model.profileStack.push(PostRoute.EditProfile) }) {}
                }
                else -> MeRouteScreen(model, top)
            }
        }
        return
    }
    when (val top = stack.top) {
        null -> MeScreen(model) { stack.push(MeRoute.RemoteLogin) }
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
        MeRoute.Media -> MediaSettingsScreen(model, back)
        MeRoute.Relays -> RelayListScreen(model, back)
        MeRoute.Cache -> CacheSettingsScreen(model, back)
        MeRoute.Mute -> MuteSettingsScreen(model, back)
        MeRoute.Cluster -> ClusterScreen(model, back)
        MeRoute.Wallet -> WalletSettingsScreen(model, back)
        MeRoute.Settings -> {}
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MeScreen(model: AppModel, onBack: (() -> Unit)? = null, onEditProfile: () -> Unit = {}, openRemote: () -> Unit) {
    // the nsec of a key just made here, shown until logout (it is not kept anywhere else)
    var newNsec by rememberSaveable { mutableStateOf<String?>(null) }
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
                    newNsec = null
                    model.meStack.routes.clear()
                    model.profileStack.routes.clear()
                }
            } else {
                LoginSections(model, error, onError = { error = it }, onCreated = { newNsec = it }, openRemote = openRemote)
            }
            if (npub != null) {
                FormSection(footer = stringResource(R.string.yo_footer)) {
                    NavRow("Yo", leading = { Image(painterResource(R.drawable.yo), null, Modifier.size(28.dp)) }) { model.profileStack.push(PostRoute.Yo) }
                }
            }
            FormSection(header = stringResource(R.string.settings)) {
                NavRow(stringResource(R.string.display), Icons.Outlined.FormatSize) { model.meStack.push(MeRoute.Display) }
                NavRow(stringResource(R.string.media_settings), Icons.Outlined.Image) { model.meStack.push(MeRoute.Media) }
                NavRow(stringResource(R.string.wallet), Icons.Outlined.Bolt) { model.meStack.push(MeRoute.Wallet) }
                NavRow(stringResource(R.string.mute), Icons.AutoMirrored.Outlined.VolumeOff) { model.meStack.push(MeRoute.Mute) }
                NavRow(stringResource(R.string.relays), Icons.Outlined.CellTower) { model.meStack.push(MeRoute.Relays) }
                NavRow(stringResource(R.string.cache), Icons.Outlined.Storage) { model.meStack.push(MeRoute.Cache) }
                NavRow(stringResource(R.string.cluster), Icons.Outlined.Hub) { model.meStack.push(MeRoute.Cluster) }
            }
            FormSection {
                NavRow(stringResource(R.string.terms_privacy), Icons.Outlined.Description) { model.meStack.push(MeRoute.Terms) }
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
        }
        if (model.canPost) TextButton(onClick = onEditProfile) {
            Icon(Icons.Outlined.Badge, null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.edit_profile))
        }
        TextButton(onClick = logout) { Text(stringResource(R.string.log_out), color = MaterialTheme.colorScheme.error) }
    }
}

@Composable
private fun LoginSections(model: AppModel, error: String?, onError: (String?) -> Unit, onCreated: (String) -> Unit, openRemote: () -> Unit) {
    var readonly by rememberSaveable { mutableStateOf("") }
    var secret by rememberSaveable { mutableStateOf("") }
    val invalidKey = stringResource(R.string.invalid_key)
    val invalidNpub = stringResource(R.string.invalid_npub)
    FormSection(header = stringResource(R.string.get_started)) {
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
        OutlinedTextField(
            secret, { secret = it }, Modifier.fillMaxWidth(),
            placeholder = { Text("nsec1…") },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
        )
        Button(onClick = {
            runCatching { model.login(secret) }.onSuccess { secret = ""; onError(null) }.onFailure { onError(invalidKey) }
        }, enabled = secret.isNotEmpty()) { Text(stringResource(R.string.log_in)) }
        if (error != null) Text(error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        Text(stringResource(R.string.key_stored_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 2.dp))
    }
}
