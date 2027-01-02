package io.kojira.nosnya

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.compose.rememberAsyncImagePainter
import coil3.request.ImageRequest
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.Segment

/** Shows custom emoji large. Set on the opened post only: elsewhere a tap opens the post (iOS openEmoji). */
val LocalOpenEmoji = staticCompositionLocalOf<((List<CustomEmoji>) -> Unit)?> { null }

/** The custom emoji of a text, each once. */
fun customEmojis(segments: List<Segment>): List<CustomEmoji> =
    segments.filterIsInstance<Segment.Emoji>().map { CustomEmoji(it.shortcode, it.url, "") }.distinct()

/** The custom emoji of a reaction; null for a character. */
fun reactionEmoji(content: String, url: String?): CustomEmoji? = url?.let { CustomEmoji(content.trim(':'), it, "") }

@Composable
fun Modifier.opensEmoji(emoji: CustomEmoji?, open: ((List<CustomEmoji>) -> Unit)?): Modifier {
    if (emoji == null || open == null) return this
    return clickable(onClickLabel = stringResource(R.string.emoji_show_large), role = Role.Button) { open(listOf(emoji)) }
}

@Composable
fun Modifier.opensEmoji(emoji: Segment.Emoji, open: ((List<CustomEmoji>) -> Unit)?): Modifier =
    opensEmoji(CustomEmoji(emoji.shortcode, emoji.url, ""), open)

private val SIDE = 280.dp

/** One emoji in its own shape, its name, and what can be done with it. A tap beside it closes it (iOS EmojiViewer). */
@Composable
fun LargeEmojiView(model: AppModel, shown: EmojiScreen.Large) {
    val emoji = shown.emoji
    val close = { model.emojiScreens.back() }
    val closeLabel = stringResource(R.string.close)
    OnCoreChange(model, emoji) { shown.readDetails() }
    Box(
        Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface.copy(alpha = 0.95f)).pointerInput(shown) { detectTapGestures { close() } },
        contentAlignment = Alignment.Center,
    ) {
        // the same for TalkBack
        Box(Modifier.matchParentSize().semantics { contentDescription = closeLabel; role = Role.Button; onClick { close(); true } })
        Column(
            Modifier.safeDrawingPadding().verticalScroll(rememberScrollState()).padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            LargePicture(emoji)
            Box(Modifier.pointerInput(Unit) { detectTapGestures { } }) {
                SelectionContainer {
                    Text(":${emoji.shortcode}:", style = MaterialTheme.typography.titleLarge, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.Center)
                }
            }
            EmojiWorkNotice(model, shown.work)
            Actions(model, shown)
            if (shown.emojis.size > 1) Others(shown)
        }
    }
}

@Composable
private fun LargePicture(emoji: CustomEmoji) {
    val context = LocalContext.current
    val px = with(LocalDensity.current) { SIDE.roundToPx() }
    // at this size: one decoded smaller for a line of text is not blown up
    val painter = rememberAsyncImagePainter(remember(emoji.url, px) { ImageRequest.Builder(context).data(emoji.url).size(px).build() }, contentScale = ContentScale.Fit)
    val state by painter.state.collectAsState()
    when (state) {
        is AsyncImagePainter.State.Success -> {
            val size = painter.intrinsicSize
            // a tiny picture is not blown up to a blur
            val fit = minOf(SIDE.value / maxOf(1f, size.width), SIDE.value / maxOf(1f, size.height), 4f)
            Image(
                painter, emoji.shortcode,
                Modifier.size((size.width * fit).dp, (size.height * fit).dp).pointerInput(Unit) { detectTapGestures { } },
                contentScale = ContentScale.Fit,
            )
        }
        is AsyncImagePainter.State.Error -> Box(Modifier.size(SIDE, 120.dp), contentAlignment = Alignment.Center) {
            IconLine(Ph.ImageBroken, stringResource(R.string.could_not_load))
        }
        else -> Box(Modifier.size(120.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(32.dp)) }
    }
}

@Composable
private fun Actions(model: AppModel, shown: EmojiScreen.Large) {
    val d = shown.details ?: return
    if (d.have) {
        IconLine(Ph.Check, stringResource(R.string.emoji_have))
    } else if (d.canAdd) {
        Button(onClick = shown::add, enabled = !shown.work.busy) { ButtonLabel(Ph.Plus, stringResource(R.string.emoji_add_mine), shown.work.busy) }
    }
    val set = d.set
    if (set != null && !shown.inSet) {
        OutlinedButton(onClick = { model.emojiScreens.openSet(set) }, enabled = !shown.work.busy) { ButtonLabel(Ph.SquaresFour, stringResource(R.string.emoji_view_set)) }
    }
}

@Composable
private fun Others(shown: EmojiScreen.Large) {
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        shown.emojis.forEachIndexed { i, e ->
            Box(
                Modifier.clip(RoundedCornerShape(8.dp)).background(if (i == shown.index) Theme.accentBg(LocalDarkTheme.current) else Color.Transparent)
                    .selectable(i == shown.index, enabled = !shown.work.busy, role = Role.Tab) { shown.choose(i) }.padding(8.dp),
            ) { EmojiImage(e, 32.dp, e.shortcode) }
        }
    }
}

/** A custom emoji whole in a square. */
@Composable
fun EmojiImage(emoji: CustomEmoji, size: Dp, description: String? = null) {
    AsyncImage(emoji.url, description, Modifier.size(size), contentScale = ContentScale.Fit)
}

@Composable
fun IconLine(icon: ImageVector, text: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(icon, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun ButtonLabel(icon: ImageVector, text: String, busy: Boolean = false) {
    if (busy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp) else Icon(icon, null, Modifier.size(18.dp))
    Text(text, Modifier.padding(start = 8.dp))
}
