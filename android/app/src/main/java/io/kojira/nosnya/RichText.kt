package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withLink
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.Segment

/** Where taps in post text go; screens that can open profiles / searches / notes provide these. */
class RichTextActions(
    val openProfile: (String) -> Unit = {},
    val openHashtag: (String) -> Unit = {},
    /** a post by id, with the channel its quotes go to ([quoteChannel]) */
    private val pushNote: (String, String?) -> Unit = { _, _ -> },
    /** the timeline around the time of a post */
    val openMoment: (FeedRow) -> Unit = {},
    /** a song's screen, by song event id */
    val openSong: (String) -> Unit = {},
    /** a new drawing (after "use this palette" on a palette card) */
    val startDrawing: (pixel: Boolean, grid: Int) -> Unit = { _, _ -> },
    /** the channel that quotes of the posts opened from here go to; null: the timeline (iOS QuoteDestination) */
    private val quoteChannel: String? = null,
) {
    val openNote: (String) -> Unit = { pushNote(it, quoteChannel) }

    fun quotingTo(channel: String?) = RichTextActions(openProfile, openHashtag, pushNote, openMoment, openSong, startDrawing, channel)
}

val LocalRichTextActions = compositionLocalOf { RichTextActions() }

/** Posts opened from `content` are quoted into `channel`; null: to the timeline (iOS OpenNoteAction.quoting). */
@Composable
fun QuotingTo(channel: String?, content: @Composable () -> Unit) {
    val actions = LocalRichTextActions.current
    CompositionLocalProvider(LocalRichTextActions provides remember(actions, channel) { actions.quotingTo(channel) }, content = content)
}

/**
 * The body of a post from the core's segments (iOS RichContent): text with links,
 * mentions, hashtags and custom emoji in one Text, then image thumbnails, a link
 * card, the quoted notes (one card, or several side by side) and naddr cards.
 * Shared by chat and the timeline. `shorten`: only the start of a very long text (quote cards).
 * `foldId`: the post, where a long text is folded behind "Show more" (lists).
 */
@Composable
fun RichContent(segments: List<Segment>, fontSize: Float, foreground: Color, linkColor: Color, depth: Int = 0, settings: Settings, shorten: Boolean = false, foldId: String? = null) {
    val quotes = if (depth > 0) emptyList() else segments.filterIsInstance<Segment.Quote>()
    val images = segments.filterIsInstance<Segment.Image>().map { it.url }
    val videos = segments.filterIsInstance<Segment.Video>()
    // images and videos in the order the post has them
    val media = segments.mapNotNull {
        when (it) {
            is Segment.Image -> MediaItem(it.url, video = false)
            is Segment.Video -> MediaItem(it.url, video = true)
            else -> null
        }
    }
    val grid = media.size > GRID_ABOVE
    val links = segments.filterIsInstance<Segment.Link>().map { it.url }
    val addrs = if (depth > 0) emptyList() else segments.filterIsInstance<Segment.Addr>()
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        (segments.firstOrNull() as? Segment.Song)?.let { key(it.id) { SongCard(fixedId = it.id) } }
        if (hasText(segments, depth)) {
            val text = trimmedForQuotes(segments, depth).let { if (grid) withoutTrailingMedia(it) else it }
            if (foldId != null) key(foldId) { FoldedText(foldId, text, fontSize, foreground, linkColor, showQuoteInline = depth > 0) }
            else if (shorten) ShortenedText(text, fontSize, foreground, linkColor, showQuoteInline = depth > 0)
            else InlineText(text, fontSize, foreground, linkColor, showQuoteInline = depth > 0)
        }
        if (grid) MediaGrid(media)
        else media.forEach { if (it.video) InlineVideo(it.url) else InlineImage(it.url, images) }
        // one card for the first link, like most clients
        if (settings.linkPreviews && images.isEmpty() && videos.isEmpty()) links.firstOrNull()?.let { LinkCard(it) }
        when {
            quotes.size == 1 -> QuoteCard(quotes[0].id, quotes[0].relays, depth, settings)
            quotes.size > 1 -> QuoteStrip(quotes, depth, settings)
        }
        addrs.take(2).forEach {
            key(it.kind.toString() + ":" + it.pubkey + ":" + it.identifier) {
                when {
                    it.kind == 30078u && it.identifier.startsWith("sfx-song/") -> SongCard(pubkey = it.pubkey, identifier = it.identifier, relays = it.relays)
                    it.kind == 31899u && it.identifier.startsWith("palette-") -> PaletteCard(it.pubkey, it.identifier, it.relays)
                    it.kind == 31892u -> DrawingCard(it.pubkey, it.identifier)
                    else -> AddrCard(it, settings)
                }
            }
        }
    }
}

/** drop quotes and naddrs (shown as cards) and the line break that only separated the text from them */
private fun trimmedForQuotes(segments: List<Segment>, depth: Int): List<Segment> {
    if (depth > 0 || segments.none { it is Segment.Quote || it is Segment.Addr }) return segments
    val out = segments.filter { it !is Segment.Quote && it !is Segment.Addr }.toMutableList()
    while (true) {
        val last = out.lastOrNull() as? Segment.Text ?: break
        val t = last.text.trim()
        if (t.isEmpty()) out.removeAt(out.lastIndex) else { out[out.lastIndex] = Segment.Text(t); break }
    }
    return out
}

/** many pictures make a grid: the line breaks between their URLs are not part of the text */
private fun withoutTrailingMedia(segments: List<Segment>): List<Segment> {
    val out = segments.toMutableList()
    while (true) {
        when (val last = out.lastOrNull()) {
            is Segment.Image, is Segment.Video -> out.removeAt(out.lastIndex)
            is Segment.Text -> {
                out.removeAt(out.lastIndex)
                val end = last.text.trimEnd()
                if (end.isNotEmpty()) return out + Segment.Text(end)
            }
            else -> return out
        }
    }
}

private fun hasText(segments: List<Segment>, depth: Int) = segments.any {
    when (it) {
        is Segment.Image, is Segment.Video, is Segment.Song -> false
        is Segment.Quote, is Segment.Addr -> depth > 0
        is Segment.Text -> it.text.isNotBlank()
        else -> true
    }
}

/**
 * Inline segments as text; custom emoji are inline images at 1.3× the text size.
 * Runs of emoji-only lines are drawn as tiles with no gap between lines (iOS InlineText).
 */
@Composable
fun InlineText(segments: List<Segment>, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean = false, maxLines: Int = Int.MAX_VALUE) {
    val blocks = remember(segments) {
        val lines = EmojiLines.splitLines(segments)
        val emojiOnly = lines.map(EmojiLines::isEmojiOnly)
        if (emojiOnly.any { it }) EmojiLines.blocks(lines, emojiOnly) else null
    }
    if (blocks == null || maxLines != Int.MAX_VALUE) {
        InlineRun(segments, fontSize, foreground, linkColor, showQuoteInline, maxLines)
        return
    }
    InlineBlocks(blocks, fontSize, foreground, linkColor, showQuoteInline)
}

/** Runs of emoji-only lines and of other lines, one under another. */
@Composable
fun InlineBlocks(blocks: List<EmojiLines.Block>, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean) {
    Column {
        blocks.forEach { b ->
            if (b.emoji) EmojiRows(b.lines, fontSize)
            else InlineRun(EmojiLines.join(b.lines), fontSize, foreground, linkColor, showQuoteInline, Int.MAX_VALUE)
        }
    }
}

/** One Text from inline segments. */
@Composable
fun InlineRun(
    segments: List<Segment>, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean, maxLines: Int,
    onTextLayout: (TextLayoutResult) -> Unit = {},
) {
    val actions = LocalRichTextActions.current
    val openEmoji = LocalOpenEmoji.current
    val linkStyle = TextLinkStyles(SpanStyle(color = linkColor))
    val text = remember(segments, linkColor, showQuoteInline) {
        buildAnnotatedString {
            segments.forEachIndexed { i, s ->
                when (s) {
                    // drop the newline right before trailing images
                    is Segment.Text -> append(if (onlyMediaAfter(i, segments)) s.text.trim() else s.text)
                    is Segment.Link -> withLink(LinkAnnotation.Url(s.url, linkStyle)) { append(shortUrl(s.url)) }
                    is Segment.Emoji -> appendInlineContent(s.url, ":${s.shortcode}:")
                    is Segment.Mention -> withLink(LinkAnnotation.Clickable("p:${s.pubkey}", linkStyle) { actions.openProfile(s.pubkey) }) {
                        withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append("@${s.label}") }
                    }
                    is Segment.Hashtag -> withLink(LinkAnnotation.Clickable("t:${s.tag}", linkStyle) { actions.openHashtag(s.tag) }) { append("#${s.tag}") }
                    is Segment.Quote -> if (showQuoteInline) {
                        withLink(LinkAnnotation.Clickable("e:${s.id}", linkStyle) { actions.openNote(s.id) }) { append("note:${s.id.take(8)}…") }
                    }
                    is Segment.Addr -> withStyle(SpanStyle(color = linkColor)) { append("${s.kind}:${s.identifier}") }
                    is Segment.Image, is Segment.Video, is Segment.Song -> {}
                }
            }
        }
    }
    val emoji = segments.filterIsInstance<Segment.Emoji>()
    val inline = remember(emoji, openEmoji) {
        emoji.associate { e ->
            e.url to InlineTextContent(Placeholder(1.3.em, 1.3.em, PlaceholderVerticalAlign.TextCenter)) {
                AsyncImage(model = e.url, contentDescription = ":${e.shortcode}:", modifier = Modifier.opensEmoji(e, openEmoji))
            }
        }
    }
    Text(text, color = foreground, inlineContent = inline, maxLines = maxLines, overflow = TextOverflow.Ellipsis, onTextLayout = onTextLayout, style = MaterialTheme.typography.bodyLarge.copy(fontSize = fontSize.sp))
}

private fun onlyMediaAfter(i: Int, segments: List<Segment>): Boolean {
    val rest = segments.drop(i + 1)
    return rest.isNotEmpty() && rest.all { it is Segment.Image || it is Segment.Video }
}

fun shortUrl(url: String): String {
    val s = url.removePrefix("https://").removePrefix("http://")
    return if (s.length > 40) s.take(38) + "…" else s
}
