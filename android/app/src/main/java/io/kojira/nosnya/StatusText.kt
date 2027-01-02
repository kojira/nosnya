package io.kojira.nosnya

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.em
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import uniffi.nosnya_core.Segment

/** Height and width (em) of an emoji: no more than the line has without one. */
private const val EMOJI = 1.15f

/**
 * The text of a NIP-38 status with its custom emoji (iOS StatusText), each in a place of a
 * fixed size, as in the text of a post: nothing moves when a picture comes. One that cannot
 * be loaded is its `:name:`. `segments` is empty when `text` has no custom emoji.
 */
@Composable
fun StatusText(
    text: String, segments: List<Segment>, modifier: Modifier = Modifier, lead: String = "", style: TextStyle = LocalTextStyle.current,
    color: Color = Color.Unspecified, maxLines: Int = 1,
) {
    if (segments.isEmpty()) {
        Text(lead + text, modifier, style = style, color = color, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
        return
    }
    val screen = LocalConfiguration.current.screenWidthDp
    val emojiWidth = with(LocalDensity.current) { (style.fontSize * EMOJI).toDp().value }
    val shown = remember(segments, maxLines, screen, emojiWidth) { StatusSegments.fitting(segments, if (maxLines == Int.MAX_VALUE) maxLines else (screen * maxLines / emojiWidth).toInt()) }
    var failed by remember(segments) { mutableStateOf(emptySet<String>()) }
    val line = remember(shown, lead, failed) {
        buildAnnotatedString {
            append(lead)
            shown.forEach { s ->
                when (s) {
                    is Segment.Text -> append(s.text)
                    // read out by its name
                    is Segment.Emoji -> if (s.url in failed) append(":${s.shortcode}:") else appendInlineContent(s.url, " ${s.shortcode} ")
                    else -> {}
                }
            }
        }
    }
    val pictures = remember(shown) {
        shown.filterIsInstance<Segment.Emoji>().associate { e ->
            e.url to InlineTextContent(Placeholder(EMOJI.em, EMOJI.em, PlaceholderVerticalAlign.TextCenter)) {
                AsyncImage(e.url, contentDescription = null, Modifier.fillMaxSize(), onState = { if (it is AsyncImagePainter.State.Error) failed = failed + e.url })
            }
        }
    }
    Text(line, modifier, style = style, color = color, inlineContent = pictures, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
}

object StatusSegments {
    /** Up to `most` emoji, what there can be room for: nothing is loaded for what is cut off. */
    fun fitting(segments: List<Segment>, most: Int): List<Segment> {
        var emoji = 0
        val end = segments.indexOfFirst { it is Segment.Emoji && ++emoji > most }
        return if (end < 0) segments else segments.take(end) + Segment.Text("…")
    }

    /** Text and emoji as strings, three for each. */
    fun save(segments: List<Segment>): List<String> = segments.flatMap { s ->
        when (s) {
            is Segment.Text -> listOf("text", s.text, "")
            is Segment.Emoji -> listOf("emoji", s.shortcode, s.url)
            else -> emptyList()
        }
    }

    fun restore(saved: List<String>): List<Segment> = saved.chunked(3) { (kind, a, b) -> if (kind == "emoji") Segment.Emoji(a, b) else Segment.Text(a) }

    val Saver = listSaver<List<Segment>, String>({ save(it) }, { restore(it) })
}
