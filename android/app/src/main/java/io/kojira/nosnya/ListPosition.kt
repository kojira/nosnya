package io.kojira.nosnya

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.abs

/** Calls `onScroll` while the user scrolls a list (a finger or its glide), not when the app scrolls it. */
class ScrollByHand(private val onScroll: () -> Unit) : NestedScrollConnection {
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        onScroll()
        return Offset.Zero
    }
}

/**
 * Where the list goes when `rows` change. At the latest edge it stays there while it
 * `followsLatest`; anywhere else the first row that is not cut off stays where it is.
 * LazyColumn by itself keeps the one at the edge, of which there may be next to nothing to
 * see, and looks for it only about 100 places around where it was: filling a hole can put
 * more rows than that in front of it.
 * `key`: another list; its first rows are shown from the latest one, if it `startsAtLatest`.
 * `keep`: the row that stays, if it is on screen, when rows come in between.
 */
@Composable
fun ListPosition(
    state: LazyListState, key: Any, rows: List<*>, followsLatest: () -> Boolean,
    startsAtLatest: Boolean = true, keep: Any? = null, indexOf: (Any) -> Int,
) {
    val placed = remember(state, key) { Placed() }
    val edge = with(LocalDensity.current) { 80.dp.roundToPx() }
    // before the new rows are laid out: the state still tells where the list was
    SideEffect {
        if (placed.rows === rows || rows.isEmpty()) return@SideEffect
        val first = placed.rows == null
        placed.rows = rows
        if (first && !startsAtLatest) return@SideEffect
        // a finger on the list wins: no jump to the latest edge while it scrolls
        val atEdge = !state.isScrollInProgress && state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset <= edge
        if (first || (atEdge && followsLatest())) {
            state.requestScrollToItem(0)
            return@SideEffect
        }
        val shown = state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == state.firstVisibleItemIndex } ?: return@SideEffect
        val index = indexOf(shown.key)
        val visible = state.layoutInfo.visibleItemsInfo
        val kept = keep?.let { k -> visible.firstOrNull { it.key == k } }
            ?: if (index >= 0) visible.firstOrNull { it.index >= shown.index && it.offset >= 0 } else null
        if (kept != null && !state.isScrollInProgress) {
            val to = indexOf(kept.key)
            if (to >= 0 && to - index != kept.index - shown.index) { state.requestScrollToItem(to, -kept.offset); return@SideEffect }
        }
        if (index >= 0 && abs(index - shown.index) > NEARBY) state.requestScrollToItem(index, state.firstVisibleItemScrollOffset)
    }
}

/** the rows the list was last laid out for */
private class Placed {
    var rows: List<*>? = null
}

/** LazyColumn finds a moved row by itself up to here */
private const val NEARBY = 100

/**
 * Keeps the row `id` in the middle of the list while rows arrive on both sides of it
 * and pictures load, until the user touches the list. A row too tall for that shows its start.
 * `room`: free space at both ends of the list.
 */
@Composable
fun KeepInMiddle(state: LazyListState, window: FeedWindow, rows: List<*>, id: String, newestFirst: Boolean, room: Dp, indexOf: (Any) -> Int) {
    val placed = remember(state, room) { Placed() }
    val free = with(LocalDensity.current) { room.roundToPx() }
    // where the row starts, measured from the end of the list that index 0 is at (after the free space)
    fun start(size: Int): Int {
        val height = state.layoutInfo.viewportSize.height
        val top = maxOf((height - size) / 2, height / 8)
        return (if (newestFirst) top else height - size - top) - free
    }
    fun shown() = state.layoutInfo.visibleItemsInfo.firstOrNull { it.key == id }
    SideEffect {
        if (placed.rows === rows) return@SideEffect
        placed.rows = rows
        val index = indexOf(id)
        if (index >= 0) state.requestScrollToItem(index, -start(shown()?.size ?: 0))
    }
    LaunchedEffect(state, window, newestFirst, free) {
        snapshotFlow { shown()?.let { Triple(it.offset, it.size, state.layoutInfo.viewportSize.height) } }.collect { row ->
            val index = indexOf(id)
            if (row == null || index < 0 || window.touched) return@collect
            val (offset, size) = row
            // (at the end of the list it stays where it can be)
            if (offset != start(size)) state.requestScrollToItem(index, -start(size))
        }
    }
    // scrolled without a finger (a screen reader, a keyboard)
    LaunchedEffect(state, window) { snapshotFlow { state.isScrollInProgress }.collect { if (it) window.touch() } }
}

/** Calls `onTouch` when a finger goes down, before anything under it reacts. */
fun Modifier.onFirstTouch(onTouch: () -> Unit): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        onTouch()
    }
}
