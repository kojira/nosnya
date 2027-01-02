package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.EmojiSetInfo

/** The emoji of a set, and whether we use it (iOS EmojiSetView). */
@Composable
fun EmojiSetPage(model: AppModel, page: EmojiScreen.SetView) {
    LaunchedEffect(page) { page.refresh() }
    OnCoreChange(model, page) { page.read() }
    val set = page.set
    Scaffold(topBar = { BackTopBar(set?.info?.title ?: stringResource(R.string.kind_emoji_set), model.emojiScreens::back) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            EmojiWorkNotice(model, page.work)
            EmojiGrid {
                when {
                    set != null && set.info.deleted -> {
                        line("deleted") { Footnote(stringResource(R.string.emoji_set_deleted)) }
                        if (set.info.used && model.canPost) line("use") { Box(contentAlignment = Alignment.Center) { UseButton(page, set.info) } }
                    }
                    set != null && set.info.found -> {
                        line("header") { Header(model, page, set.info) }
                        emojiCells(set.emojis) { model.emojiScreens.showLarge(listOf(it), inSet = true) }
                    }
                    page.waited -> line("missing") { Footnote(stringResource(R.string.emoji_set_missing)) }
                    else -> line("waiting") { Waiting() }
                }
            }
        }
    }
}

/** Emoji side by side; only those on screen are loaded. */
@Composable
fun EmojiGrid(modifier: Modifier = Modifier, content: LazyGridScope.() -> Unit) {
    LazyVerticalGrid(
        GridCells.Adaptive(52.dp), modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp), content = content,
    )
}

fun LazyGridScope.emojiCells(emojis: List<CustomEmoji>, tap: (CustomEmoji) -> Unit) {
    items(emojis, key = { it.key }, contentType = { "emoji" }) { e ->
        Box(Modifier.size(52.dp).clickable(role = Role.Button) { tap(e) }, contentAlignment = Alignment.Center) { EmojiImage(e, 40.dp, e.shortcode) }
    }
}

/** the same name and picture */
val CustomEmoji.key: String get() = "$shortcode $url"

// wraps when the text is large
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Header(model: AppModel, page: EmojiScreen.SetView, info: EmojiSetInfo) {
    FlowRow(
        Modifier.fillMaxWidth().padding(bottom = 12.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(Modifier.padding(end = 12.dp).align(Alignment.CenterVertically)) {
            Text(info.author, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(pluralStringResource(R.plurals.emoji_count, info.count.toInt(), info.count.toInt()), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (model.canPost) UseButton(page, info)
    }
}

@Composable
private fun UseButton(page: EmojiScreen.SetView, info: EmojiSetInfo) {
    OutlinedButton(onClick = page::toggleUse, enabled = !page.work.busy) {
        if (info.used) ButtonLabel(Ph.MinusCircle, stringResource(R.string.emoji_set_unuse), page.work.busy)
        else ButtonLabel(Ph.Plus, stringResource(R.string.emoji_set_use), page.work.busy)
    }
}
