package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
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
    onReply: (NoteRef) -> Unit, onChooseRecipients: (NoteRef) -> Unit, onQuote: (NoteRef) -> Unit,
    header: (@Composable () -> Unit)? = null, pinned: List<FeedRow> = emptyList(), grouped: Boolean = false, bubbles: Boolean = false,
) {
    val scope = rememberCoroutineScope()
    val actions = LocalRichTextActions.current
    val rows = window.rows
    val newestFirstRows = remember(rows, grouped) {
        (if (grouped) groupNotifications(rows) else rows.map { FeedItem(it, listOf(it), grouped = false) }).asReversed()
    }
    val shownRows = rememberUpdatedState(newestFirstRows)
    var pinsOpen by rememberSaveable { mutableStateOf(false) }
    val shownPins = rememberUpdatedState(if (header == null || !newestFirst) emptyList() else if (pinsOpen) pinned else pinned.take(1))
    // what is above the posts: the header, then the pinned posts with their heading and end
    fun postsStart() = if (header == null || !newestFirst) 0 else if (shownPins.value.isEmpty()) 1 else shownPins.value.size + 3
    LaunchedEffect(window.scrollTo) {
        val scrollTo = window.scrollTo
        if (rows.isEmpty() || scrollTo.done) return@LaunchedEffect
        scrollTo.done = true
        val target = scrollTo.id
        // (rows newer than the travel point may be there already)
        state.scrollToItem(maxOf(0, if (target == null) 0 else shownRows.value.indexOfFirst { it.key == target }))
    }
    val around = window.aroundId
    val room = if (window.hasRoom) (LocalConfiguration.current.screenHeightDp / 2).dp else 0.dp
    if (around != null && !window.touched) {
        KeepInMiddle(state, window, rows, around, newestFirst, room) { key -> shownRows.value.indexOfFirst { it.key == key } }
    } else {
        ListPosition(state, window, rows, followsLatest = { window.atLatest }, startsAtLatest = around == null, keep = around) { key ->
            val i = newestFirstRows.indexOfFirst { it.key == key }
            if (i >= 0) i + postsStart() else i
        }
    }
    KeepPlaceUnderPins(state, pinned) { key -> newestFirstRows.indexOfFirst { it.key == key }.let { if (it >= 0) it + postsStart() else it } }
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
        if (i >= 0) i + postsStart() else i
    }
    val pinFoldPlace = rememberFoldPlace(state) { id ->
        val i = shownPins.value.indexOfFirst { it.id == id }
        if (i >= 0) i + 2 else i
    }
    ShowsPosts {
        state.layoutInfo.visibleItemsInfo.flatMap { shown ->
            val key = shown.key as? String ?: return@flatMap emptyList()
            // a row of notifications stands for several
            shownRows.value.getOrNull(shown.index - postsStart())?.takeIf { it.key == key }?.members?.map { it.id }
                ?: listOfNotNull(shownPins.value.find { PINS + it.id == key }?.id)
        }
    }
    DisposableEffect(state, window) {
        // (a group of notifications stands at its newest one)
        window.reading = { shownRows.value.getOrNull(state.firstVisibleItemIndex - postsStart())?.head?.id }
        onDispose { window.reading = null }
    }
    val far by remember { derivedStateOf { state.firstVisibleItemIndex > 15 } }
    Box(if (around == null) modifier else modifier.onFirstTouch { window.touch() }) {
        LazyColumn(Modifier.fillMaxSize().nestedScroll(byHand).keyboardTapDismiss(), state = state, reverseLayout = !newestFirst, contentPadding = PaddingValues(vertical = room)) {
            if (header != null && newestFirst) item(key = "header", contentType = "header") { header() }
            if (shownPins.value.isNotEmpty()) {
                item(key = PINS, contentType = PINS) { PinsHeading() }
                items(shownPins.value.size, key = { PINS + (shownPins.value.getOrNull(it)?.id ?: it) }, contentType = { "note" }) { index ->
                    val r = shownPins.value.getOrNull(index) ?: return@items
                    PostRow({ actions.openNote(r.id) }) {
                        CompositionLocalProvider(LocalFoldPlace provides pinFoldPlace) { FeedRowView(r, settings, onReply, onChooseRecipients, onQuote) }
                    }
                }
                item(key = PINS_END, contentType = PINS_END) {
                    PinsEnd(pinned.size - 1, pinsOpen) {
                        // closed from further down: back to the pinned post
                        if (pinsOpen && state.firstVisibleItemIndex > 1) state.requestScrollToItem(1)
                        pinsOpen = !pinsOpen
                    }
                }
            }
            // the lambdas read the list through `shownRows`, not by capturing it: Compose keeps
            // item lambdas of earlier compositions, and each kept a whole old list (thousands of rows)
            items(
                newestFirstRows.size,
                key = { shownRows.value.getOrNull(it)?.key ?: it },
                contentType = { shownRows.value.getOrNull(it)?.let(::contentTypeOf) },
            ) { index ->
                val item = shownRows.value.getOrNull(index) ?: return@items
                PostRow({ openTarget(item.head)?.let(actions.openNote) }, marked = item.head.id == around) {
                    if (item.grouped) GroupedNotification(item.members, settings)
                    else CompositionLocalProvider(LocalFoldPlace provides foldPlace) { FeedRowView(item.head, settings, onReply, onChooseRecipients, onQuote, bubbles) }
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

@Composable
private fun PostRow(onOpen: () -> Unit, marked: Boolean = false, content: @Composable () -> Unit) {
    val mark = if (marked) Modifier.background(MaterialTheme.colorScheme.primary.copy(alpha = 0.14f)) else Modifier
    Column(Modifier.fillMaxWidth().then(mark).clickable(onClick = onOpen)) {
        Box(Modifier.padding(vertical = 8.dp)) { content() }
        HorizontalDivider(thickness = 0.5.dp)
    }
}

/** keys of the pinned posts: they may be in the list too, so theirs differ */
private const val PINS = "pins:"
private const val PINS_END = "pinsEnd"

/** A pinned post at the top of the screen went away: the posts under it stay where they are. */
@Composable
private fun KeepPlaceUnderPins(state: LazyListState, pinned: List<FeedRow>, indexOf: (Any) -> Int) {
    val before = remember(state) { arrayOf(pinned) }
    SideEffect {
        val old = before[0]
        before[0] = pinned
        if (old.map { it.id } == pinned.map { it.id }) return@SideEffect
        val shown = state.layoutInfo.visibleItemsInfo
        val top = shown.firstOrNull { it.index == state.firstVisibleItemIndex }?.key as? String ?: return@SideEffect
        if (!top.startsWith(PINS) && top != PINS_END) return@SideEffect
        val post = shown.firstOrNull { indexOf(it.key) >= 0 } ?: return@SideEffect
        state.requestScrollToItem(indexOf(post.key), -post.offset)
    }
}

@Composable
private fun PinsHeading() {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp).semantics(mergeDescendants = true) { heading() },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Ph.PushPinFill, null, Modifier.size(14.dp), tint = secondary)
        Text(stringResource(R.string.pinned), style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, color = secondary)
    }
}

/** Shows or hides the other pinned posts, and sets the pinned ones off from the posts. */
@Composable
private fun PinsEnd(others: Int, open: Boolean, onToggle: () -> Unit) {
    Column {
        if (others > 0) {
            Box(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onToggle), contentAlignment = Alignment.Center) {
                Text(
                    if (open) stringResource(R.string.close) else pluralStringResource(R.plurals.show_more_pins, others, others),
                    style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary,
                )
            }
        }
        Box(Modifier.fillMaxWidth().height(8.dp).background(MaterialTheme.colorScheme.surfaceContainerHigh))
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
