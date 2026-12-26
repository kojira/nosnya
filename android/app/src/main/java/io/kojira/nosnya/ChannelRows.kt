package io.kojira.nosnya

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.CategoryCount
import uniffi.nosnya_core.ChannelRow

/** The core's name of the adult category (shown only when allowed in settings). */
const val ADULT_CATEGORY = "成人向け"

/** "カテゴリ" with one row per category (icon, name, count), plus 成人向け when allowed. */
fun LazyListScope.categoryItems(categories: List<CategoryCount>, showAdult: Boolean, onOpen: (String) -> Unit) {
    item {
        Text(
            stringResource(R.string.categories),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp),
        )
    }
    items(categories, key = { it.name }) { c -> CategoryRow(categoryIcon(c.name), MaterialTheme.colorScheme.primary, categoryLabel(c.name), "${c.count}") { onOpen(c.name) } }
    if (showAdult) item { CategoryRow(Ph.Warning, Theme.warning, stringResource(R.string.adult), "") { onOpen(ADULT_CATEGORY) } }
    if (categories.isEmpty()) item { LoadingNote(stringResource(R.string.loading_categories)) }
}

@Composable
private fun CategoryRow(icon: ImageVector, tint: androidx.compose.ui.graphics.Color, label: String, count: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(20.dp), tint = tint)
        Spacer(Modifier.width(12.dp))
        Text(label, Modifier.weight(1f))
        Text(count, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    HorizontalDivider(Modifier.padding(start = 48.dp))
}

/** iOS CategoryRoute.icon */
private fun categoryIcon(name: String): ImageVector = when (name) {
    "雑談" -> Ph.ChatCenteredText
    "Nostr" -> Ph.Lightning
    "技術・開発" -> Ph.Code
    "AI・bot" -> Ph.Cpu
    "ゲーム" -> Ph.GameController
    "アニメ・マンガ" -> Ph.Sparkle
    "スポーツ・実況" -> Ph.SoccerBall
    "趣味" -> Ph.Palette
    "創作" -> Ph.PencilSimple
    "地域" -> Ph.MapTrifold
    "ニュース・情報" -> Ph.Newspaper
    "お金・暗号資産" -> Ph.CurrencyDollar
    "海外" -> Ph.Globe
    else -> Ph.SquaresFour
}

/** A channel in a list: icon, name, adult / category tags, last time, last message (iOS ChannelRowView). */
@Composable
fun ChannelRowView(ch: ChannelRow, settings: Settings, modifier: Modifier = Modifier) {
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        ChannelIcon(ch.picture.ifEmpty { null }, ch.id, ch.name, 48.dp, dark)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(ch.name, fontSize = (settings.bodySize + 1).sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                    if (ch.nsfw) Text(stringResource(R.string.adult), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = Theme.warning)
                    ch.category?.let { Text(categoryLabel(it), style = MaterialTheme.typography.labelSmall, color = secondary, maxLines = 1) }
                }
                if (ch.lastAt > 0u) Text(TimeFormat.string(ch.lastAt, settings), fontSize = 12.sp, color = secondary)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                if (System.currentTimeMillis() / 1000 - ch.lastAt.toLong() < 600) {
                    Box(Modifier.size(7.dp).background(Theme.ok(dark), CircleShape))
                }
                val preview = when {
                    ch.lastAuthor.isNotEmpty() -> "${ch.lastAuthor}: ${ch.lastContent}"
                    ch.about.isNotEmpty() -> ch.about
                    else -> ch.category?.let { categoryLabel(it) } ?: stringResource(R.string.no_messages_yet)
                }
                Text(preview, fontSize = (settings.bodySize - 1).sp, color = secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** Category names come from the core in Japanese (NIP-32 labels); shown in the app language. */
@Composable
fun categoryLabel(name: String): String {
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
        ADULT_CATEGORY -> R.string.adult
        else -> return name
    }
    return stringResource(id)
}
