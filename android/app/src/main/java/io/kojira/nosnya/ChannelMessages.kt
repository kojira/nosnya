package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Message42

/** Older history: nothing pending, asking relays, or the channel's first message is shown. */
enum class OlderState { IDLE, FETCHING, NONE }

/**
 * The window of messages a channel screen shows and its paging (iOS ChannelView
 * reload / loadOlder / loadNewer / jumpToLatest): at most [WINDOW] messages, pages
 * of [PAGE_SIZE] from nostrdb, shown at once; what the relays add is put in its place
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
    /** asking for the holes between the older messages shown */
    private var checking: Job? = null
    /** no relay answered for what is just below this */
    private var unsure: ULong? = null
    /** the message being read (the first on screen), set by the list */
    @Volatile var reading: (() -> String?)? = null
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
    fun close() = run {
        filling?.cancel()
        filling = null
        checking?.cancel()
        checking = null
    }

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
        // this goes down to the oldest message too
        checking?.cancel()
        checking = null
        filling = scope.launch(SERIAL) {
            val filled = fillHoles(top, retries = 4) { !paged && !keep && messages.size < 30 }
            filling = null
            unsure = if (filled.answered) null else top
        }
    }

    /** Ask the relays for what is missing from `top` down to the oldest message, and put it in its place. */
    private suspend fun fillHoles(top: ULong, retries: Int = 0, few: () -> Boolean = { false }): History.Filled {
        val filled = History.fill(engine, history, top, retries, { messages.firstOrNull()?.createdAt }, few) { floor, before ->
            val from = if (few()) floor else maxOf(floor, messages.firstOrNull()?.createdAt ?: 0u)
            // newer than the messages here: shown by going on to them
            val last = messages.lastOrNull()
            val to = if (atLatest || last == null) before else minOf(before, last.createdAt + 1u)
            val page = History.away { History.stored(from, to, { it.id }, { it.createdAt }) { pageDownTo(from, 300u, it) } }
            currentCoroutineContext().ensureActive()
            val next = inserting(page, messages, { it.id }, { it.createdAt })
            if (next.size == messages.size) return@fill
            // too many: the ones around the message being read
            val read = reading?.invoke()
            val keep = rowsToKeep(next.size, WINDOW, next.indexOfFirst { it.id == read }.takeIf { it >= 0 })
            if (keep.first > 0 && olderState == OlderState.NONE) olderState = OlderState.IDLE
            if (keep.last < next.size - 1) atLatest = false
            messages = next.slice(keep)
        }
        filled.hole?.let(::leaveOut)
        return filled
    }

    /** A hole just below `hole` is too long to fill at once: only the side being read stays, the other one comes again by scrolling there. */
    private fun leaveOut(hole: ULong) {
        if ((messages.firstOrNull() ?: return).createdAt >= hole) return
        val id = reading?.invoke()
        val read = messages.firstOrNull { it.id == id } ?: messages.last()
        if (read.createdAt >= hole) {
            messages = messages.filter { it.createdAt >= hole }
            if (olderState == OlderState.NONE) olderState = OlderState.IDLE
        } else {
            messages = messages.filter { it.createdAt < hole }
            atLatest = false
        }
    }

    /**
     * Older messages were shown from the device: ask for what may be missing between them.
     * One that is running goes on down to the messages added meanwhile.
     */
    private fun checkOlder(from: ULong) {
        if (checking != null) return
        val top = maxOf(from, unsure ?: 0u)
        checking = scope.launch(SERIAL) {
            var filled: History.Filled
            do {
                val oldest = messages.firstOrNull()?.createdAt
                filled = fillHoles(top)
            } while (filled.answered && filled.hole == null && messages.firstOrNull()?.createdAt != oldest)
            checking = null
            unsure = if (filled.answered) null else top
        }
    }

    /** Stored messages just above the oldest one. */
    private fun showOlder(): Boolean {
        val first = messages.firstOrNull() ?: return false
        val seen = messages.mapTo(HashSet()) { it.id }
        // the rest of the same second too
        val same = pageDownTo(first.createdAt, 200u, first.createdAt + 1u)
        val add = (pageDownTo(0u, PAGE_SIZE, first.createdAt) + same).filter { seen.add(it.id) }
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

    /** Prepend an older page: what is stored at once, what is missing in between as it comes. */
    fun loadOlder() = run {
        if (olderState != OlderState.IDLE) return@run
        val first = messages.firstOrNull() ?: return@run
        // (the first page is still coming)
        if (filling != null && messages.size < 30) return@run
        // (a post dated in the future: relays answer up to now)
        val before = minOf(first.createdAt + 1u, History.present)
        if (showOlder()) { checkOlder(before); return@run }
        // a stretch without messages to show: keep going back
        for (i in 0 until 9) {
            val floor = History.covered(engine, history, before)
            if (messages.firstOrNull()?.id != first.id) break
            if (floor == 0uL) { olderState = OlderState.NONE; return@run }
            olderState = OlderState.FETCHING
            val ok = History.load(engine, history, floor)
            if (olderState != OlderState.FETCHING) return@run
            if (messages.firstOrNull()?.id != first.id) break
            if (showOlder()) { checkOlder(before); break }
            if (!ok) break
        }
        if (olderState == OlderState.FETCHING) olderState = OlderState.IDLE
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
        // (a hole too long to fill may be between them)
        if (atLatest) fillNow()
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
