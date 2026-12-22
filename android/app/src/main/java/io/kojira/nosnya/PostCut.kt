package io.kojira.nosnya

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.Segment

/**
 * The start of a post's text, enough for more than [FULL_LINES] lines whatever the
 * characters are. What is left out is never turned into text, laid out or loaded:
 * a post with thousands of emoji or links would hold up the screen for seconds.
 * `more`: something was left out.
 */
class PostCut private constructor(val blocks: List<EmojiLines.Block>, val more: Boolean) {
    companion object {
        /** a long post is cut to this many lines … */
        const val SHOWN_LINES = 12
        /** … unless all of it fits in this many */
        const val FULL_LINES = 14
        /** blank lines count here only: next to emoji-only lines they are not drawn */
        private const val MAX_LINES_WITH_BLANKS = 60
        /** in case most characters take no width (accents piled up) */
        private const val MAX_CHARS = 4000
        /** width of an inline custom emoji, in ems */
        private const val EMOJI_EM = 1.3f

        /** Surely no more than [FULL_LINES] lines, told without laying anything out. */
        fun isShort(segments: List<Segment>, lineEm: Float): Boolean {
            // a bubble is narrower, and wrapping between words can leave up to half of the lines empty
            val perLine = (lineEm - 5f) / 2
            var lines = 1f
            for (s in segments) {
                when (s) {
                    is Segment.Text -> {
                        if (s.text.length > perLine * FULL_LINES) return false
                        lines += s.text.length / perLine + s.text.count { it == '\n' }
                    }
                    is Segment.Link -> lines += shortUrl(s.url).length / perLine
                    is Segment.Emoji -> lines += EMOJI_EM / perLine
                    is Segment.Mention -> lines += (s.label.length + 1) / perLine
                    is Segment.Hashtag -> lines += (s.tag.length + 1) / perLine
                    is Segment.Quote -> lines += 14 / perLine
                    is Segment.Addr -> lines += (s.identifier.length + 6) / perLine
                    is Segment.Image, is Segment.Video, is Segment.Song -> {}
                }
                if (lines > FULL_LINES) return false
            }
            return true
        }

        /** `lineEm`: at least as many ems as fit on one line */
        fun of(segments: List<Segment>, lineEm: Float, mark: String = ""): PostCut {
            val all = EmojiLines.splitLines(withoutBlankEnd(segments), MAX_LINES_WITH_BLANKS + 1)
            val lines = mutableListOf<List<Segment>>()
            val emojiOnly = mutableListOf<Boolean>()
            var filled = 0
            var room = lineEm * (FULL_LINES + 1)
            var chars = MAX_CHARS
            var more = false
            for (line in all) {
                if (lines.size == MAX_LINES_WITH_BLANKS || filled > FULL_LINES) { more = true; break }
                // told from the whole line: its start alone may be only emoji
                val emoji = EmojiLines.isEmojiOnly(line)
                if (line.isNotEmpty()) filled++
                if (emoji) {
                    lines += line
                    emojiOnly += true
                    continue
                }
                val kept = mutableListOf<Segment>()
                for (s in line) {
                    if (room <= 0f || chars <= 0) { more = true; break }
                    if (s is Segment.Text) {
                        val end = endWithin(s.text, room, chars)
                        chars -= end
                        room -= narrowest(s.text, end)
                        kept += if (end == s.text.length) s else Segment.Text(s.text.substring(0, end))
                        if (end < s.text.length) { more = true; break }
                    } else {
                        room -= narrowest(s)
                        kept += s
                    }
                }
                lines += kept
                emojiOnly += false
                if (more) break
            }
            if (more && mark.isNotEmpty()) {
                if (emojiOnly.last()) { lines += listOf(Segment.Text(mark)); emojiOnly += false }
                else lines[lines.lastIndex] = lines.last() + Segment.Text(mark)
            }
            val blocks = if (emojiOnly.any { it }) EmojiLines.blocks(lines, emojiOnly) else listOf(EmojiLines.Block(false, lines))
            return PostCut(blocks, more)
        }

        /** without the blank lines and media after the last words (media are shown under the text) */
        private fun withoutBlankEnd(segments: List<Segment>): List<Segment> {
            val last = segments.indexOfLast { !(it is Segment.Image || it is Segment.Video || (it is Segment.Text && it.text.isBlank())) }
            val end = segments.getOrNull(last) as? Segment.Text ?: return segments.subList(0, last + 1)
            return segments.subList(0, last) + Segment.Text(end.text.trimEnd())
        }

        /** hardly any character is narrower than this, in ems */
        private fun narrowest(c: Char): Float = when (c) {
            in '\u3041'..'\u9fff', in '\uac00'..'\ud7a3' -> 0.9f
            // accents and the joiners inside emoji
            in '\u0300'..'\u036f', '\u200d', '\ufe0f' -> 0f
            else -> 0.2f
        }

        private fun narrowest(text: String, end: Int = text.length): Float {
            var em = 0f
            for (i in 0 until end) em += narrowest(text[i])
            return em
        }

        private fun narrowest(s: Segment): Float = when (s) {
            is Segment.Emoji -> EMOJI_EM
            is Segment.Link -> narrowest(shortUrl(s.url))
            is Segment.Mention -> narrowest(s.label) + 0.2f
            is Segment.Hashtag -> narrowest(s.tag) + 0.2f
            is Segment.Quote -> 14 * 0.2f
            is Segment.Addr -> narrowest(s.identifier) + 1f
            is Segment.Text -> narrowest(s.text)
            is Segment.Image, is Segment.Video, is Segment.Song -> 0f
        }

        /** where `text` has to end to be at most about `room` ems wide and `chars` long */
        private fun endWithin(text: String, room: Float, chars: Int): Int {
            var left = room
            for (i in text.indices) {
                // not between the halves of one character
                if ((left <= 0f || i >= chars) && !text[i].isLowSurrogate()) return i
                left -= narrowest(text[i])
            }
            return text.length
        }
    }
}

/** At least as many ems as fit on one line of a post: icon and margins take 70 dp or more of the screen. */
@Composable
fun widestLineEm(fontSize: Float): Float =
    (LocalConfiguration.current.screenWidthDp.dp - 70.dp) / with(LocalDensity.current) { fontSize.sp.toDp() }

/** The text of a quoted post: as it is, or its start and "…" when it is very long. */
@Composable
fun ShortenedText(segments: List<Segment>, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean) {
    val lineEm = widestLineEm(fontSize)
    val cut = remember(segments, lineEm) { PostCut.of(segments, lineEm, mark = "…") }
    if (cut.more) InlineBlocks(cut.blocks, fontSize, foreground, linkColor, showQuoteInline)
    else InlineText(segments, fontSize, foreground, linkColor, showQuoteInline)
}
