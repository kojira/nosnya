package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.CategoryCount
import uniffi.nosnya_core.ChannelRow

private const val MODE_JOINED = 0
private const val MODE_DISCOVER = 1
private const val MODE_NEW = 2

/** Chat tab, first cut: joined channels, new channels and categories (iOS ChannelListView), read only. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChannelListScreen(model: AppModel) {
    var category by rememberSaveable { mutableStateOf<String?>(null) }
    val open = category
    if (open != null) {
        BackHandler { category = null }
        CategoryChannelsScreen(model, open) { category = null }
        return
    }
    var mode by rememberSaveable { mutableIntStateOf(MODE_JOINED) }
    var joined by remember { mutableStateOf(emptyList<ChannelRow>()) }
    var newOnes by remember { mutableStateOf(emptyList<ChannelRow>()) }
    var categories by remember { mutableStateOf(emptyList<CategoryCount>()) }
    LaunchedEffect(model.tick, mode) {
        joined = model.engine.joinedChannels().filter { !it.nsfw }
        if (mode == MODE_NEW) newOnes = model.engine.newChannels(30u, 200u, false)
        categories = model.engine.channelCategories()
    }
    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.chat)) }) }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner)) {
            item {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    val modes = listOf(MODE_JOINED to R.string.mode_joined, MODE_NEW to R.string.mode_new, MODE_DISCOVER to R.string.mode_discover)
                    modes.forEachIndexed { i, (m, label) ->
                        SegmentedButton(
                            selected = mode == m,
                            onClick = { mode = m },
                            shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                        ) { Text(stringResource(label)) }
                    }
                }
            }
            when (mode) {
                MODE_JOINED -> if (joined.isEmpty()) {
                    item {
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(stringResource(R.string.no_joined_title), style = MaterialTheme.typography.titleSmall)
                            Text(stringResource(R.string.no_joined_hint), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    categoryItems(categories) { category = it }
                } else {
                    items(joined, key = { it.id }) { ChannelRowView(it) }
                }
                MODE_NEW -> {
                    items(newOnes, key = { it.id }) { ChannelRowView(it) }
                    item {
                        Footnote(if (newOnes.isEmpty()) stringResource(R.string.finding_new) else stringResource(R.string.new_count, newOnes.size))
                    }
                }
                else -> categoryItems(categories) { category = it }
            }
        }
    }
}

private fun LazyListScope.categoryItems(categories: List<CategoryCount>, onOpen: (String) -> Unit) {
    item {
        Text(
            stringResource(R.string.categories),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp),
        )
    }
    items(categories, key = { it.name }) { c ->
        Row(
            Modifier.fillMaxWidth().clickable { onOpen(c.name) }.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(categoryLabel(c.name), Modifier.weight(1f))
            Text("${c.count}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        HorizontalDivider(Modifier.padding(start = 16.dp))
    }
    if (categories.isEmpty()) {
        item {
            Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.loading_categories), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

/** Channels of one category, most recently active first. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CategoryChannelsScreen(model: AppModel, category: String, onBack: () -> Unit) {
    var rows by remember { mutableStateOf(emptyList<ChannelRow>()) }
    LaunchedEffect(model.tick, category) {
        rows = model.engine.channelsInCategory(category, false)
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(categoryLabel(category)) },
            navigationIcon = { TextButton(onClick = onBack) { Text(stringResource(R.string.back)) } },
        )
    }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner)) {
            items(rows, key = { it.id }) { ChannelRowView(it) }
            if (rows.isEmpty()) {
                item {
                    Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.loading), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

@Composable
private fun ChannelRowView(ch: ChannelRow) {
    val dark = isSystemInDarkTheme()
    val tint = Theme.colorFor(ch.id, dark)
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(
            Modifier.size(48.dp).clip(RoundedCornerShape(14.dp)).background(tint.copy(alpha = 0.22f)),
            contentAlignment = Alignment.Center,
        ) {
            Text(ch.name.take(1), color = tint, fontSize = 20.sp, fontWeight = FontWeight.Bold)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(ch.name, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                    if (ch.nsfw) Text(stringResource(R.string.adult), style = MaterialTheme.typography.labelSmall, color = Theme.warning)
                    ch.category?.let { Text(categoryLabel(it), style = MaterialTheme.typography.labelSmall, color = secondary, maxLines = 1) }
                }
                if (ch.lastAt > 0u) Text(TimeFormat.string(ch.lastAt), style = MaterialTheme.typography.labelSmall, color = secondary)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                if (System.currentTimeMillis() / 1000 - ch.lastAt.toLong() < 600) {
                    Box(Modifier.size(7.dp).clip(CircleShape).background(Theme.ok(dark)))
                }
                val preview = when {
                    ch.lastAuthor.isNotEmpty() -> "${ch.lastAuthor}: ${ch.lastContent}"
                    ch.about.isNotEmpty() -> ch.about
                    else -> ch.category?.let { categoryLabel(it) } ?: stringResource(R.string.no_messages_yet)
                }
                Text(preview, style = MaterialTheme.typography.bodyMedium, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun Footnote(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth().padding(16.dp),
        textAlign = TextAlign.Center,
    )
}

/** Category names come from the core in Japanese (NIP-32 labels); shown in the app language. */
@Composable
private fun categoryLabel(name: String): String {
    @StringRes val id = when (name) {
        "雑談" -> R.string.cat_general
        "Nostr" -> R.string.cat_nostr
        "技術・開発" -> R.string.cat_tech
        "AI・bot" -> R.string.cat_ai
        "ゲーム" -> R.string.cat_games
        "アニメ・マンガ" -> R.string.cat_anime
        "スポーツ・実況" -> R.string.cat_sports
        "趣味" -> R.string.cat_hobbies
        "創作" -> R.string.cat_creative
        "地域" -> R.string.cat_local
        "ニュース・情報" -> R.string.cat_news
        "お金・暗号資産" -> R.string.cat_finance
        "海外" -> R.string.cat_international
        "その他" -> R.string.cat_other
        "成人向け" -> R.string.adult
        else -> return name
    }
    return stringResource(id)
}
