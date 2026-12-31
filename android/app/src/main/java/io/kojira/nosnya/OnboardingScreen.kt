package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.ChannelRow

/**
 * First launch: what the app is, how Nostr works, how to start, then the promises (the terms,
 * agreed once per TERMS_VERSION). When the terms change, only the promises are shown. Someone
 * looking around without an account comes back to "how to start" when they try to write; the
 * app stays as it was underneath (iOS OnboardingGate).
 */
@Composable
fun OnboardingGate(model: AppModel, content: @Composable () -> Unit) {
    val flow = model.onboarding
    if (flow == null || flow.mode == OnboardingMode.StartWriting) {
        // covered: not read aloud, but its screens and drafts stay
        Box(if (flow == null) Modifier else Modifier.clearAndSetSemantics {}) { content() }
    }
    if (flow != null) {
        val focus = LocalFocusManager.current
        LaunchedEffect(flow, flow.stack.lastOrNull()) { focus.clearFocus() }
        Surface(Modifier.fillMaxSize()) { OnboardingScreens(model, flow) }
    }
}

/** Without an account, tapping something that writes (composer, reactions) opens "how to start". */
@Composable
fun AsksToStartWhenSignedOut(model: AppModel, content: @Composable () -> Unit) {
    Box {
        content()
        if (model.npub == null) {
            val label = stringResource(R.string.get_started)
            Box(Modifier.matchParentSize().clickable(role = Role.Button, onClick = model::askToStart).semantics { contentDescription = label })
        }
    }
}

@Composable
private fun OnboardingScreens(model: AppModel, flow: OnboardingFlow) {
    val step = flow.stack.lastOrNull()
    BackHandler(enabled = flow.handlesBack, onBack = flow::back)
    // each screen keeps its scroll position while another one is over it
    rememberSaveableStateHolder().SaveableStateProvider(step?.name ?: "root") {
        when (step) {
            null -> when (flow.mode) {
                OnboardingMode.Full -> Welcome(flow)
                OnboardingMode.TermsOnly -> Rules(flow, updated = true)
                OnboardingMode.StartWriting -> Start(flow)
            }
            OnboardingStep.Nostr -> HowNostrWorks(flow)
            OnboardingStep.Start -> Start(flow)
            OnboardingStep.Profile -> NameAndIcon(flow)
            OnboardingStep.NewAccount -> OnboardingAccountForm(flow, creating = true)
            OnboardingStep.Login -> Login(flow)
            OnboardingStep.AccountLogin -> OnboardingAccountForm(flow, creating = false)
            OnboardingStep.Signer -> RemoteLoginScreen(model, flow::back, onDone = flow::afterSignIn)
            OnboardingStep.Channels -> Channels(flow)
            OnboardingStep.Notify -> Notify(flow)
            OnboardingStep.Rules -> Rules(flow, updated = false)
            OnboardingStep.Terms -> TermsScreen(flow::back)
        }
    }
}

@Composable
private fun Welcome(flow: OnboardingFlow) {
    OnboardingPage(flow, stringResource(R.string.ob_app_name), stringResource(R.string.ob_tagline), footer = {
        NextButton(stringResource(R.string.get_started)) { flow.push(OnboardingStep.Nostr) }
    }) {
        Image(
            painterResource(R.drawable.app_icon_preview_f2), null,
            Modifier.padding(vertical = 6.dp).align(Alignment.CenterHorizontally).size(96.dp).clip(RoundedCornerShape(22.dp)),
        )
        FeatureCard(Ph.ChatsFill, stringResource(R.string.ob_chat_title), stringResource(R.string.ob_chat_text))
        FeatureCard(Ph.PaintBrushFill, stringResource(R.string.ob_make_title), stringResource(R.string.ob_make_text))
        FeatureCard(Ph.KeyFill, stringResource(R.string.ob_own_title), stringResource(R.string.ob_own_text))
    }
}

@Composable
private fun HowNostrWorks(flow: OnboardingFlow) {
    val label = stringResource(R.string.ob_flow_label)
    OnboardingPage(flow, stringResource(R.string.ob_nostr_title), stringResource(R.string.ob_nostr_text), footer = {
        NextButton { flow.push(OnboardingStep.Start) }
    }) {
        Row(
            Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer, RoundedCornerShape(16.dp)).padding(horizontal = 8.dp, vertical = 18.dp)
                .clearAndSetSemantics { contentDescription = label },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            FlowNode(Ph.UserFill, stringResource(R.string.ob_you), Modifier.weight(1f))
            Icon(Ph.ArrowRight, null, tint = MaterialTheme.colorScheme.primary)
            FlowNode(Ph.Broadcast, stringResource(R.string.ob_relays), Modifier.weight(1f))
            Icon(Ph.ArrowRight, null, tint = MaterialTheme.colorScheme.primary)
            FlowNode(Ph.UsersThreeFill, stringResource(R.string.ob_everyone), Modifier.weight(1f))
        }
        FeatureCard(Ph.KeyFill, stringResource(R.string.ob_same_account_title), stringResource(R.string.ob_same_account_text))
        FeatureCard(Ph.Broadcast, stringResource(R.string.ob_relays_title), stringResource(R.string.ob_relays_text))
    }
}

@Composable
private fun FlowNode(icon: ImageVector, text: String, modifier: Modifier) {
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(icon, null, Modifier.size(32.dp), tint = MaterialTheme.colorScheme.primary)
        Text(text, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
    }
}

@Composable
private fun Start(flow: OnboardingFlow) {
    LaunchedEffect(flow) { flow.loadFeatured() }
    OnboardingPage(flow, stringResource(R.string.ob_start_title), stringResource(R.string.ob_start_text)) {
        ChoiceCard(Ph.Sparkle, stringResource(R.string.ob_new_title), stringResource(R.string.ob_new_text), onClick = flow::startNew)
        ChoiceCard(Ph.KeyFill, stringResource(R.string.ob_have_title), stringResource(R.string.ob_have_text), onClick = flow::startLogin)
        if (flow.mode != OnboardingMode.StartWriting) {
            ChoiceCard(Ph.Eye, stringResource(R.string.ob_look_title), stringResource(R.string.ob_look_text), busy = flow.busy, onClick = flow::look)
        }
    }
}

@Composable
private fun NameAndIcon(flow: OnboardingFlow) {
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri -> if (uri != null) flow.pickIcon(uri) }
    val label = stringResource(R.string.ob_icon_pick)
    OnboardingPage(flow, stringResource(R.string.ob_name_title), stringResource(R.string.ob_name_text), footer = {
        NextButton(enabled = flow.displayName.isNotBlank()) { flow.push(OnboardingStep.NewAccount) }
    }) {
        Box(
            Modifier.align(Alignment.CenterHorizontally).size(96.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
                .clickable(role = Role.Button) { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) {
            val preview = flow.iconPreview
            if (preview != null) Image(preview.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else Icon(Ph.CameraFill, null, Modifier.size(32.dp), tint = MaterialTheme.colorScheme.primary)
        }
        Text(
            stringResource(R.string.ob_icon_optional), Modifier.fillMaxWidth(), textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (flow.iconUnreadable) OnboardingError(stringResource(R.string.could_not_load))
        OutlinedTextField(
            flow.displayName, { flow.displayName = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.display_name)) }, keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        )
    }
}

@Composable
private fun Login(flow: OnboardingFlow) {
    var error by remember { mutableStateOf<Int?>(null) }
    val login = { error = if (runCatching { flow.loginNsec() }.isSuccess) null else R.string.invalid_key }
    val readonly = { error = if (runCatching { flow.loginReadonly() }.isSuccess) null else R.string.invalid_npub }
    OnboardingPage(flow, stringResource(R.string.log_in)) {
        ChoiceCard(Ph.LockFill, stringResource(R.string.ob_by_password), stringResource(R.string.ob_by_password_text)) { flow.push(OnboardingStep.AccountLogin) }
        ChoiceCard(Ph.ShieldCheckFill, stringResource(R.string.ob_by_signer), stringResource(R.string.ob_by_signer_text)) { flow.push(OnboardingStep.Signer) }
        SectionTitle(stringResource(R.string.ob_paste_nsec))
        SecretInput {
            OutlinedTextField(
                flow.nsec, { flow.nsec = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("nsec1…") },
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = secretKeyboard(ImeAction.Done),
                trailingIcon = {
                    IconButton(onClick = login, enabled = flow.nsec.isNotEmpty() && !flow.busy) { Icon(Ph.ArrowCircleRightFill, stringResource(R.string.nsec_header)) }
                },
            )
        }
        Text(stringResource(R.string.ob_nsec_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        SectionTitle(stringResource(R.string.ob_npub_only))
        OutlinedTextField(
            flow.npub, { flow.npub = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("npub1…") },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Done),
            trailingIcon = {
                IconButton(onClick = readonly, enabled = flow.npub.isNotEmpty() && !flow.busy) { Icon(Ph.Eye, stringResource(R.string.ob_npub_only)) }
            },
        )
        error?.let { OnboardingError(stringResource(it)) }
    }
}

@Composable
private fun Channels(flow: OnboardingFlow) {
    // after the system ended the app they are asked for again
    LaunchedEffect(flow) { flow.loadFeatured() }
    val subtitle = stringResource(if (flow.canJoin) R.string.ob_channels_text else R.string.ob_channels_look)
    val featured = flow.featured
    OnboardingPage(flow, stringResource(R.string.ob_channels_title), subtitle, footer = { NextButton(enabled = featured != null, onClick = flow::channelsDone) }) {
        flow.notice?.let { OnboardingError(stringResource(it)) }
        if (featured == null) LoadingNote(stringResource(R.string.loading))
        featured?.defaults?.forEach { FeaturedChannel(flow, it, fixed = true) }
        featured?.picks?.forEach { FeaturedChannel(flow, it, fixed = false) }
    }
}

@Composable
private fun FeaturedChannel(flow: OnboardingFlow, ch: ChannelRow, fixed: Boolean) {
    val shape = RoundedCornerShape(12.dp)
    val on = fixed || ch.id in flow.picked
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer, shape)
            .then(if (fixed) Modifier.border(1.dp, MaterialTheme.colorScheme.primary, shape) else Modifier).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        ChannelIcon(ch.picture.ifEmpty { null }, ch.id, ch.name, 44.dp, LocalDarkTheme.current)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(ch.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (ch.about.isNotEmpty()) {
                Text(ch.about, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (flow.canJoin) {
            IconButton(onClick = { if (on) flow.picked.remove(ch.id) else flow.picked.add(ch.id) }, Modifier.semantics { stateDescription = ch.name }, enabled = !fixed) {
                Icon(
                    if (on) Ph.CheckCircleFill else Ph.PlusCircle, stringResource(if (on) R.string.mode_joined else R.string.ob_join), Modifier.size(28.dp),
                    tint = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun Notify(flow: OnboardingFlow) {
    OnboardingPage(flow, stringResource(R.string.ob_notify_title), stringResource(R.string.ob_notify_text), footer = {
        ActionButton(stringResource(R.string.ob_notify_on), Ph.BellFill) { flow.notifyDone(on = true) }
        TextButton(onClick = { flow.notifyDone(on = false) }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.ob_notify_later)) }
    }) {
        Icon(Ph.BellFill, null, Modifier.fillMaxWidth().padding(vertical = 30.dp).size(72.dp), tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun Rules(flow: OnboardingFlow, updated: Boolean) {
    OnboardingPage(flow, stringResource(if (updated) R.string.ob_rules_updated else R.string.ob_rules_title), stringResource(R.string.ob_rules_text), footer = {
        ActionButton(stringResource(R.string.agree_and_start), Ph.CheckCircle) { flow.finish(agreed = true) }
    }) {
        flow.notice?.let { OnboardingError(stringResource(it)) }
        Column(
            Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer, RoundedCornerShape(14.dp)).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            listOf(R.string.ob_promise_1, R.string.ob_promise_2, R.string.ob_promise_3).forEach {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(Ph.CheckCircleFill, null, Modifier.size(22.dp), tint = Theme.ok(LocalDarkTheme.current))
                    Text(stringResource(it), style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
        FeatureCard(Ph.EyeSlash, stringResource(R.string.ob_mute_title), stringResource(R.string.ob_mute_text))
        FeatureCard(Ph.Globe, stringResource(R.string.ob_public_title), stringResource(R.string.ob_public_text))
        TextButton(onClick = { flow.push(OnboardingStep.Terms) }) {
            Icon(Ph.FileText, null, Modifier.padding(end = 8.dp).size(20.dp))
            Text(stringResource(R.string.ob_terms_link), fontWeight = FontWeight.Bold)
        }
    }
}
