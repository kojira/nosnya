package io.kojira.nosnya

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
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
import uniffi.nosnya_core.Message42

/**
 * Messages with the newest at the bottom (iOS MessageList). The list is laid out
 * bottom-up, so prepending older pages keeps the visible message in place; new
 * messages scroll in only while the bottom is shown.
 */
@Composable
fun MessageList(list: ChannelMessages, settings: Settings, modifier: Modifier, onReply: (Message42) -> Unit, onChooseRecipients: (Message42) -> Unit, onQuote: (Message42) -> Unit) {
    val state = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val messages = list.messages
    // bottom-up: index 0 is the newest message
    val rows = remember(messages) { messages.asReversed() }
    val headers = remember(messages) {
        BooleanArray(messages.size) { i ->
            val m = messages[i]
            val p = messages.getOrNull(i - 1)
            !(p != null && p.pubkey == m.pubkey && m.createdAt >= p.createdAt && m.createdAt - p.createdAt < 300u && m.replyTo == null)
        }
    }
    LaunchedEffect(list.scrollToken) { if (messages.isNotEmpty()) state.scrollToItem(0) }
    // paging: older near the top, newer near the bottom when the window is not at the latest
    LaunchedEffect(state, list) {
        snapshotFlow { Triple(state.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0, state.layoutInfo.totalItemsCount, list.isFilling) }
            .collect { (last, total, filling) -> if (!filling && total > 1 && last >= total - 8) list.loadOlder() }
    }
    LaunchedEffect(state, list) {
        snapshotFlow { state.firstVisibleItemIndex }.collect { if (it < 8) list.loadNewer() }
    }
    val byHand = remember(state, list) {
        ScrollByHand {
            val total = state.layoutInfo.totalItemsCount
            // again after a relay did not answer
            if (total > 1 && (state.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= total - 8 && list.olderState == OlderState.IDLE) list.loadOlder()
        }
    }
    ListPosition(state, list, messages, followsLatest = { list.atLatest }) { key -> rows.indexOfFirst { it.id == key } }
    val shownRows = rememberUpdatedState(rows)
    val foldPlace = rememberFoldPlace(state) { id -> shownRows.value.indexOfFirst { it.id == id } }
    ShowsPosts { state.layoutInfo.visibleItemsInfo.mapNotNull { shown -> shownRows.value.getOrNull(shown.index)?.id?.takeIf { it == shown.key } } }
    DisposableEffect(state, list) {
        list.reading = { shownRows.value.getOrNull(state.firstVisibleItemIndex)?.id }
        onDispose { list.reading = null }
    }
    val far by remember { derivedStateOf { state.firstVisibleItemIndex > 15 } }
    Box(modifier) {
        LazyColumn(Modifier.fillMaxSize().nestedScroll(byHand).keyboardTapDismiss(), state = state, reverseLayout = true) {
            itemsIndexed(rows, key = { _, m -> m.id }, contentType = { _, _ -> "m" }) { i, m ->
                val showHeader = headers[messages.size - 1 - i]
                CompositionLocalProvider(LocalFoldPlace provides foldPlace) {
                    MessageRow(m, showHeader, settings, onReply = { onReply(m) }, onChooseRecipients = { onChooseRecipients(m) }, onQuote = { onQuote(m) }, modifier = Modifier.padding(top = if (settings.chatBubbles) (if (showHeader) 5.dp else 1.dp) else if (showHeader) 8.dp else 2.dp))
                }
            }
            item(key = "history", contentType = "h") { HistoryHeader(list.olderState) }
        }
        if (far || !list.atLatest) {
            SmallFloatingActionButton(
                onClick = {
                    if (list.atLatest) scope.launch { state.animateScrollToItem(0) } else list.jumpToLatest()
                },
                modifier = Modifier.align(Alignment.BottomEnd).padding(end = 14.dp, bottom = 12.dp),
                containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            ) { Text(stringResource(R.string.jump_latest), Modifier.padding(horizontal = 12.dp)) }
        }
    }
}

/** Older history at the far end of a list (shared with feeds, as on iOS): nothing, fetching, or the start. */
@Composable
fun HistoryHeader(state: OlderState) {
    // the same height in every state, so rows do not move when it changes
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp).heightIn(min = 24.dp), horizontalArrangement = androidx.compose.foundation.layout.Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
        when (state) {
            OlderState.NONE -> Text(stringResource(R.string.channel_start), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            OlderState.FETCHING -> {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(6.dp))
                Text(stringResource(R.string.fetching_older), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            OlderState.IDLE -> {}
        }
    }
}
