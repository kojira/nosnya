package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Segment

/** Long posts opened with "Show more" in this session (by event id). */
object OpenedPosts {
    val ids = mutableStateListOf<String>()
}

/**
 * The text of a post in a list: a long one is cut to [PostCut.SHOWN_LINES] lines with
 * "Show more" under it, unless all of it fits in [PostCut.FULL_LINES]. The lines are
 * counted while the text is laid out, so the first frame already has the final height.
 */
@Composable
fun FoldedText(id: String, segments: List<Segment>, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean) {
    val lineEm = widestLineEm(fontSize)
    val short = remember(segments, lineEm) { PostCut.isShort(segments, lineEm) }
    if (short) {
        InlineText(segments, fontSize, foreground, linkColor, showQuoteInline)
        return
    }
    val place = LocalFoldPlace.current
    val open = id in OpenedPosts.ids
    // applied, but not laid out yet
    DisposableEffect(open) { place?.settle(); onDispose {} }
    if (open) {
        Column {
            InlineText(segments, fontSize, foreground, linkColor, showQuoteInline)
            FoldButton(R.string.show_less, fontSize, linkColor) { place?.closing(id); OpenedPosts.ids.remove(id) }
        }
        return
    }
    val cut = remember(segments, lineEm) { PostCut.of(segments, lineEm) }
    val counted = remember(cut) { CountedLines() }
    Layout(
        content = {
            CutBlocks(cut, counted, fontSize, foreground, linkColor, showQuoteInline)
            FoldButton(R.string.show_more, fontSize, linkColor) { place?.opening(id); OpenedPosts.ids.add(id) }
        },
    ) { (text, button), constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val t = text.measure(loose)
        val b = if (counted.folded) button.measure(loose) else null
        layout(maxOf(t.width, b?.width ?: 0, constraints.minWidth), t.height + (b?.height ?: 0)) {
            t.place(0, 0)
            b?.place(0, t.height)
        }
    }
}

/** What the last layout of a cut text found (written and read while laying out). */
private class CountedLines {
    val texts = HashMap<Int, TextLayoutResult>()
    var folded = false
}

/** The blocks one under another, as high as the lines to show. */
@Composable
private fun CutBlocks(cut: PostCut, counted: CountedLines, fontSize: Float, foreground: Color, linkColor: Color, showQuoteInline: Boolean) {
    Layout(
        modifier = Modifier.clipToBounds(),
        content = {
            cut.blocks.forEachIndexed { i, b ->
                if (b.emoji) EmojiRows(b.lines, fontSize)
                else InlineRun(remember(b) { EmojiLines.join(b.lines) }, fontSize, foreground, linkColor, showQuoteInline, Int.MAX_VALUE) { counted.texts[i] = it }
            }
        },
    ) { blocks, constraints ->
        val placed = blocks.map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
        val lines = cut.blocks.mapIndexed { i, b -> if (b.emoji) b.lines.size else counted.texts[i]?.lineCount ?: 0 }
        counted.folded = cut.more || lines.sum() > PostCut.FULL_LINES
        var height = 0
        var left = if (counted.folded) PostCut.SHOWN_LINES else Int.MAX_VALUE
        placed.forEachIndexed { i, p ->
            height += when {
                left >= lines[i] -> p.height
                left == 0 -> 0
                cut.blocks[i].emoji -> p.height * left / lines[i]
                else -> counted.texts[i]?.getLineBottom(left - 1)?.toInt() ?: p.height
            }
            left = maxOf(0, left - lines[i])
        }
        layout(placed.maxOfOrNull { it.width } ?: 0, height) {
            var y = 0
            // blocks below the cut are not placed: nothing in them can be tapped or read out
            for (p in placed) {
                if (y >= height) break
                p.place(0, y)
                y += p.height
            }
        }
    }
}

@Composable
private fun FoldButton(label: Int, fontSize: Float, color: Color, onClick: () -> Unit) {
    Text(
        stringResource(label), Modifier.clickable(onClick = onClick).padding(vertical = 8.dp),
        color = color, fontSize = (fontSize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1,
    )
}

/**
 * Keeps the reader's place in a list when a post opens or closes. Opening: the
 * start of the post stays where it is (a list laid out bottom-up would push it up).
 * Closing: the post stays on screen (a list laid out top-down would skip past it).
 */
class FoldPlace(private val state: LazyListState, private val scope: CoroutineScope, private val indexOf: (String) -> Int) {
    private class Before(val index: Int, val top: Int, val open: Boolean)
    private var before: Before? = null

    fun opening(id: String) { before = find(id, open = true) }
    fun closing(id: String) { before = find(id, open = false) }

    private fun find(id: String, open: Boolean): Before? {
        val index = indexOf(id)
        val info = state.layoutInfo
        val item = info.visibleItemsInfo.firstOrNull { it.index == index } ?: return null
        return Before(index, if (info.reverseLayout) item.offset + item.size else item.offset, open)
    }

    /** Before the changed post is drawn. */
    fun settle() {
        val b = before ?: return
        before = null
        val bottomUp = state.layoutInfo.reverseLayout
        // (the other two stay by themselves)
        if (b.open != bottomUp || (!b.open && b.top >= 0)) return
        // undispatched: done before this frame is laid out and drawn
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            if (!b.open) { state.scrollToItem(b.index); return@launch }
            state.scrollToItem(b.index)
            val size = state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == b.index }?.size ?: return@launch
            state.scrollToItem(b.index, size - b.top)
        }
    }
}

/** the list a post is in, if any */
val LocalFoldPlace = staticCompositionLocalOf<FoldPlace?> { null }

/** `indexOf`: the list index of the row that shows a post. */
@Composable
fun rememberFoldPlace(state: LazyListState, indexOf: (String) -> Int): FoldPlace {
    val scope = rememberCoroutineScope()
    return remember(state) { FoldPlace(state, scope, indexOf) }
}
