package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.AutofillNode
import androidx.compose.ui.autofill.AutofillType
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalAutofill
import androidx.compose.ui.platform.LocalAutofillTree
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Account name, password and secret emoji: create an account (`creating`) or log in with them (iOS OnboardingSecretForm). */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun OnboardingAccountForm(flow: OnboardingFlow, creating: Boolean) {
    val focus = LocalFocusManager.current
    val idle = flow.stage == null
    OnboardingPage(
        flow, stringResource(if (creating) R.string.ob_secret_title else R.string.ob_by_password),
        if (creating) stringResource(R.string.ob_secret_text) else null,
        footer = {
            flow.stage?.let { StageProgress(it, creating) }
            flow.accountError?.let { OnboardingError(it) }
            ActionButton(
                stringResource(if (creating) R.string.ob_create else R.string.log_in), if (creating) Ph.UserPlus else Ph.ArrowCircleRight,
                enabled = flow.ready(creating), busy = !idle || flow.busy,
            ) { focus.clearFocus(); flow.runAccount(creating) }
        },
    ) {
        OutlinedTextField(
            flow.account, { flow.account = it },
            Modifier.fillMaxWidth().autofill(if (creating) AutofillType.NewUsername else AutofillType.Username) { flow.account = it },
            enabled = idle, singleLine = true, label = { Text(stringResource(R.string.ob_account_name)) },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next),
        )
        OutlinedTextField(
            flow.password, { flow.password = it },
            Modifier.fillMaxWidth().autofill(if (creating) AutofillType.NewPassword else AutofillType.Password) { flow.password = it },
            enabled = idle, singleLine = true, label = { Text(stringResource(R.string.ob_password)) },
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
        )
        if (creating && flow.password.isNotEmpty()) StrengthBar(PasswordStrength.of(flow.password))
        SectionTitle(stringResource(R.string.ob_emoji_title))
        Text(stringResource(R.string.ob_emoji_text), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        SecretEmojiPicker(flow.emoji, enabled = idle)
        if (creating) {
            FeatureCard(Ph.WarningFill, stringResource(R.string.ob_forget_title), stringResource(R.string.ob_forget_text))
            Row(
                Modifier.fillMaxWidth().toggleable(flow.noted, enabled = idle, role = Role.Checkbox) { flow.noted = it }.padding(vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                val tint = if (flow.noted) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                Icon(if (flow.noted) Ph.CheckSquareFill else Ph.Square, null, Modifier.size(26.dp), tint = tint)
                Text(stringResource(R.string.ob_noted), style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

@Composable
private fun StageProgress(stage: AccountStage, creating: Boolean) {
    val text = stringResource(
        when (stage) {
            AccountStage.Key -> R.string.ob_stage_key
            AccountStage.Icon -> R.string.ob_stage_icon
            AccountStage.Profile -> R.string.ob_stage_profile
        },
    )
    // logging in is one step without a known length
    if (creating) LinearProgressIndicator({ (stage.ordinal + 0.5f) / AccountStage.entries.size }, Modifier.fillMaxWidth()) else LinearProgressIndicator(Modifier.fillMaxWidth())
    Text(text, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun StrengthBar(strength: PasswordStrength) {
    val (name, color) = when (strength) {
        PasswordStrength.Weak -> R.string.ob_weak to MaterialTheme.colorScheme.error
        PasswordStrength.Fair -> R.string.ob_fair to Theme.warning
        PasswordStrength.Strong -> R.string.ob_strong to Theme.ok(LocalDarkTheme.current)
    }
    val label = stringResource(name)
    val spoken = stringResource(R.string.ob_strength, label)
    Row(
        Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = spoken },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        LinearProgressIndicator({ (strength.ordinal + 1) / 3f }, Modifier.weight(1f), color = color, drawStopIndicator = {})
        Text(label, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = color)
    }
}

/** Secret emoji: 4 to 8, in order, from the same categories as the emoji picker (iOS SecretEmojiPicker). */
@Composable
private fun SecretEmojiPicker(picks: MutableList<String>, enabled: Boolean) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    var category by rememberSaveable { mutableIntStateOf(0) }
    var groups by remember { mutableStateOf(emptyList<EmojiCategory>()) }
    LaunchedEffect(Unit) { groups = withContext(Dispatchers.IO) { EmojiCatalog.groups(context) } }
    val accent = MaterialTheme.colorScheme.primary
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.widthIn(max = 360.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        repeat(OnboardingFlow.MAX_EMOJI) { i ->
            val e = picks.getOrNull(i)
            val label = if (e == null) stringResource(R.string.ob_emoji_empty, i + 1) else stringResource(R.string.ob_emoji_slot, i + 1, e)
            val needed = i < OnboardingFlow.MIN_EMOJI
            Box(
                Modifier.weight(1f).aspectRatio(1f).clip(RoundedCornerShape(9.dp))
                    .border(1.dp, if (needed) accent.copy(alpha = if (e == null) 0.4f else 1f) else MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(9.dp))
                    .clickable(enabled = enabled && e != null, role = Role.Button) { if (i < picks.size) picks.removeAt(i) }
                    .semantics { contentDescription = label },
                contentAlignment = Alignment.Center,
            ) { if (e != null) EmojiGlyph(e, 22) }
        }
    }
    val missing = OnboardingFlow.MIN_EMOJI - picks.size
    Text(
        if (missing > 0) pluralStringResource(R.plurals.ob_emoji_more, missing, missing) else stringResource(R.string.ob_emoji_ok),
        style = MaterialTheme.typography.bodySmall, color = if (missing > 0) secondary else Theme.ok(LocalDarkTheme.current),
    )
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        groups.forEachIndexed { i, g ->
            val on = i == category
            Box(
                Modifier.size(44.dp, 40.dp).clip(RoundedCornerShape(8.dp)).background(if (on) Theme.accentBg(LocalDarkTheme.current) else Color.Transparent)
                    .selectable(on, role = Role.Tab) { focus.clearFocus(); category = i },
                contentAlignment = Alignment.Center,
            ) { Icon(g.icon, stringResource(g.title), Modifier.size(22.dp), tint = if (on) accent else secondary) }
        }
    }
    // each category starts at its top
    val grid = rememberSaveable(category, saver = LazyGridState.Saver) { LazyGridState() }
    LazyVerticalGrid(
        GridCells.Adaptive(44.dp),
        Modifier.fillMaxWidth().height(210.dp).clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(4.dp),
        state = grid,
    ) {
        items(groups.getOrNull(category)?.emoji ?: emptyList()) { e ->
            Box(
                Modifier.size(44.dp).clickable(enabled = enabled, role = Role.Button) {
                    // the keyboard would cover most of the list
                    focus.clearFocus()
                    if (picks.size < OnboardingFlow.MAX_EMOJI) picks.add(e)
                },
                contentAlignment = Alignment.Center,
            ) { EmojiGlyph(e, 28) }
        }
    }
}

/** An emoji that fits its cell whatever the text size setting. */
@Composable
private fun EmojiGlyph(emoji: String, size: Int) {
    Text(emoji, fontSize = with(LocalDensity.current) { size.dp.toSp() }, maxLines = 1)
}

/** Offers the system's autofill (password managers) for a text field. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun Modifier.autofill(type: AutofillType, onFill: (String) -> Unit): Modifier {
    val fill by rememberUpdatedState(onFill)
    val autofill = LocalAutofill.current
    val tree = LocalAutofillTree.current
    val node = remember(type) { AutofillNode(listOf(type), onFill = { fill(it) }) }
    DisposableEffect(node) {
        tree += node
        onDispose { tree.children.remove(node.id) }
    }
    return onGloballyPositioned { node.boundingBox = it.boundsInWindow() }.onFocusChanged {
        if (node.boundingBox != null) autofill?.run { if (it.isFocused) requestAutofillForNode(node) else cancelAutofillForNode(node) }
    }
}
