package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.FeedRow

/**
 * The rows a feed screen shows and its paging (iOS FeedView reload / loadOlder /
 * loadNewer / jumpToLatest / travelBack): at most [WINDOW] rows, oldest first,
 * pages of [PAGE_SIZE] from nostrdb, shown at once; what the relays add is put in its
 * place (see [History]). The state changes on one IO thread at a time, in call order
 * (while a relay is asked, other work goes on); the screen only observes.
 *
 * With `around` the window opens at the time of that post and always holds it, also when
 * the feed does not (see [MomentTimeline]).
 */
class FeedWindow(private val engine: Engine, val feed: String, private val scope: CoroutineScope, around: FeedRow? = null) {
    /** the post the window was opened around */
    val aroundId: String? = around?.id
    /** its row as shown when the feed does not have it (null once it is deleted) */
    private var origin = around
    var rows by mutableStateOf(listOfNotNull(around))
        private set
    /** true while the window ends at the newest row (new rows are appended) */
    var atLatest by mutableStateOf(around == null)
        private set
    var olderState by mutableStateOf(OlderState.IDLE)
        private set
    /** a new one scrolls the list (jump to latest, a travel step, our post arrived) */
    var scrollTo by mutableStateOf(ScrollTo(null).apply { done = around != null })
        private set
    /** time travel: showing rows up to this time (null = following the latest) */
    var travelUntil by mutableStateOf(around?.createdAt)
        private set
    /** waiting for relays to fill the travel point */
    var travelFetching by mutableStateOf(around != null)
        private set
    /**
     * opened around a post: there is free space at both ends of the list, so that the post
     * can be in the middle before its neighbours are there. Stays once the list was touched.
     */
    var hasRoom by mutableStateOf(around != null)
        private set
    private var awaitingMine = false
    private var version = ""
    /** asking the relays for what is missing between the rows on screen */
    private var filling by mutableStateOf<Job?>(null)
    val isFilling: Boolean get() = filling != null
    /** asking for the holes between the older rows shown */
    private var checking: Job? = null
    /** no relay answered for what is just below this */
    private var unsure: ULong? = null
    /** the row being read (the first on screen), set by the list */
    @Volatile var reading: (() -> String?)? = null
    /** rows were added at either end since the list was opened */
    private var paged = false
    private var loadingOlder = false
    private var newer: Job? = null
    /** the user scrolled since the last step back in time (with `around`: touched the list) */
    var touched by mutableStateOf(false)
        private set
    /** opened around a post: the rows before / after it were asked for */
    private var filledOlder = false
    private var filledNewer = false
    /** the relays answered the last time newer rows were asked for */
    private var newerAnswered = true
    /** time travel: rows up to here have no holes (null: all of them) */
    private var solid: ULong? = null
    /** how far one step back goes, in seconds */
    private var travelStep = 3600uL

    private fun run(work: suspend () -> Unit) {
        scope.launch(SERIAL) { work() }
    }

    private fun page(limit: UInt, before: ULong?) = readable(engine.feed(feed, limit, before))
    /** stored rows from `floor` up to `before` (exclusive) */
    private fun pageDownTo(floor: ULong, limit: UInt, before: ULong) = readable(engine.feedPage(feed, limit, before, floor))
    /** stored rows after `after` and before `ceil`, the oldest page of them */
    private fun pageUpTo(ceil: ULong, after: ULong) = readable(engine.feedPageAfter(feed, PAGE_SIZE, after, ceil))
    private fun pageAfter(after: ULong, limit: UInt) = readable(engine.feedAfter(feed, after, limit))

    /** reply / target lines name the people mentioned instead of showing nostr:npub… */
    private fun readable(list: List<FeedRow>): List<FeedRow> = list.map { r ->
        val t = r.targetContent?.let { MentionNames.readable(it, engine) }
        val o = r.reposted?.let { o -> o.replyToContent?.let { o.copy(replyToContent = MentionNames.readable(it, engine)) } ?: o }
        if (t == r.targetContent && o == r.reposted) r else r.copy(targetContent = t, reposted = o)
    }

    /**
     * `list` with the post the window was opened around, when its time is within
     * `from`..`upTo` (what the list stands for) and the feed did not have it.
     */
    private fun withOrigin(list: List<FeedRow>, from: ULong? = list.firstOrNull()?.createdAt, upTo: ULong? = list.lastOrNull()?.createdAt): List<FeedRow> {
        val o = origin ?: return list
        if (from == null || upTo == null || o.createdAt < from || o.createdAt > upTo || list.any { it.id == o.id }) return list
        val at = list.indexOfFirst { it.createdAt > o.createdAt }
        return if (at < 0) list + o else list.subList(0, at) + o + list.subList(at, list.size)
    }

    /** The rows around a post: what is stored at once, then what the relays have. Again after the screen was covered: goes on where it was. */
    private fun openAround(o: FeedRow) {
        if (version.isEmpty()) {
            version = engine.feedVersion(feed)
            origin = readable(listOf(o)).first()
            rows = withOrigin(pageDownTo(0u, PAGE_SIZE, o.createdAt + 1u), from = 0u, upTo = o.createdAt)
        } else {
            reloadNow()
        }
        if (atLatest) { fillNow(); return }
        if (!filledOlder) { travelFetching = true; fillNow() }
        if (!filledNewer) loadNewerNow(ahead = true)
    }

    /** The screen came up (or the account changed): start from the latest page. */
    fun open() = run {
        if (aroundId != null) { origin?.let(::openAround); return@run }
        version = ""
        rows = emptyList()
        paged = false
        olderState = OlderState.IDLE
        reloadNow()
        fillNow()
    }

    /** Back in the app: posts from while it was away. */
    fun fill() = run {
        val o = origin
        if (o != null) openAround(o) else fillNow()
    }

    /** Other relays are in use: they may have more, also below the oldest row. */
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
        if (aroundId == null) return@run
        // this window is shown again: nothing moves in it meanwhile
        newer?.cancel()
        newer = null
        travelFetching = false
    }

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
        // (late name, picture, reactions; muted or not)
        origin = origin?.let { o -> engine.note(o.id)?.let { readable(listOf(it)).first() } ?: o }
        if (rows.isEmpty() || mutesChanged || (feed == "notifications" && atLatest && metaChanged)) {
            val before = if (atLatest) null else (rows.lastOrNull()?.createdAt ?: travelUntil)?.plus(1u)
            val first = rows.firstOrNull()
            val last = rows.lastOrNull()?.createdAt
            // rows that come back after unmuting are not to push out the ones being read
            val limit = if (mutesChanged) WINDOW.toUInt() else maxOf(PAGE_SIZE, rows.size.toUInt())
            val again = if (first == null) emptyList() else withOrigin(pageDownTo(first.createdAt, limit, before ?: History.now), first.createdAt, last)
            // (all of them may have been hidden)
            rows = again.ifEmpty { page(PAGE_SIZE, before) }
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
            if (origin?.id in gone) origin = null
            rows = refreshed(rows.filter { r -> r.id !in gone && !((r.kind == 7u || r.kind == 9735u) && r.target in gone) })
        }
    }

    /** Re-read the rows on screen (late names, pictures, target text), adding rows dated inside the range. */
    private fun refreshed(list: List<FeedRow>): List<FeedRow> {
        val first = list.firstOrNull() ?: return list
        val last = list.last().createdAt
        val fresh = pageDownTo(first.createdAt, (list.size + 50).toUInt(), last + 1u)
        val byId = fresh.associateBy { it.id }
        val out = list.map { byId[it.id] ?: origin?.takeIf { o -> o.id == it.id } ?: it }
        val seen = out.mapTo(HashSet()) { it.id }
        val added = fresh.filter { it.createdAt <= last && seen.add(it.id) }
        return if (added.isEmpty()) out else (out + added).sortedBy { it.createdAt }
    }

    /**
     * Rows the relays have but the device misses, from the newest (or the travel
     * point) down to the oldest row on screen. `keepRows`: all the way down, also on the
     * first page, so that the rows being read stay.
     */
    private fun fillNow(keepRows: Boolean = false) {
        if (!(atLatest || travelUntil != null) || (feed != "global" && engine.myPubkey() == null)) return
        val travel = if (atLatest) null else travelUntil
        // opened around a post: what is before it (loadNewer has the rest)
        if (travel != null && aroundId != null && !filledOlder && !keepRows) { fillBefore(travel); return }
        // the list may have been scrolled on past the travel point
        val top = travel?.let { maxOf(it, rows.lastOrNull()?.createdAt ?: 0u) + 1u } ?: History.present
        // newer rows may be added meanwhile (that sets `paged`)
        val paged = paged || (keepRows && rows.isNotEmpty())
        filling?.cancel()
        // this goes down to the oldest row too
        checking?.cancel()
        checking = null
        filling = scope.launch(SERIAL) {
            val few = { !paged && rows.count { it.createdAt < top } < 30 }
            val filled = fillHoles(top, if (travel == null) 4 else 0, settle = aroundId == null && travel != null && !paged, few)
            filling = null
            unsure = if (filled.answered) null else top
            travelFetching = false
        }
    }

    /**
     * Ask the relays for what is missing from `top` down to the oldest row, and put it in
     * its place. `settle`: a jump back in time shows its end until the list is touched.
     */
    private suspend fun fillHoles(top: ULong, retries: Int = 0, settle: Boolean = false, few: () -> Boolean = { false }): History.Filled {
        val filled = History.fill(engine, feed, top, retries, { rows.firstOrNull()?.createdAt }, few) { floor, before ->
            val settles = settle && !touched
            val from = if (few()) floor else maxOf(floor, rows.firstOrNull()?.createdAt ?: 0u)
            // newer than the rows here: shown by going on to them
            val last = rows.lastOrNull()
            val to = if (atLatest || settles || last == null) before else minOf(before, last.createdAt + 1u)
            val page = History.away { History.stored(from, to, { it.id }, { it.createdAt }) { pageDownTo(from, 300u, it) } }
            currentCoroutineContext().ensureActive()
            if (page.isEmpty()) return@fill
            val next = inserting(page, rows, { it.id }, { it.createdAt })
            val upToPoint = next.filter { it.createdAt < top }
            if (settles && !touched && upToPoint.isNotEmpty() && upToPoint.last().id != rows.lastOrNull { it.createdAt < top }?.id) {
                // the stored rows ended before the point gone back to: show that; the
                // newer rows follow again below
                show(upToPoint.takeLast(WINDOW), scroll = true)
                loadNewerNow(ahead = true)
            } else if (next.size != rows.size) {
                showAroundRead(next)
            }
        }
        filled.hole?.let(::leaveOut)
        return filled
    }

    /** Show these rows: when they are too many, the ones around the row being read. */
    private fun showAroundRead(next: List<FeedRow>) {
        val read = reading?.invoke()
        val keep = rowsToKeep(next.size, WINDOW, next.indexOfFirst { it.id == read }.takeIf { it >= 0 })
        if (keep.first > 0 && olderState == OlderState.NONE) olderState = OlderState.IDLE
        if (keep.last < next.size - 1) {
            atLatest = false
            solid = solid?.let { minOf(it, next[keep.last].createdAt) }
        }
        rows = withOrigin(next.slice(keep))
    }

    /** A hole just below `hole` is too long to fill at once: only the side being read stays, the other one comes again by scrolling there. */
    private fun leaveOut(hole: ULong) {
        if ((rows.firstOrNull() ?: return).createdAt >= hole) return
        val id = reading?.invoke()
        val read = rows.firstOrNull { it.id == id } ?: rows.last()
        if (read.createdAt >= hole) {
            rows = rows.filter { it.createdAt >= hole }
            if (olderState == OlderState.NONE) olderState = OlderState.IDLE
        } else {
            rows = rows.filter { it.createdAt < hole }
            atLatest = false
            solid = minOf(engine.historyCoveredAfter(feed, read.createdAt) - 1u, rows.last().createdAt)
        }
    }

    /**
     * Older rows were shown from the device: ask for what may be missing between them.
     * One that is running goes on down to the rows added meanwhile.
     */
    private fun checkOlder(from: ULong) {
        if (checking != null) return
        val top = maxOf(from, unsure ?: 0u)
        checking = scope.launch(SERIAL) {
            var filled: History.Filled
            do {
                val oldest = rows.firstOrNull()?.createdAt
                filled = fillHoles(top)
            } while (filled.answered && filled.hole == null && rows.firstOrNull()?.createdAt != oldest)
            checking = null
            unsure = if (filled.answered) null else top
        }
    }

    /** Opened around a post at `t`: the rows up to it without holes, a page of them unless the user went further. */
    private fun fillBefore(t: ULong) {
        filling?.cancel()
        filling = scope.launch(SERIAL) {
            // (a post dated in the future: relays answer up to now)
            val filled = fillHoles(minOf(t + 1u, History.present)) { !touched && rows.count { it.createdAt <= t } < 30 }
            filledOlder = filled.answered
            filling = null
            if (newer == null) fetched()
        }
    }

    private fun fetched() {
        travelFetching = false
        // (no answer: there may be too few rows to hold the post in the middle)
        if (!touched && filledOlder && filledNewer) hasRoom = false
    }

    /** Replace the rows; `scroll`: and go to the newest of them (rows added later do not move the target). */
    private fun show(next: List<FeedRow>, scroll: Boolean) = Snapshot.withMutableSnapshot {
        rows = next
        if (scroll) scrollTo = ScrollTo(next.lastOrNull()?.id)
    }

    /** Stored rows just above the oldest one. */
    private suspend fun showOlder(first: FeedRow): Boolean {
        val add = History.away {
            // the rest of the same second too
            pageDownTo(0u, PAGE_SIZE, first.createdAt) + pageDownTo(first.createdAt, 200u, first.createdAt + 1u)
        }
        // the list went elsewhere meanwhile
        if (rows.firstOrNull()?.id != first.id) return true
        val seen = rows.mapTo(HashSet()) { it.id }
        val new = add.filter { seen.add(it.id) }
        if (new.isEmpty()) return false
        var next = withOrigin(new.sortedBy { it.createdAt } + rows)
        if (next.size > WINDOW) { next = next.take(WINDOW); atLatest = false }
        rows = next
        paged = true
        return true
    }

    fun loadOlder() = run {
        if (olderState == OlderState.NONE || loadingOlder) return@run
        val first = rows.firstOrNull() ?: return@run
        // (the first page is still coming)
        if (filling != null && rows.size < 30) return@run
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
            // what is stored at once, what is missing in between as it comes
            if (showOlder(first)) { checkOlder(before); return }
            val floor = History.covered(engine, feed, before)
            if (rows.firstOrNull()?.id != first.id) return
            if (floor == 0uL) {
                rows = withOrigin(rows, from = 0u)
                olderState = OlderState.NONE
                return
            }
            olderState = OlderState.FETCHING
            val ok = History.load(engine, feed, floor)
            if (!ok || rows.firstOrNull()?.id != first.id) return
        }
    }

    /** Going on to newer posts, from a travel point or after scrolling far back. */
    fun loadNewer() = run { loadNewerNow(ahead = false) }

    /** `ahead`: right after a jump, before the user scrolls: stays in time travel even when there is nothing newer. */
    private fun loadNewerNow(ahead: Boolean) {
        if (atLatest) return
        val end = rows.lastOrNull()?.createdAt ?: return
        if (!ahead) {
            // what is stored at once; holes before it are filled below, from here on
            if (solid == null) solid = end
            addNewer(pageUpTo(History.now, end))
            if (newer != null) return
        }
        newer?.cancel()
        if (ahead) solid = travelUntil
        // ask for about as long a stretch as a page took so far
        // (opened around a post, stored rows may lie far apart until the holes are filled)
        val holes = aroundId != null && (ahead || (solid ?: end) < end)
        val span = if (holes) 600uL else maxOf(600uL, end - rows[maxOf(0, rows.size - PAGE_SIZE.toInt())].createdAt)
        newer = scope.launch(SERIAL) {
            try {
                goOn(ahead, span)
                if (ahead) filledNewer = newerAnswered
            } finally {
                // (a cancelled run leaves the state to the one that replaced it)
                if (newer === coroutineContext.job) {
                    newer = null
                    if (filling == null) fetched()
                }
            }
        }
    }

    private suspend fun goOn(ahead: Boolean, firstSpan: ULong) {
        var span = firstSpan
        newerAnswered = true
        val t = travelUntil
        if (ahead && t != null) {
            // what the device has can be scrolled to at once; holes are filled below
            val stored = History.away { pageUpTo(minOf(t + travelStep, History.now), t) }
            if (atLatest) return
            addNewer(stored)
        }
        var asked = 0
        // known to have nothing to show up to here: go on from there, not from the last row again
        var quiet = 0uL
        var end = 0uL
        while (asked < 12) {
            if (atLatest) return
            val last = rows.lastOrNull()?.createdAt ?: return
            // (rows were taken off the new end meanwhile)
            if (last < end) quiet = 0u
            end = last
            // up to here the rows on screen have no holes
            val base = maxOf(minOf(solid ?: last, last), quiet)
            var up = History.away { engine.historyCoveredAfter(feed, base) }
            if (atLatest) return
            // up to a moment ago: the live subscription has the rest
            val latest = up + 60u >= History.present
            if (latest) up = History.now
            if (up > base + 1u) {
                val ceil = up
                // the rest of the same second too
                val page = History.away { pageDownTo(base, 200u, base + 1u) + pageUpTo(ceil, base) }
                if (atLatest) return
                val reached = page.lastOrNull()?.createdAt?.takeIf { it > base }
                solid = reached ?: (up - 1u)
                addNewer(page)
                if (reached != null) {
                    // opened around a post: enough after it to have it in the middle
                    if (reached > last && !(ahead && aroundId != null && rows.count { it.createdAt > (t ?: 0u) } < 20)) return
                    continue
                }
                quiet = up - 1u
                if (latest) {
                    // nothing newer than the last row: follow the latest again
                    if (!ahead) followLatest()
                    return
                }
                continue
            }
            travelFetching = true
            asked += 1
            val stretch = span
            val ok = History.away { engine.loadHistoryAfter(feed, base, stretch) }
            if (atLatest) return
            if (!ok) {
                newerAnswered = false
                // offline: go on with what is stored
                if (engine.connectedRelays() != 0u && !(ahead && aroundId != null)) return
                val page = History.away { pageUpTo(History.now, last) }
                if (!atLatest && !addNewer(page) && !ahead) followLatest()
                return
            }
            span = minOf(span * 2u, 365uL * 86_400u)
        }
    }

    private fun followLatest() {
        rows = withOrigin(rows, upTo = History.now)
        travelUntil = null
        atLatest = true
    }

    /** Put newer rows (or ones missing in between) in their place. */
    private fun addNewer(add: List<FeedRow>): Boolean {
        val next = inserting(add, rows, { it.id }, { it.createdAt })
        if (next.size == rows.size) return false
        showAroundRead(next)
        paged = true
        return true
    }

    /** `awaitMine`: after posting, scroll again when our note arrives. */
    fun jumpToLatest(awaitMine: Boolean = false) = run {
        awaitingMine = awaitMine
        touched = true
        hasRoom = false
        atLatest = true
        olderState = OlderState.IDLE
        travelUntil = null
        travelFetching = false
        paged = false
        newer?.cancel()
        newer = null
        solid = null
        val latest = withOrigin(page(PAGE_SIZE, null))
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
        travelStep = step
        val t = if (base > step) base - step else 0u
        travelUntil = t
        paged = false
        touched = false
        solid = null
        newer?.cancel()
        showTravel(t)
        travelFetching = true
        fillNow()
        // at the same time, so the list goes on to newer posts right away
        loadNewerNow(ahead = true)
    }

    /** Show the page that ends at `t` (inclusive), scrolled to its newest row. */
    private fun showTravel(t: ULong) {
        val p = page(PAGE_SIZE, t + 1u)
        if (p.map { it.id } != rows.map { it.id }) show(p, scroll = true)
        atLatest = false
        olderState = OlderState.IDLE
    }

    /** where to scroll: the row `id`, or the newest one (null); each request is a new object */
    class ScrollTo(val id: String?) {
        /** the list went there (it may be shown anew, see [MomentTimeline]) */
        var done = false
    }

    companion object {
        const val WINDOW = 600
        val PAGE_SIZE = 100u
        @OptIn(ExperimentalCoroutinesApi::class)
        private val SERIAL = Dispatchers.IO.limitedParallelism(1)
    }
}
