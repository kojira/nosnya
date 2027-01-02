package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.FeedRow

/** Which tab a feed is the root of (re-tapping that tab acts on it). */
const val TAB_TIMELINE = 1
const val TAB_NOTIFICATIONS = 2

/**
 * A feed of notes (iOS FeedView): "home", "global", "notifications" or "user:<pubkey>".
 * With `composer` the input bar sits under the list. On the timeline tab, re-tapping
 * the tab jumps to the latest or goes back in time (settings.tabReselect).
 * `around`: the window of a [MomentTimeline] to show instead of one that starts at the latest.
 */
@Composable
fun FeedScreen(
    model: AppModel, feed: String, composer: Boolean, modifier: Modifier = Modifier,
    tabTag: Int = -1, newestFirst: Boolean? = null, listState: LazyListState = rememberLazyListState(),
    header: (@Composable () -> Unit)? = null, pinned: List<FeedRow> = emptyList(),
    around: FeedWindow? = null,
) {
    val settings = model.settings
    val engine = model.engine
    val scope = rememberCoroutineScope()
    val window = remember(feed, around) { around ?: FeedWindow(engine, feed, scope) }
    var replyTo by rememberSaveable(feed, stateSaver = NoteRef.Saver) { mutableStateOf<NoteRef?>(null) }
    var quoting by rememberSaveable(stateSaver = QuoteTarget.Saver) { mutableStateOf<QuoteTarget?>(null) }
    var status by remember(feed) { mutableStateOf<String?>(null) }
    val openSong = rememberSongSheet(model)
    val noRelays = stringResource(R.string.no_relays_will_send)

    // new posts are of no use at an earlier time: subscribed once the list is at the latest
    val live = around == null || window.atLatest
    DisposableEffect(feed, model.npub, live) {
        if (live) model.openFeed(feed)
        onDispose { if (live) model.closeFeed(feed) }
    }
    DisposableEffect(window, model.npub) {
        if (tabTag == TAB_TIMELINE && settings.tabReselect == 1) window.freeze()
        window.open()
        onDispose { window.close() }
    }
    var returns by remember { mutableIntStateOf(0) }
    OnAppReturn { window.fill(); returns++ }
    OnRelaysReplaced(model) { window.askNewRelays() }
    if (tabTag == TAB_TIMELINE) LaunchedEffect(window, returns) { refreshNames(engine, window, listState) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    if ((feed == "home" || feed == "global") && settings.feedStatuses) LaunchedEffect(window, listState, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { refreshStatuses(engine, window, listState) }
    }
    var sheetOpen by rememberSaveable { mutableStateOf(false) }
    // a new post or a reply to `replyTo`; true when it went out (the composer clears)
    fun send(p: PostDraft.Outgoing): Boolean {
        val target = replyTo
        return runCatching { if (target != null) engine.replyToEvent(target.id, p.text, p.warning, p.protected, p.recipients) else engine.postNote(p.text, null, p.warning, p.protected) }
            .onSuccess { sentTo ->
                replyTo = null
                sheetOpen = false
                if (target != null && !composer) {
                    // notifications: the list stays where it was
                    status = null
                } else {
                    status = if (sentTo.isEmpty() && engine.signerKind() == "local" && engine.connectedRelays() == 0u) noRelays else null
                    window.jumpToLatest(awaitMine = true)
                }
            }
            .onFailure { status = coreMessage(it) }
            .isSuccess
    }
    val draft = rememberPostDraft(model, replyTo?.id, onError = { status = it }, send = ::send)
    // "+ button" mode (settings.chatComposer off): a floating + opens the big composer, which replies use too
    val plus = composer && !settings.chatComposer
    fun cancelReply() {
        replyTo = null
        draft.choice = ReplyChoice()
    }
    fun chooseRecipients(post: NoteRef) {
        if (model.npub == null) {
            model.askToStart()
            return
        }
        replyTo = post
        status = null
        sheetOpen = true
    }
    OnCoreChange(model) { window.reload() }
    if (tabTag == TAB_TIMELINE) {
        // switched on / off by a long press on the tab
        LaunchedEffect(settings.tabReselect) {
            if (settings.tabReselect == 1) { if (window.travelUntil == null) window.freeze() } else if (window.travelUntil != null) window.jumpToLatest()
        }
    }
    // (a tap from before this list was there, such as on the media or the other timeline, is not for it)
    val tappedBefore = remember { model.tabReselect }
    LaunchedEffect(model.tabReselect) {
        if (model.tabReselect == tappedBefore) return@LaunchedEffect
        if (tabTag < 0 || model.tabReselect.first != tabTag) return@LaunchedEffect
        if (settings.tabReselect == 1 && tabTag == TAB_TIMELINE) window.travelBack(settings.timeTravelMinutes) else window.jumpToLatest()
    }

    if (model.npub == null && feed != "global") {
        Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text(stringResource(R.string.key_needed_to_view), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        return
    }
    Box(modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize().imePadding()) {
        Box(Modifier.weight(1f)) {
            CompositionLocalProvider(LocalOpenSong provides openSong) {
                FeedList(
                    window, listState, settings, newestFirst ?: settings.feedNewestFirst, Modifier.fillMaxSize(),
                    onReply = { replyTo = it; status = null; if (plus && model.npub != null) sheetOpen = true },
                    onChooseRecipients = ::chooseRecipients,
                    onQuote = { quoting = QuoteTarget(null, it.id, it.author, it.text) },
                    header = header, pinned = pinned, grouped = feed == "notifications",
                    bubbles = (feed == "home" || feed == "global") && settings.timelineBubbles,
                )
            }
            val t = window.travelUntil
            if (t != null && !window.atLatest) TravelPill(t, window.travelFetching, settings, Modifier.align(Alignment.TopCenter)) { window.jumpToLatest() }
        }
        // notifications have no composer; replying opens one under the list.
        if ((composer && !plus) || (!composer && replyTo != null)) {
            val hint = stringResource(if (replyTo == null) R.string.whats_happening else R.string.write_reply)
            Composer(
                model, draft, hint, replyTo?.let { "${it.author}: ${it.text}" }, onCancelReply = ::cancelReply, error = status,
                mentionContext = { listOfNotNull(replyTo?.pubkey) }, emojiPalette = true,
                onChooseRecipients = if (replyTo != null) ({ sheetOpen = true }) else null, covered = sheetOpen,
                // a poll is a new post: not offered while replying
                onPollSent = if (composer && replyTo == null) ({ status = null; window.jumpToLatest(awaitMine = true) }) else null,
            )
        }
    }
    if (plus && model.npub != null) {
        // + is always a new post, never a reply left over from a row's reply button
        ComposeFab(Modifier.align(Alignment.BottomEnd)) { replyTo = null; sheetOpen = true }
    }
    }
    if (sheetOpen && model.npub != null) {
        ComposeSheet(model, draft, replyTo, status, onCancelReply = ::cancelReply, onDismiss = {
            sheetOpen = false
            // the next + is a new post; where there is a text field, the reply goes on in it
            if (plus) replyTo = null
        })
    }
    quoting?.let { QuoteSheet(model, it) { quoting = null } }
}

/**
 * Home was opened or returned to: names and pictures on screen may have changed since
 * (iOS FeedView.refreshNames). Waits for rows and a connection; the core limits how often it asks.
 */
private suspend fun refreshNames(engine: Engine, window: FeedWindow, list: LazyListState) {
    repeat(20) { i ->
        delay(1_000)
        val people = peopleOnScreen(window, list)
        if (people.isNotEmpty() && withContext(Dispatchers.IO) { engine.refreshProfiles(people, waitForAll = i < 5) }) return
    }
}

/**
 * The statuses of the people on screen, also of those scrolled to (iOS FeedView.refreshStatuses).
 * The core asks about nobody twice in ten minutes.
 */
private suspend fun refreshStatuses(engine: Engine, window: FeedWindow, list: LazyListState) {
    var tries = 0
    while (true) {
        delay(2_000)
        val people = peopleOnScreen(window, list)
        if (people.isEmpty()) continue
        withContext(Dispatchers.IO) { engine.refreshStatuses(people, waitForAll = tries < 5) }
        tries++
    }
}

private fun peopleOnScreen(window: FeedWindow, list: LazyListState): List<String> {
    val shown = list.layoutInfo.visibleItemsInfo.mapTo(HashSet()) { it.key }
    return window.rows.filter { it.id in shown && it.zap?.anonymous != true }.flatMap { listOfNotNull(it.pubkey, it.reposted?.pubkey) }
}

/** "🕘 12:00 ごろ" over the list while time-travelling; tap returns to the latest. */
@Composable
private fun TravelPill(t: ULong, fetching: Boolean, settings: Settings, modifier: Modifier, onTap: () -> Unit) {
    Row(
        modifier.padding(top = 6.dp).background(MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.92f), CircleShape)
            .clickable(onClick = onTap).padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Ph.ClockCounterClockwise, null, Modifier.size(16.dp))
        Text(stringResource(R.string.around_time, TimeFormat.absolute(t, settings)), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
        if (fetching) CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.5.dp)
    }
}
