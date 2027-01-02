package io.kojira.nosnya

import android.icu.lang.UCharacter
import android.icu.lang.UProperty
import android.icu.text.BreakIterator
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.sp
import coil3.compose.SubcomposeAsyncImage
import uniffi.nosnya_core.Segment

/**
 * Lines that hold only emoji (custom or standard), as iOS InlineText: runs of such
 * lines are drawn with no gap between them, so emoji meant as tiles (a 3x3 picture)
 * join up; the other lines stay one text.
 */
object EmojiLines {
    class Block(val emoji: Boolean, val lines: List<List<Segment>>)

    /** segments split at newlines inside text segments; stops after `max` lines (the last one may then hold the rest) */
    fun splitLines(segments: List<Segment>, max: Int = Int.MAX_VALUE): List<List<Segment>> {
        val lines = mutableListOf(mutableListOf<Segment>())
        for (s in segments) {
            if (lines.size >= max) break
            if (s is Segment.Text) {
                s.text.split("\n", limit = if (max == Int.MAX_VALUE) 0 else max - lines.size + 1).forEachIndexed { i, part ->
                    if (i > 0) lines += mutableListOf<Segment>()
                    if (part.isNotEmpty()) lines.last() += Segment.Text(part)
                }
            } else {
                lines.last() += s
            }
        }
        return lines
    }

    fun join(lines: List<List<Segment>>): List<Segment> = buildList {
        lines.forEachIndexed { i, l ->
            if (i > 0) add(Segment.Text("\n"))
            addAll(l)
        }
    }

    /** tiles do not wrap: a line with more emoji than this is ordinary text */
    private const val MAX_TILES = 24

    /** a line with at least one emoji (and no more than fit as tiles) and nothing but emoji and spaces */
    fun isEmojiOnly(line: List<Segment>): Boolean {
        var count = 0
        for (s in line) {
            when (s) {
                is Segment.Emoji -> count++
                is Segment.Text -> for (ch in characters(s.text)) {
                    if (ch.isBlank()) continue
                    if (!isEmojiCharacter(ch)) return false
                    if (++count > MAX_TILES) return false
                }
                is Segment.Image, is Segment.Video -> continue
                else -> return false
            }
            if (count > MAX_TILES) return false
        }
        return count > 0
    }

    /** one user-perceived character (grapheme cluster) that is an emoji */
    fun isEmojiCharacter(ch: String): Boolean {
        val first = ch.codePointAt(0)
        if (UCharacter.hasBinaryProperty(first, UProperty.EMOJI_PRESENTATION)) return true
        // text-default emoji made emoji by a variation selector / joiner sequence
        return UCharacter.hasBinaryProperty(first, UProperty.EMOJI) && ch.codePointCount(0, ch.length) > 1
    }

    /** grapheme clusters of `text`, found one by one as they are read */
    fun characters(text: String): Sequence<String> = sequence {
        val it = BreakIterator.getCharacterInstance()
        it.setText(text)
        var start = it.first()
        var end = it.next()
        while (end != BreakIterator.DONE) {
            yield(text.substring(start, end))
            start = end
            end = it.next()
        }
    }

    /** runs of emoji-only lines and runs of other lines; `emojiOnly` tells which line is which */
    fun blocks(lines: List<List<Segment>>, emojiOnly: List<Boolean>): List<Block> {
        val runs = mutableListOf<Pair<Boolean, MutableList<List<Segment>>>>()
        lines.forEachIndexed { i, l ->
            val e = emojiOnly[i]
            val last = runs.lastOrNull()
            if (last != null && last.first == e) last.second += l else runs += e to mutableListOf(l)
        }
        // empty lines at the edges of a text block are just separators
        return runs.mapNotNull { (emoji, ls) ->
            if (emoji) return@mapNotNull Block(true, ls)
            val kept = ls.dropWhile { it.isEmpty() }.dropLastWhile { it.isEmpty() }
            if (kept.isEmpty()) null else Block(false, kept)
        }
    }
}

/** Emoji-only lines one under another with no gap: each emoji a tile 1.3× the text size tall. */
@Composable
fun EmojiRows(lines: List<List<Segment>>, fontSize: Float) {
    val h = with(LocalDensity.current) { (fontSize * 1.3f).sp.toDp() }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val openEmoji = LocalOpenEmoji.current
    Column {
        lines.forEach { line ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                line.forEach { s ->
                    when (s) {
                        is Segment.Emoji -> SubcomposeAsyncImage(
                            model = s.url,
                            contentDescription = ":${s.shortcode}:",
                            contentScale = ContentScale.FillHeight,
                            modifier = Modifier.height(h).opensEmoji(s, openEmoji),
                            loading = { Text(":${s.shortcode}:", fontSize = (fontSize * 0.8f).sp, color = secondary) },
                            error = { Text(":${s.shortcode}:", fontSize = (fontSize * 0.8f).sp, color = secondary) },
                        )
                        // each emoji in a fixed square, like a custom emoji tile (no font line gap)
                        is Segment.Text -> EmojiLines.characters(s.text).filterNot { it.isBlank() }.forEach { ch ->
                            Box(Modifier.size(h).clipToBounds(), contentAlignment = Alignment.Center) {
                                Text(ch, Modifier.wrapContentSize(unbounded = true), style = TextStyle(fontSize = (fontSize * 1.3f * 0.86f).sp, color = Color.Unspecified))
                            }
                        }
                        else -> {}
                    }
                }
            }
        }
    }
}
