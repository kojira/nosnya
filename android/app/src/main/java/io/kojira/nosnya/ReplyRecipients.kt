package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.ReplyRecipient

/** The people a reply notifies, in the big composer: a tap takes one out or puts them back (iOS RecipientPicker). */
@Composable
fun RecipientPicker(model: AppModel, draft: PostDraft) {
    val choice = draft.choice
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val people = choice.people
    if (people == null) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            Text(stringResource(R.string.reply_target_loading), style = MaterialTheme.typography.bodySmall, color = secondary)
        }
        return
    }
    val mentioned = rememberMentioned(model, draft)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            val nobody = choice.count(mentioned, model.engine.myPubkey()) == 0
            Text(stringResource(if (nobody) R.string.notify_nobody else R.string.notify_who), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = secondary)
            if (people.size > 1) {
                val onlyAuthor = choice.onlyAuthor
                val label = when {
                    onlyAuthor -> R.string.notify_everyone
                    people.any { it.author } -> R.string.notify_author_only
                    // our own post has nobody else who wrote it
                    else -> R.string.notify_remove_all
                }
                TextButton(onClick = { draft.choice = draft.choice.withAll(onlyAuthor) }, enabled = !draft.tray.sending) {
                    Text(stringResource(label), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
                }
            }
        }
        if (people.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(people, key = { it.pubkey }) { p ->
                    RecipientChip(p, choice.isOn(p), p.pubkey in mentioned, enabled = !draft.tray.sending) { draft.choice = draft.choice.toggled(p) }
                }
            }
        }
        if (people.any { !choice.isOn(it) && it.pubkey in mentioned }) {
            Text(stringResource(R.string.notify_mentioned_anyway), style = MaterialTheme.typography.bodySmall, color = secondary)
        }
    }
}

/** Someone the text mentions is notified anyway: shown as on, and not to be taken out here. */
@Composable
private fun RecipientChip(p: ReplyRecipient, chosen: Boolean, mentioned: Boolean, enabled: Boolean, toggle: () -> Unit) {
    val on = chosen || mentioned
    val dark = LocalDarkTheme.current
    val name = if (p.muted) stringResource(R.string.muted_person) else p.name
    val anyway = stringResource(R.string.notify_mentioned_anyway)
    Row(
        Modifier.alpha(if (on) 1f else 0.5f).clip(CircleShape)
            .background(if (on) Theme.accentBg(dark) else MaterialTheme.colorScheme.surfaceContainerHighest)
            .toggleable(on, enabled = enabled && !mentioned, role = Role.Checkbox) { toggle() }
            .semantics { contentDescription = if (mentioned) "$name, $anyway" else name }
            .heightIn(min = 48.dp).padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (p.muted) Icon(Ph.UserCircleMinus, null, Modifier.size(26.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        else Box(Modifier.clearAndSetSemantics {}) { Avatar(p.picture, p.pubkey, p.name, 26.dp, dark) }
        Text(
            name, Modifier.widthIn(max = 180.dp).clearAndSetSemantics {}, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        if (on) Icon(if (mentioned) Ph.At else Ph.Check, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
    }
}

/** At the small text field, when the people were changed: how many are notified. A tap opens the big composer (iOS RecipientCount). */
@Composable
fun RecipientCount(model: AppModel, draft: PostDraft, modifier: Modifier = Modifier, open: () -> Unit) {
    if (!draft.choice.changed) return
    val n = draft.choice.count(rememberMentioned(model, draft), model.engine.myPubkey())
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        Row(
            Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
                .clickable(enabled = !draft.tray.sending, onClickLabel = stringResource(R.string.choose_recipients), role = Role.Button, onClick = open)
                .padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Icon(Ph.Users, null, Modifier.size(16.dp), tint = secondary)
            Text(if (n == 0) stringResource(R.string.notify_nobody) else stringResource(R.string.notify_count, n), style = MaterialTheme.typography.bodySmall, color = secondary)
        }
    }
}

@Composable
private fun rememberMentioned(model: AppModel, draft: PostDraft): List<String> {
    val text = draft.input.text
    return remember(text) { model.engine.mentionedIn(text) }
}

/** The reply button of a post: a tap replies, a long press chooses whom to notify first (iOS ReplyButton). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ReplyButton(onReply: () -> Unit, onChooseRecipients: () -> Unit) {
    val haptic = LocalHapticFeedback.current
    val label = stringResource(R.string.reply)
    val choose = stringResource(R.string.choose_recipients)
    Box(
        Modifier.size(LocalPostButtons.current.size)
            .combinedClickable(
                interactionSource = null, indication = ripple(bounded = false, radius = 20.dp), role = Role.Button,
                onLongClickLabel = choose,
                onLongClick = { haptic.performHapticFeedback(HapticFeedbackType.LongPress); onChooseRecipients() },
                onClick = onReply,
            )
            .semantics {
                contentDescription = label
                customActions = listOf(CustomAccessibilityAction(choose) { onChooseRecipients(); true })
            },
        contentAlignment = Alignment.Center,
    ) { Icon(Ph.ArrowBendUpLeft, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant) }
}
