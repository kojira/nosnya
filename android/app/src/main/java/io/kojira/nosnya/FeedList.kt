package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.FeedRow

/**
 * The rows of a feed (iOS FeedList). Newest at the bottom (the default) lays the
 * list out bottom-up; newest first lays it out top-down. Either way index 0 is the
 * newest row, so rows arriving while you read further back do not move what is on
 * screen, and they scroll in only while the newest row is shown.
 * Tapping a row opens what it points at (a reaction / repost: the note it targets).
 */
@Composable
fun FeedList(
    window: FeedWindow, state: LazyListState, settings: Settings, newestFirst: Boolean, modifier: Modifier,
    onReply: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit,
    header: (@Composable () -> Unit)? = null, grouped: Boolean = false, bubbles: Boolean = false,
) {
    val scope = rememberCoroutineScope()
    val actions = LocalRichTextActions.current
    val rows = window.rows
    val newestFirstRows = remember(rows, grouped) {
        (if (grouped) groupNotifications(rows) else rows.map { FeedItem(it, listOf(it), grouped = false) }).asReversed()
    }
    val shownRows = rememberUpdatedState(newestFirstRows)
    LaunchedEffect(window.scrollTo) {
        if (rows.isEmpty()) return@LaunchedEffect
        val target = window.scrollTo.id
        // (rows newer than the travel point may be there already)
        state.scrollToItem(maxOf(0, if (target == null) 0 else shownRows.value.indexOfFirst { it.key == target }))
    }
    ListPosition(state, window, rows, followsLatest = { window.atLatest }) { key ->
        val i = newestFirstRows.indexOfFirst { it.key == key }
        if (i >= 0 && header != null && newestFirst) i + 1 else i
    }
    // paging: older near the far end, newer near index 0 while the window is not at the latest
    LaunchedEffect(state, window) {
        snapshotFlow { Triple(state.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0, state.layoutInfo.totalItemsCount, window.isFilling) }
            .collect { (last, total, filling) -> if (!filling && total > 1 && last >= total - 8) window.loadOlder() }
    }
    val byHand = remember(state, window) {
        ScrollByHand {
            window.touch()
            val total = state.layoutInfo.totalItemsCount
            // again after a relay did not answer
            if (total > 1 && (state.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= total - 8 && window.olderState == OlderState.IDLE) window.loadOlder()
            // by hand only: right after a jump the list stays where it went
            if (!window.atLatest && state.firstVisibleItemIndex < 8) window.loadNewer()
        }
    }
    val foldPlace = rememberFoldPlace(state) { id ->
        val i = shownRows.value.indexOfFirst { (it.head.reposted?.id ?: it.head.id) == id }
        if (i >= 0 && header != null && newestFirst) i + 1 else i
    }
    val far by remember { derivedStateOf { state.firstVisibleItemIndex > 15 } }
    Box(modifier) {
        LazyColumn(Modifier.fillMaxSize().nestedScroll(byHand).keyboardTapDismiss(), state = state, reverseLayout = !newestFirst) {
            if (header != null && newestFirst) item(key = "header", contentType = "header") { header() }
            // the lambdas read the list through `shownRows`, not by capturing it: Compose keeps
            // item lambdas of earlier compositions, and each kept a whole old list (thousands of rows)
            items(
                newestFirstRows.size,
                key = { shownRows.value.getOrNull(it)?.key ?: it },
                contentType = { shownRows.value.getOrNull(it)?.let(::contentTypeOf) },
            ) { index ->
                val item = shownRows.value.getOrNull(index) ?: return@items
                Column(Modifier.fillMaxWidth().clickable { openTarget(item.head)?.let(actions.openNote) }) {
                    Box(Modifier.padding(vertical = 8.dp)) {
                        if (item.grouped) GroupedNotification(item.members, settings)
                        else CompositionLocalProvider(LocalFoldPlace provides foldPlace) { FeedRowView(item.head, settings, onReply, onQuote, bubbles) }
                    }
                    HorizontalDivider(thickness = 0.5.dp)
                }
            }
            item(key = "history", contentType = "history") { HistoryHeader(window.olderState) }
        }
        if (far || !window.atLatest) {
            SmallFloatingActionButton(
                onClick = { if (window.atLatest) scope.launch { state.animateScrollToItem(0) } else window.jumpToLatest() },
                modifier = Modifier.align(if (newestFirst) Alignment.TopEnd else Alignment.BottomEnd).padding(horizontal = 14.dp, vertical = 12.dp),
                containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            ) { Text(stringResource(if (newestFirst) R.string.jump_latest_up else R.string.jump_latest), Modifier.padding(horizontal = 12.dp)) }
        }
    }
}

private fun contentTypeOf(item: FeedItem): String = when {
    item.grouped -> "group"
    item.head.isYo -> "yo"
    item.head.reposted != null -> "repost"
    item.head.kind == 1u -> "note"
    else -> "other"
}

/** A reaction / repost / zap opens what it points at; a note (or a Yo) opens itself. */
private fun openTarget(r: FeedRow): String? =
    if (r.isYo) r.id else if (r.kind == 6u || r.kind == 16u || r.kind == 7u || r.kind == 9735u) r.target else r.id
