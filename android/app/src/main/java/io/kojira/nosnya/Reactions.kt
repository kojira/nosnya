package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.ZapTotal

/** A reaction's emoji: custom image, or the character ("+" is ♥, "-" is 👎). */
@Composable
fun ReactionContent(content: String, url: String?, size: Dp = 15.dp) {
    when {
        url != null -> AsyncImage(model = url, contentDescription = content, modifier = Modifier.size(size))
        content == "+" || content.isEmpty() -> Icon(Ph.HeartFill, null, Modifier.size(size * 0.8f), tint = Theme.pink)
        content == "-" -> Icon(Ph.ThumbsDownFill, null, Modifier.size(size * 0.8f), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        else -> Text(content, fontSize = size.value.sp, maxLines = 1)
    }
}

/** The reaction chips under a message or post; tap to add the same reaction or take mine back (iOS ReactionRow). `zaps`: the post screen only; timelines and chats stay as they are. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ReactionRow(reactions: List<ReactionCount>, noteId: String, author: String, modifier: Modifier = Modifier, trailing: Boolean = false, zaps: ZapTotal? = null) {
    val zapped = zaps?.takeIf { it.count > 0u }
    if (reactions.isEmpty() && zapped == null) return
    // long press on a chip: who reacted, opened on that reaction (iOS reactorsTarget)
    var reactorsFocus by remember(noteId) { mutableStateOf<String?>(null) }
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(6.dp, if (trailing) Alignment.End else Alignment.Start),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        zapped?.let { ZapChip(it) { reactorsFocus = ZAP_FOCUS } }
        reactions.forEach { ReactionChip(it, noteId, author) { reactorsFocus = it.content + "|" + (it.url ?: "") } }
    }
    reactorsFocus?.let { ReactorsSheet(noteId, it) { reactorsFocus = null } }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ReactionChip(r: ReactionCount, noteId: String, author: String, onLongPress: () -> Unit) {
    val model = LocalAppModel.current
    val dark = LocalDarkTheme.current
    val haptic = LocalHapticFeedback.current
    val accent = MaterialTheme.colorScheme.primary
    val label = (if (r.content == "+") stringResource(R.string.like) else r.content) + " " + r.count
    // on the opened post a long press on a custom emoji asks which: the emoji, or who reacted
    val emoji = reactionEmoji(r.content, r.url)
    val openEmoji = LocalOpenEmoji.current
    var asking by remember { mutableStateOf(false) }
    Row(
        Modifier
            .background(if (r.mine) Theme.accentBg(dark) else MaterialTheme.colorScheme.surfaceContainer, CircleShape)
            .border(if (r.mine) 1.dp else 0.5.dp, if (r.mine) accent else MaterialTheme.colorScheme.outlineVariant, CircleShape)
            .combinedClickable(onClick = {
                if (model.npub == null) model.askToStart()
                if (!model.canPost || noteId.isEmpty()) return@combinedClickable
                runCatching {
                    if (r.mine) model.engine.unreact(noteId, r.content, r.url) else model.engine.reactWith(noteId, author, r.content, r.url)
                }
                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
            }, onLongClick = { if (emoji != null && openEmoji != null) asking = true else if (noteId.isNotEmpty()) onLongPress() })
            .padding(horizontal = 8.dp, vertical = 3.dp)
            .semantics { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (emoji != null && openEmoji != null) DropdownMenu(asking, { asking = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.emoji_show_large)) }, { asking = false; openEmoji(listOf(emoji)) }, leadingIcon = { Icon(Ph.MagnifyingGlassPlus, null) })
            DropdownMenuItem({ Text(stringResource(R.string.reactors_title)) }, { asking = false; onLongPress() }, leadingIcon = { Icon(Ph.Users, null) })
        }
        ReactionContent(r.content, r.url, 15.dp)
        Text("${r.count}", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = if (r.mine) accent else MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/**
 * ♡ sends the default reaction and turns into what was sent; 😊 opens the picker
 * (iOS ReactionButtons). Disabled without a key that can sign. In a list the two icons are 22 dp apart, as on iOS.
 */
@Composable
fun ReactionButtons(noteId: String, author: String, reacted: Boolean, settings: Settings) {
    val model = LocalAppModel.current
    var sent by remember(noteId) { mutableStateOf<ReactionChoice?>(null) }
    val enabled = model.canPost
    val buttons = LocalPostButtons.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    AsksToStartWhenSignedOut(model) { Row(horizontalArrangement = Arrangement.spacedBy(buttons.reactionGap), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = {
            val c = ReactionChoice(settings.defaultReaction, settings.defaultReactionUrl.ifEmpty { null })
            if (runCatching { model.engine.reactWith(noteId, author, c.content, c.url) }.isSuccess) {
                sent = c
                RecentReactions.noteUsed(settings, c)
            }
        }, enabled = enabled, modifier = Modifier.size(buttons.size)) {
            val s = sent
            when {
                s != null && s.content != "+" && s.content != "❤️" -> ReactionContent(s.content, s.url, 18.dp)
                s != null || reacted -> Icon(Ph.HeartFill, stringResource(R.string.react_default, settings.defaultReactionLabel), Modifier.size(18.dp), tint = Theme.pink)
                else -> Icon(Ph.Heart, stringResource(R.string.react_default, settings.defaultReactionLabel), Modifier.size(18.dp), tint = secondary)
            }
        }
        IconButton(onClick = { model.reactionTarget = ReactionTarget(noteId, author) { sent = it } }, enabled = enabled, modifier = Modifier.size(buttons.size)) {
            Icon(Ph.Smiley, stringResource(R.string.pick_reaction), Modifier.size(18.dp), tint = secondary)
        }
    } }
}

/** Settings: the default reaction (the ♡ button), chosen in the emoji picker (iOS DefaultReactionSetting). */
@Composable
fun DefaultReactionRow(settings: Settings) {
    var picking by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable { picking = true }.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.default_reaction), Modifier.weight(1f))
        ReactionContent(settings.defaultReactionLabel, settings.defaultReactionUrl.ifEmpty { null }, 24.dp)
    }
    if (picking) {
        EmojiPicker(onDismiss = { picking = false }) { c ->
            settings.defaultReaction = c.content
            settings.defaultReactionUrl = c.url ?: ""
            picking = false
        }
    }
}
