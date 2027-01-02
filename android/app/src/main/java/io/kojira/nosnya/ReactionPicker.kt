package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.CustomEmoji

/**
 * The emoji picker sheet, the same everywhere (iOS EmojiPicker): recent,
 * frequent, every standard emoji by category with a jump bar, the user's custom
 * emoji (NIP-51 kind 10030) and search (Japanese / English / :shortcode).
 * `keepOpen` (composer palette): stays open so several can be entered, and each
 * pick counts as used; otherwise the caller records a reaction that was sent
 * (RecentReactions.noteUsed). `header` goes above the search field.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EmojiPicker(onDismiss: () -> Unit, keepOpen: Boolean = false, header: @Composable () -> Unit = {}, onPick: (ReactionChoice) -> Unit) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    val settings = model.settings
    var custom by remember { mutableStateOf(emptyList<CustomEmoji>()) }
    var groups by remember { mutableStateOf(emptyList<EmojiCategory>()) }
    var query by remember { mutableStateOf("") }
    var hits by remember { mutableStateOf(emptyList<String>()) }
    var jumped by remember { mutableStateOf<String?>(null) }
    // read once when opened, so a pick does not move the grid under the finger
    val recent = remember { RecentReactions.read(settings.recentReactions) }
    val grid = rememberLazyGridState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { groups = withContext(Dispatchers.IO) { EmojiCatalog.groups(context) } }
    OnCoreChange(model) { val n = model.read { it.myEmojis() }; if (n != custom) custom = n }
    LaunchedEffect(query, groups) {
        hits = withContext(Dispatchers.Default) { EmojiCatalog.search(groups, query.trim(':', ' ')) }
    }
    val q = query.trim(':', ' ')
    val shownCustom = if (q.isEmpty()) custom else custom.filter { it.shortcode.contains(q, true) || it.set.contains(q, true) }
    val customGroups = shownCustom.groupBy { it.set }.toList()
    val pick = { c: ReactionChoice ->
        onPick(c)
        if (keepOpen) RecentReactions.noteUsed(settings, c) else onDismiss()
    }
    // section header positions in the grid, for the jump bar
    val starts = mutableMapOf<String, Int>()
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxHeight(0.85f)) {
            header()
            OutlinedTextField(
                query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 12.dp), singleLine = true,
                leadingIcon = { Icon(Ph.MagnifyingGlass, null) }, placeholder = { Text(stringResource(R.string.search_emoji)) },
            )
            if (q.isEmpty()) {
                val bar = buildList {
                    if (recent.isNotEmpty()) add(Triple("recent", Ph.Clock, stringResource(R.string.recent)))
                    add(Triple("frequent", Ph.ThumbsUp, stringResource(R.string.frequent)))
                    groups.forEach { add(Triple(it.key, it.icon, stringResource(it.title))) }
                    if (custom.isNotEmpty() || model.canPost) add(Triple("custom", Ph.StarFill, stringResource(R.string.custom_emoji)))
                }
                CategoryBar(bar, jumped) { key -> jumped = key; starts[key]?.let { scope.launch { grid.scrollToItem(it) } } }
            }
            LazyVerticalGrid(GridCells.Adaptive(44.dp), Modifier.fillMaxWidth().padding(horizontal = 12.dp), state = grid) {
                var index = 0
                fun section(key: String, title: String, items: List<ReactionChoice>) {
                    starts[key] = index
                    header(title)
                    items(items, key = { "$key/${it.content} ${it.url}" }) { c -> PickerCell(c.content, c.url) { pick(c) } }
                    index += 1 + items.size
                }
                if (q.isEmpty()) {
                    if (recent.isNotEmpty()) section("recent", context.getString(R.string.recent), recent)
                    section("frequent", context.getString(R.string.frequent), EmojiCatalog.FREQUENT.map { ReactionChoice(it) })
                    groups.forEach { g -> section(g.key, context.getString(g.title), g.emoji.map { ReactionChoice(it) }) }
                } else if (hits.isNotEmpty()) {
                    section("hits", context.getString(R.string.emoji), hits.map { ReactionChoice(it) })
                }
                val customStart = index
                if (q.isEmpty() && model.canPost) {
                    item(key = "edit", span = { GridItemSpan(maxLineSpan) }, contentType = "edit") {
                        Box { TextButton(onClick = { model.emojiScreens.show(EmojiScreen.Own(model)) }) {
                            ButtonLabel(if (custom.isEmpty()) Ph.Plus else Ph.PencilSimple, stringResource(if (custom.isEmpty()) R.string.emoji_add_custom else R.string.emoji_edit_custom))
                        } }
                    }
                    index += 1
                }
                customGroups.forEach { (set, list) ->
                    section("custom/$set", set.ifEmpty { context.getString(R.string.custom_emoji) }, list.map { ReactionChoice(":${it.shortcode}:", it.url) }.distinct())
                }
                starts["custom"] = customStart
                if (q.isNotEmpty() && hits.isEmpty() && shownCustom.isEmpty()) note(context.getString(R.string.no_results))
                if (q.isEmpty() && custom.isEmpty() && !model.canPost) note(context.getString(R.string.custom_emoji_footer))
            }
        }
    }
}

private fun LazyGridScope.header(text: String) = item(span = { GridItemSpan(maxLineSpan) }, contentType = "header") {
    Text(text, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 10.dp, bottom = 4.dp))
}

private fun LazyGridScope.note(text: String) = item(span = { GridItemSpan(maxLineSpan) }, contentType = "note") {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(vertical = 12.dp))
}

/** Category icons to jump to, like the system emoji keyboard. */
@Composable
private fun CategoryBar(items: List<Triple<String, ImageVector, String>>, selected: String?, onJump: (String) -> Unit) {
    val accent = MaterialTheme.colorScheme.primary
    LazyRow(Modifier.fillMaxWidth().padding(vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        items(items, key = { it.first }) { (key, icon, name) ->
            val on = key == selected
            Box(
                Modifier.size(40.dp, 34.dp).background(if (on) accent.copy(alpha = 0.15f) else androidx.compose.ui.graphics.Color.Transparent, RoundedCornerShape(8.dp))
                    .clickable(onClickLabel = name) { onJump(key) },
                contentAlignment = Alignment.Center,
            ) { Icon(icon, name, Modifier.size(20.dp), tint = if (on) accent else MaterialTheme.colorScheme.onSurfaceVariant) }
        }
    }
}

/** A tappable reaction glyph in the picker grid. */
@Composable
fun PickerCell(content: String, url: String?, onPick: () -> Unit) {
    Box(Modifier.size(44.dp).clickable(onClick = onPick), contentAlignment = Alignment.Center) {
        ReactionContent(content, url, 28.dp)
    }
}

/** What the root-level picker reacts to (iOS ReactionTarget). `onSent` updates the ♡ button that opened it. */
class ReactionTarget(val noteId: String, val author: String, val onSent: (ReactionChoice) -> Unit = {})

/** Presents the picker for `model.reactionTarget` from the app root (iOS ReactionPickerHost). */
@Composable
fun ReactionPickerHost(model: AppModel) {
    val t = model.reactionTarget ?: return
    EmojiPicker(onDismiss = { model.reactionTarget = null }) { c ->
        if (runCatching { model.engine.reactWith(t.noteId, t.author, c.content, c.url) }.isSuccess) {
            RecentReactions.noteUsed(model.settings, c)
            t.onSent(c)
        }
    }
}
