package io.kojira.nosnya

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.platform.LocalDensity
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
 * `followsLatest`; anywhere else the first visible row stays where it is. LazyColumn
 * does the latter by itself, but it looks for the row only about 100 places around
 * where it was: filling a hole can put more rows than that in front of it.
 * `key`: another list; its first rows are shown from the latest one.
 */
@Composable
fun ListPosition(state: LazyListState, key: Any, rows: List<*>, followsLatest: () -> Boolean, indexOf: (Any) -> Int) {
    val placed = remember(state, key) { Placed() }
    val edge = with(LocalDensity.current) { 80.dp.roundToPx() }
    // before the new rows are laid out: the state still tells where the list was
    SideEffect {
        if (placed.rows === rows || rows.isEmpty()) return@SideEffect
        val first = placed.rows == null
        placed.rows = rows
        // a finger on the list wins: no jump to the latest edge while it scrolls
        val atEdge = !state.isScrollInProgress && state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset <= edge
        if (first || (atEdge && followsLatest())) {
            state.requestScrollToItem(0)
            return@SideEffect
        }
        val shown = state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == state.firstVisibleItemIndex } ?: return@SideEffect
        val index = indexOf(shown.key)
        if (index >= 0 && abs(index - shown.index) > NEARBY) state.requestScrollToItem(index, state.firstVisibleItemScrollOffset)
    }
}

/** the rows the list was last laid out for */
private class Placed {
    var rows: List<*>? = null
}

/** LazyColumn finds a moved row by itself up to here */
private const val NEARBY = 100
