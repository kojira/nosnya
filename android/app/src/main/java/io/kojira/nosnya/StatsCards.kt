package io.kojira.nosnya

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.text.NumberFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import uniffi.nosnya_core.OwnStats
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.StatsBar
import uniffi.nosnya_core.StatsChannel
import uniffi.nosnya_core.StatsPeriod
import uniffi.nosnya_core.StatsPerson
import uniffi.nosnya_core.StatsPost

/** People shown before the list is opened. */
private const val FIRST_PEOPLE = 10
/** From this text size on, the numbers of a person go under the name. */
private const val LARGE_TEXT = 1.5f

/** Digits of one width: counts do not jump while they grow. */
fun TextStyle.tabular() = copy(fontFeatureSettings = "tnum")

fun statsDate(at: ULong): String = statsFormat("yMMMd").format(Instant.ofEpochSecond(at.toLong()).atZone(ZoneId.systemDefault()))

fun statsFormat(skeleton: String): DateTimeFormatter =
    DateTimeFormatter.ofPattern(android.text.format.DateFormat.getBestDateTimePattern(appLocale, skeleton), appLocale)

/** Each card takes only what it shows, so it is drawn again only when that changes. */
@Composable
fun StatsCards(s: OwnStats, visit: StatsVisit, stack: NavStack<PostRoute>) {
    if (s.people.isNotEmpty()) PeopleCard(s.people, visit, stack)
    if (s.bars.isNotEmpty()) BarsCard(s.bars, s.characters, s.charactersPerPost, s.countedFrom, visit.period)
    if (s.hours.isNotEmpty()) StatsCard(stringResource(R.string.stats_hours), Ph.ClockFill) { StatsHours(s.hours) }
    if (s.posts.isNotEmpty()) PostsCard(s.posts, stack)
    if (s.reactionsUsed.isNotEmpty() || s.reactionsReceived.isNotEmpty()) ReactionsCard(s.reactionsUsed, s.reactionsReceived)
    if (s.channels.isNotEmpty()) ChannelsCard(s.channels, stack)
}

/** `note`: beside the title, where it does not move what is below. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatsCard(title: String, icon: ImageVector, note: String? = null, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer, RoundedCornerShape(14.dp)).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(Modifier.padding(end = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(icon, null, Modifier.size(20.dp))
                Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            }
            if (note != null) Text(note, Modifier.align(Alignment.CenterVertically), style = MaterialTheme.typography.bodySmall.tabular(), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        content()
    }
}

@Composable
private fun BarsCard(bars: List<StatsBar>, characters: ULong, perPost: UInt?, countedFrom: ULong?, period: StatsPeriod) {
    StatsCard(stringResource(R.string.stats_bars), Ph.ChartBarFill, countedFrom?.let { stringResource(R.string.stats_from, statsDate(it)) }) {
        Totals(bars, characters, perPost)
        StatsBars(bars, period)
    }
}

/** What the bars add up to, and how much was written. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Totals(bars: List<StatsBar>, characters: ULong, perPost: UInt?) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Total(R.string.stats_total_posts, bars.sumOf { it.count.toLong() }, R.string.stats_total_posts_spoken)
        Total(R.string.stats_total_characters, characters.toLong(), R.string.stats_total_characters_spoken)
        if (perPost != null) Total(R.string.stats_per_post, perPost.toLong(), R.string.stats_per_post_spoken)
    }
}

/** A number over its name, one element for TalkBack. */
@Composable
private fun Total(@StringRes name: Int, n: Long, @StringRes spoken: Int) {
    val number = NumberFormat.getIntegerInstance(appLocale).format(n)
    val label = stringResource(spoken, number)
    Column(Modifier.clearAndSetSemantics { contentDescription = label }, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        Text(number, style = MaterialTheme.typography.bodyMedium.tabular(), fontWeight = FontWeight.SemiBold)
        Text(stringResource(name), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** An icon and a word or number in one colour. */
@Composable
private fun Marked(icon: ImageVector, text: String, color: Color, style: TextStyle, textColor: Color = color) {
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(14.dp), tint = color)
        Text(text, style = style, color = textColor)
    }
}

/** In the order of the core. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PeopleCard(all: List<StatsPerson>, visit: StatsVisit, stack: NavStack<PostRoute>) {
    val open = visit.allPeople
    val small = MaterialTheme.typography.bodySmall
    StatsCard(stringResource(R.string.stats_people), Ph.UsersFill) {
        FlowRow(Modifier.clearAndSetSemantics {}, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Marked(Ph.ArrowUpRight, stringResource(R.string.stats_from_me), MaterialTheme.colorScheme.primary, small)
            Marked(Ph.ArrowDownLeft, stringResource(R.string.stats_from_them), Theme.ok(LocalDarkTheme.current), small)
        }
        Column {
            all.take(if (open) all.size else FIRST_PEOPLE).forEach { p -> PersonRow(p) { stack.push(PostRoute.Profile(p.pubkey)) } }
        }
        if (all.size > FIRST_PEOPLE) {
            Box(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button) { visit.allPeople = !open }, contentAlignment = Alignment.Center) {
                Icon(if (open) Ph.CaretUp else Ph.CaretDown, stringResource(if (open) R.string.close else R.string.stats_more_people), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

@Composable
private fun PersonRow(p: StatsPerson, onClick: () -> Unit) {
    val spoken = stringResource(R.string.stats_person, p.name, p.fromMe.toString(), p.fromThem.toString())
    val dark = LocalDarkTheme.current
    val numbers = @Composable {
        val style = MaterialTheme.typography.bodySmall.tabular().copy(fontWeight = FontWeight.SemiBold)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Marked(Ph.ArrowUpRight, p.fromMe.toString(), MaterialTheme.colorScheme.primary, style)
            Marked(Ph.ArrowDownLeft, p.fromThem.toString(), Theme.ok(dark), style)
        }
    }
    val name = @Composable { modifier: Modifier -> Text(p.name, modifier, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    Box(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 5.dp).clearAndSetSemantics { contentDescription = spoken },
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
        ) {
            Avatar(p.picture, p.pubkey, p.name, 36.dp, dark)
            if (LocalDensity.current.fontScale >= LARGE_TEXT) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) { name(Modifier); numbers() }
            } else {
                name(Modifier.weight(1f))
                numbers()
            }
        }
    }
}

/** One number of a popular post. */
private class Response(val icon: ImageVector, val color: Color, val name: String, val count: UInt)

/** In place of a text. */
private fun iconOf(kind: UInt): ImageVector = when (kind) {
    30078u -> Ph.MusicNote
    31892u -> Ph.PaintBrushFill
    30023u -> Ph.FileText
    1068u -> Ph.ChartBarHorizontal
    else -> Ph.Image
}

@Composable
private fun PostsCard(all: List<StatsPost>, stack: NavStack<PostRoute>) {
    StatsCard(stringResource(R.string.stats_posts), Ph.StarFill) {
        Column {
            all.forEachIndexed { i, p ->
                if (i > 0) HorizontalDivider(thickness = 0.5.dp)
                PostRow(p) { stack.pushNote(p.id) }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PostRow(p: StatsPost, onClick: () -> Unit) {
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodySmall.tabular()
    val responses = listOf(
        Response(Ph.HeartFill, Theme.pink, stringResource(R.string.reactions), p.reactions),
        Response(Ph.ChatCircleFill, MaterialTheme.colorScheme.primary, stringResource(R.string.reply), p.replies),
        Response(Ph.Repeat, Theme.ok(dark), stringResource(R.string.repost), p.reposts),
        Response(Ph.LightningFill, Theme.zap(dark), "Zap", p.zaps),
    ).filter { it.count > 0u }
    val parts = mutableListOf(p.text.ifEmpty { stringResource(R.string.post) })
    for (r in responses) parts += r.name + " " + pluralStringResource(R.plurals.people_count, r.count.toInt(), r.count.toInt())
    val spoken = parts.joinToString(", ")
    Box(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick)) {
        Column(Modifier.fillMaxWidth().padding(vertical = 9.dp).clearAndSetSemantics { contentDescription = spoken }, verticalArrangement = Arrangement.spacedBy(5.dp)) {
            if (p.text.isEmpty()) Icon(iconOf(p.kind), null, Modifier.size(20.dp), tint = secondary)
            else Text(p.text, style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                for (r in responses) Marked(r.icon, r.count.toString(), r.color, small, secondary)
                Text(statsDate(p.createdAt), style = small, color = secondary)
            }
        }
    }
}

@Composable
private fun ReactionsCard(used: List<ReactionCount>, received: List<ReactionCount>) {
    StatsCard(stringResource(R.string.reactions), Ph.HeartFill) {
        ReactionCounts(used, stringResource(R.string.stats_used), Ph.ArrowUpRight)
        ReactionCounts(received, stringResource(R.string.stats_received), Ph.ArrowDownLeft)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReactionCounts(all: List<ReactionCount>, title: String, icon: ImageVector) {
    if (all.isEmpty()) return
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val like = stringResource(R.string.like)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Marked(icon, title, secondary, MaterialTheme.typography.bodySmall)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (r in all) {
                Row(
                    Modifier.fillMaxRowHeight().background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape).padding(horizontal = 9.dp, vertical = 5.dp)
                        .clearAndSetSemantics { contentDescription = (if (r.content == "+") like else r.content) + " " + r.count },
                    horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically,
                ) {
                    ReactionContent(r.content, r.url, 20.dp)
                    Text(r.count.toString(), style = MaterialTheme.typography.bodySmall.tabular(), fontWeight = FontWeight.SemiBold, color = secondary)
                }
            }
        }
    }
}

@Composable
private fun ChannelsCard(all: List<StatsChannel>, stack: NavStack<PostRoute>) {
    StatsCard(stringResource(R.string.stats_channels), Ph.Hash) {
        Column {
            for (c in all) {
                val name = c.name.ifEmpty { c.id.take(8) }
                Row(
                    Modifier.fillMaxWidth().clickable(role = Role.Button) { stack.push(PostRoute.Channel(ChatRoute.Channel(c.id, c.name, c.picture))) }
                        .heightIn(min = 48.dp).padding(vertical = 5.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
                ) {
                    ChannelIcon(c.picture, c.id, name, 32.dp, LocalDarkTheme.current)
                    Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(c.count.toString(), style = MaterialTheme.typography.bodySmall.tabular(), fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
