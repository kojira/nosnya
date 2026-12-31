package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Message42

/** Older history: nothing pending, asking relays, or the channel's first message is shown. */
enum class OlderState { IDLE, FETCHING, NONE }

/**
 * The window of messages a channel screen shows and its paging (iOS ChannelView
 * reload / loadOlder / loadNewer / jumpToLatest): at most [WINDOW] messages, pages
 * of [PAGE_SIZE] from nostrdb, shown only as far as the relays have answered for
 * (see [History]). Every read runs on one IO thread at a time, in call order (while a
 * relay is asked, other work goes on); the screen only observes the results.
 */
class ChannelMessages(private val engine: Engine, private val channelId: String, private val scope: CoroutineScope) {
    var messages by mutableStateOf(emptyList<Message42>())
        private set
    /** true while the window ends at the newest message (new messages are appended) */
    var atLatest by mutableStateOf(true)
        private set
    var olderState by mutableStateOf(OlderState.IDLE)
        private set
    /** asking the relays for what is missing between the messages on screen */
    private var filling by mutableStateOf<Job?>(null)
    val isFilling: Boolean get() = filling != null
    /** older messages were loaded since the channel was opened */
    private var paged = false
    private val history = "ch:$channelId"
    /** bumped to scroll to the newest message (after posting / jump to latest) */
    var scrollToken by mutableIntStateOf(0)
        private set
    /** after posting: scroll to our message when it shows up */
    private var awaitingMine = false
    private var version = ""

    private fun run(work: suspend () -> Unit) {
        scope.launch(SERIAL) { work() }
    }

    /** The channel came up. */
    fun open() = run { reloadNow(); fillNow() }

    fun reload() = run { reloadNow() }

    /** Back in the app: messages from while it was away. */
    fun fill() = run { fillNow() }

    /** Other relays are in use: they may have more, also below the oldest message. */
    fun askNewRelays() = run {
        if (olderState == OlderState.NONE) olderState = OlderState.IDLE
        fillNow(keepRows = true)
    }

    /** The screen went away. */
    fun close() = run { filling?.cancel(); filling = null }

    private fun pageOf(limit: UInt, before: ULong?) = readable(engine.messages(channelId, limit, before))
    private fun pageDownTo(floor: ULong, limit: UInt, before: ULong) = readable(engine.messagesPage(channelId, limit, before, floor))
    private fun pageAfter(after: ULong, limit: UInt) = readable(engine.messagesAfter(channelId, after, limit))

    /** reply lines name the people mentioned instead of showing nostr:npub… */
    private fun readable(list: List<Message42>): List<Message42> = list.map { m ->
        val preview = m.replyPreview ?: return@map m
        val shown = MentionNames.readable(preview, engine)
        if (shown == preview) m else m.copy(replyPreview = shown)
    }

    private fun reloadNow() {
        // cheap check first; only copy messages across the FFI when something changed
        val v = engine.channelVersion(channelId, PAGE_SIZE)
        if (v == version) return
        // the last field is the mute generation: rebuild the window on mute changes
        val mutesChanged = version.substringAfterLast(':') != v.substringAfterLast(':')
        version = v
        if (messages.isEmpty() || mutesChanged) {
            val before = if (atLatest) null else messages.lastOrNull()?.let { it.createdAt + 1u }
            val first = messages.firstOrNull()
            // messages that come back after unmuting are not to push out the ones being read
            val again = if (first == null) emptyList() else pageDownTo(first.createdAt, WINDOW.toUInt(), before ?: History.now)
            // (all of them may have been hidden)
            messages = again.ifEmpty { pageOf(PAGE_SIZE, before) }
            return
        }
        if (atLatest) {
            // append what is new after the last message we show; refresh names / pictures
            val last = messages.lastOrNull()?.createdAt ?: 0u
            val seen = messages.mapTo(HashSet()) { it.id }
            val add = pageAfter(if (last > 0u) last - 1u else 0u, 500u).filter { seen.add(it.id) }
            var next = messages + add
            if (next.size > WINDOW) { next = next.drop(next.size - WINDOW); olderState = OlderState.IDLE }
            messages = refreshed(next)
            if (awaitingMine && add.any { it.mine }) {
                awaitingMine = false
                scrollToken += 1
            }
        } else {
            messages = refreshed(messages)
        }
        // messages deleted by their authors (NIP-09) leave the list at once
        val gone = engine.deletedAmong(messages.map { it.id }).toSet()
        if (gone.isNotEmpty()) messages = messages.filter { it.id !in gone }
    }

    /** Re-read the visible range so late names / pictures and messages dated inside it appear. */
    private fun refreshed(list: List<Message42>): List<Message42> {
        val first = list.firstOrNull() ?: return list
        val last = list.last().createdAt
        val fresh = pageAfter(if (first.createdAt > 0u) first.createdAt - 1u else 0u, (list.size + 50).toUInt())
        val byId = fresh.associateBy { it.id }
        val rows = list.map { byId[it.id] ?: it }
        val seen = rows.mapTo(HashSet()) { it.id }
        val added = fresh.filter { it.createdAt <= last && seen.add(it.id) }
        // stable sort: same-second messages keep their order
        return if (added.isEmpty()) rows else (rows + added).sortedBy { it.createdAt }
    }

    /**
     * Messages the relays have but the device misses, from the newest down to the oldest one
     * on screen. `keepRows`: all the way down, also on the first page, so that the ones being read stay.
     */
    private fun fillNow(keepRows: Boolean = false) {
        if (!atLatest) return
        val keep = keepRows && messages.isNotEmpty()
        val top = History.present
        filling?.cancel()
        filling = scope.launch(SERIAL) {
            val floor = History.fill(engine, history, top, { messages.firstOrNull()?.createdAt }) { floor ->
                !paged && !keep && engine.messagesPage(channelId, 30u, top, floor).size >= 30
            }
            filling = null
            if (floor == null || !atLatest) return@launch
            // messages below a hole that was too long to fill are loaded again by scrolling
            val from = maxOf(floor, messages.firstOrNull()?.createdAt ?: 0u)
            val limit = if (!paged && !keep && messages.size <= PAGE_SIZE.toInt()) PAGE_SIZE else WINDOW.toUInt()
            val next = pageDownTo(from, limit, History.now)
            if (next.isNotEmpty() && next.map { it.id } != messages.map { it.id }) messages = next
        }
    }

    /** Stored messages just above the oldest one, only as far as there are no holes. */
    private fun showOlder(floor: ULong): Boolean {
        val first = messages.firstOrNull() ?: return false
        val seen = messages.mapTo(HashSet()) { it.id }
        // the rest of the same second too
        val same = pageDownTo(first.createdAt, 200u, first.createdAt + 1u)
        val add = (pageDownTo(floor, PAGE_SIZE, first.createdAt) + same).filter { seen.add(it.id) }
        if (add.isEmpty()) return false
        var next = add.sortedBy { it.createdAt } + messages
        if (next.size > WINDOW) {
            next = next.take(WINDOW)
            atLatest = false
        }
        messages = next
        paged = true
        return true
    }

    /** Prepend an older page, asking the relays first where they have not been asked yet. */
    fun loadOlder() = run {
        if (olderState != OlderState.IDLE || filling != null) return@run
        val first = messages.firstOrNull() ?: return@run
        // (a post dated in the future: relays answer up to now)
        val before = minOf(first.createdAt + 1u, History.present)
        val floor = engine.historyCovered(history, before)
        if (floor < before && showOlder(floor)) return@run
        if (floor == 0uL) { olderState = OlderState.NONE; return@run }
        olderState = OlderState.FETCHING
        // a stretch without messages to show: keep going back
        for (i in 0 until 8) {
            val ok = History.load(engine, history, engine.historyCovered(history, before))
            if (olderState != OlderState.FETCHING) return@run
            if (messages.firstOrNull()?.id != first.id) break
            // offline: what is stored is all there is to show
            val offline = !ok && engine.connectedRelays() == 0u
            val reached = if (offline) 0uL else engine.historyCovered(history, before)
            if (reached < before && showOlder(reached)) break
            if (!ok) break
            if (reached == 0uL) { olderState = OlderState.NONE; return@run }
        }
        olderState = OlderState.IDLE
    }

    /** Append a newer page when the window does not reach the latest message. */
    fun loadNewer() = run {
        if (atLatest) return@run
        val last = messages.lastOrNull() ?: return@run
        val newer = pageAfter(last.createdAt, PAGE_SIZE)
        val same = pageAfter(last.createdAt - 1u, 200u).filter { it.createdAt == last.createdAt }
        val seen = messages.mapTo(HashSet()) { it.id }
        val add = (same + newer).filter { seen.add(it.id) }
        if (add.isEmpty() || newer.size < PAGE_SIZE.toInt()) atLatest = true
        var next = messages + add
        if (next.size > WINDOW) {
            next = next.drop(next.size - WINDOW)
            if (olderState == OlderState.NONE) olderState = OlderState.IDLE
        }
        messages = next
    }

    /** `awaitMine`: after posting, scroll again when our message arrives. */
    fun jumpToLatest(awaitMine: Boolean = false) = run {
        awaitingMine = awaitMine
        atLatest = true
        olderState = OlderState.IDLE
        paged = false
        messages = pageOf(PAGE_SIZE, null)
        scrollToken += 1
        fillNow()
    }

    companion object {
        /** messages kept on screen at most; older / newer pages are dropped from the other end */
        const val WINDOW = 600
        val PAGE_SIZE = 100u
        @OptIn(ExperimentalCoroutinesApi::class)
        private val SERIAL = Dispatchers.IO.limitedParallelism(1)
    }
}
