package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.FeedRow

/**
 * The rows a feed screen shows and its paging (iOS FeedView reload / loadOlder /
 * loadNewer / jumpToLatest / travelBack): at most [WINDOW] rows, oldest first,
 * pages of [PAGE_SIZE] from nostrdb, shown only as far as the relays have answered
 * for (see [History]). The state changes on one IO thread at a time, in call order
 * (while a relay is asked, other work goes on); the screen only observes.
 */
class FeedWindow(private val engine: Engine, val feed: String, private val scope: CoroutineScope) {
    var rows by mutableStateOf(emptyList<FeedRow>())
        private set
    /** true while the window ends at the newest row (new rows are appended) */
    var atLatest by mutableStateOf(true)
        private set
    var olderState by mutableStateOf(OlderState.IDLE)
        private set
    /** a new one scrolls the list (jump to latest, a travel step, our post arrived) */
    var scrollTo by mutableStateOf(ScrollTo(null))
        private set
    /** time travel: showing rows up to this time (null = following the latest) */
    var travelUntil by mutableStateOf<ULong?>(null)
        private set
    /** waiting for relays to fill the travel point */
    var travelFetching by mutableStateOf(false)
        private set
    private var awaitingMine = false
    private var version = ""
    /** asking the relays for what is missing between the rows on screen */
    private var filling by mutableStateOf<Job?>(null)
    val isFilling: Boolean get() = filling != null
    /** rows were added at either end since the list was opened */
    private var paged = false
    private var loadingOlder = false
    /** the user scrolled since the last step back in time */
    @Volatile private var touched = false

    private fun run(work: suspend () -> Unit) {
        scope.launch(SERIAL) { work() }
    }

    private fun page(limit: UInt, before: ULong?) = readable(engine.feed(feed, limit, before))
    /** stored rows from `floor` up to `before` (exclusive) */
    private fun pageDownTo(floor: ULong, limit: UInt, before: ULong) = readable(engine.feedPage(feed, limit, before, floor))
    private fun pageAfter(after: ULong, limit: UInt) = readable(engine.feedAfter(feed, after, limit))

    /** reply / target lines name the people mentioned instead of showing nostr:npub… */
    private fun readable(list: List<FeedRow>): List<FeedRow> = list.map { r ->
        val t = r.targetContent?.let { MentionNames.readable(it, engine) }
        val o = r.reposted?.let { o -> o.replyToContent?.let { o.copy(replyToContent = MentionNames.readable(it, engine)) } ?: o }
        if (t == r.targetContent && o == r.reposted) r else r.copy(targetContent = t, reposted = o)
    }

    /** The screen came up (or the account changed): start from the latest page. */
    fun open() = run {
        version = ""
        rows = emptyList()
        paged = false
        olderState = OlderState.IDLE
        reloadNow()
        fillNow()
    }

    /** Back in the app: posts from while it was away. */
    fun fill() = run { fillNow() }

    /** The screen went away. */
    fun close() = run { filling?.cancel(); filling = null }

    fun touch() { touched = true }

    fun reload() = run { reloadNow() }

    private fun reloadNow() {
        val v = engine.feedVersion(feed)
        if (v == version) return
        // after the head (time:count) come generations (meta, deletions, reactions…)
        val metaChanged = version.split(':').drop(2) != v.split(':').drop(2)
        // the last field is the mute generation: rebuild the window on mute changes
        val mutesChanged = version.substringAfterLast(':') != v.substringAfterLast(':')
        version = v
        if (rows.isEmpty() || mutesChanged || (feed == "notifications" && atLatest && metaChanged)) {
            val before = if (atLatest) null else (rows.lastOrNull()?.createdAt ?: travelUntil)?.plus(1u)
            val first = rows.firstOrNull()
            rows = if (first == null) page(PAGE_SIZE, before) else pageDownTo(first.createdAt, maxOf(PAGE_SIZE, rows.size.toUInt()), before ?: History.now)
            return
        }
        val last = rows.lastOrNull()
        if (atLatest && last != null) {
            val seen = rows.mapTo(HashSet()) { it.id }
            val add = pageAfter(if (last.createdAt > 0u) last.createdAt - 1u else 0u, 500u).filter { seen.add(it.id) }
            var next = rows + add
            if (next.size > WINDOW) { next = next.drop(next.size - WINDOW); olderState = OlderState.IDLE }
            rows = next
            if (awaitingMine && add.any { it.mine }) { awaitingMine = false; scrollTo = ScrollTo(null) }
        }
        if (metaChanged || atLatest) rows = refreshed(rows)
        // deleted by their authors (NIP-09): gone at once, with reactions / zaps on them
        val gone = engine.deletedAmong(rows.flatMap { listOfNotNull(it.id, it.target) }).toSet()
        if (gone.isNotEmpty()) {
            rows = refreshed(rows.filter { r -> r.id !in gone && !((r.kind == 7u || r.kind == 9735u) && r.target in gone) })
        }
    }

    /** Re-read the rows on screen (late names, pictures, target text), adding rows dated inside the range. */
    private fun refreshed(list: List<FeedRow>): List<FeedRow> {
        val first = list.firstOrNull() ?: return list
        val last = list.last().createdAt
        val fresh = pageDownTo(first.createdAt, (list.size + 50).toUInt(), last + 1u)
        val byId = fresh.associateBy { it.id }
        val out = list.map { byId[it.id] ?: it }
        val seen = out.mapTo(HashSet()) { it.id }
        val added = fresh.filter { it.createdAt <= last && seen.add(it.id) }
        return if (added.isEmpty()) out else (out + added).sortedBy { it.createdAt }
    }

    /**
     * Rows the relays have but the device misses, from the newest (or the travel
     * point) down to the oldest row on screen.
     */
    private fun fillNow() {
        if (!(atLatest || travelUntil != null) || (feed != "global" && engine.myPubkey() == null)) return
        val travel = if (atLatest) null else travelUntil
        // the list may have been scrolled on past the travel point
        val top = travel?.let { maxOf(it, rows.lastOrNull()?.createdAt ?: 0u) + 1u } ?: History.present
        // newer rows may be added meanwhile (that sets `paged`)
        val paged = paged
        filling?.cancel()
        filling = scope.launch(SERIAL) {
            val floor = History.fill(engine, feed, top, { rows.firstOrNull()?.createdAt }) { floor ->
                !paged && engine.feedPage(feed, 30u, top, floor).size >= 30
            }
            filling = null
            travelFetching = false
            if (floor == null || travel != (if (atLatest) null else travelUntil)) return@launch
            // rows below a hole that was too long to fill are loaded again by scrolling
            val from = if (travel != null && !paged) floor else maxOf(floor, rows.firstOrNull()?.createdAt ?: 0u)
            // travelling: rows already added after the point asked about stay
            val after = if (travel == null) emptyList() else rows.filter { it.createdAt >= top }
            val limit = if (!paged && rows.size - after.size <= PAGE_SIZE.toInt()) PAGE_SIZE else WINDOW.toUInt()
            val page = pageDownTo(from, limit, if (travel == null) History.now else top)
            // not scrolled since the jump: show the travel point itself (the stored rows
            // may have ended well before it); the newer rows follow again below
            val settle = travel != null && !paged && !touched
            val next = if (settle) page else page + after
            if (page.isEmpty() || next.map { it.id } == rows.map { it.id }) return@launch
            val newEnd = settle && next.last().id != rows.lastOrNull()?.id
            show(next, scroll = newEnd)
        }
    }

    /** Replace the rows; `scroll`: and go to the newest of them (rows added later do not move the target). */
    private fun show(next: List<FeedRow>, scroll: Boolean) = Snapshot.withMutableSnapshot {
        rows = next
        if (scroll) scrollTo = ScrollTo(next.lastOrNull()?.id)
    }

    /** Stored rows just above the oldest one, only as far as there are no holes. */
    private suspend fun showOlder(first: FeedRow, floor: ULong): Boolean {
        val add = History.away {
            // the rest of the same second too
            pageDownTo(floor, PAGE_SIZE, first.createdAt) + pageDownTo(first.createdAt, 200u, first.createdAt + 1u)
        }
        // the list went elsewhere meanwhile
        if (rows.firstOrNull()?.id != first.id) return true
        val seen = rows.mapTo(HashSet()) { it.id }
        val new = add.filter { seen.add(it.id) }
        if (new.isEmpty()) return false
        var next = new.sortedBy { it.createdAt } + rows
        if (next.size > WINDOW) { next = next.take(WINDOW); atLatest = false }
        rows = next
        paged = true
        return true
    }

    fun loadOlder() = run {
        if (olderState == OlderState.NONE || loadingOlder || filling != null) return@run
        val first = rows.firstOrNull() ?: return@run
        loadingOlder = true
        try {
            loadOlderThan(first)
        } finally {
            loadingOlder = false
            if (olderState == OlderState.FETCHING) olderState = OlderState.IDLE
        }
    }

    private suspend fun loadOlderThan(first: FeedRow) {
        // (a post dated in the future: relays answer up to now)
        val before = minOf(first.createdAt + 1u, History.present)
        // a stretch without posts to show: keep going back
        repeat(9) {
            val floor = engine.historyCovered(feed, before)
            if (floor < before && showOlder(first, floor)) return
            if (floor == 0uL) { olderState = OlderState.NONE; return }
            olderState = OlderState.FETCHING
            val ok = History.load(engine, feed, floor)
            if (rows.firstOrNull()?.id != first.id) return
            if (!ok) {
                // offline: what is stored is all there is to show
                if (engine.connectedRelays() == 0u) showOlder(first, 0u)
                return
            }
        }
    }

    fun loadNewer() = run {
        // while time-travelling the page ends at the travel point: no paging forward
        if (atLatest || travelUntil != null) return@run
        val last = rows.lastOrNull() ?: return@run
        val newer = pageAfter(last.createdAt, PAGE_SIZE)
        val same = pageAfter(last.createdAt - 1u, 200u).filter { it.createdAt == last.createdAt }
        val seen = rows.mapTo(HashSet()) { it.id }
        val add = (same + newer).filter { seen.add(it.id) }
        if (add.isEmpty() || newer.size < PAGE_SIZE.toInt()) atLatest = true
        var next = rows + add
        if (next.size > WINDOW) { next = next.drop(next.size - WINDOW); if (olderState == OlderState.NONE) olderState = OlderState.IDLE }
        rows = next
    }

    /** `awaitMine`: after posting, scroll again when our note arrives. */
    fun jumpToLatest(awaitMine: Boolean = false) = run {
        awaitingMine = awaitMine
        atLatest = true
        olderState = OlderState.IDLE
        travelUntil = null
        travelFetching = false
        paged = false
        val latest = page(PAGE_SIZE, null)
        Snapshot.withMutableSnapshot { rows = latest; scrollTo = ScrollTo(null) }
        fillNow()
    }

    /** Travel mode turned on: keep the current window in place until the first step back. */
    fun freeze() = run {
        travelUntil = History.seconds()
        atLatest = false
        // the filling for "latest" that was running no longer applies
        if (filling != null) fillNow()
    }

    /** Go back `minutes` from what is shown now. */
    fun travelBack(minutes: Int) = run {
        val step = maxOf(5, minutes).toULong() * 60u
        val base = travelUntil ?: History.seconds()
        val t = if (base > step) base - step else 0u
        travelUntil = t
        paged = false
        touched = false
        showTravel(t)
        travelFetching = true
        fillNow()
    }

    /** Show the page that ends at `t` (inclusive), scrolled to its newest row. */
    private fun showTravel(t: ULong) {
        val p = page(PAGE_SIZE, t + 1u)
        if (p.map { it.id } != rows.map { it.id }) show(p, scroll = true)
        atLatest = false
        olderState = OlderState.IDLE
    }

    /** where to scroll: the row `id`, or the newest one (null); each request is a new object */
    class ScrollTo(val id: String?)

    companion object {
        const val WINDOW = 600
        val PAGE_SIZE = 100u
        @OptIn(ExperimentalCoroutinesApi::class)
        private val SERIAL = Dispatchers.IO.limitedParallelism(1)
    }
}
