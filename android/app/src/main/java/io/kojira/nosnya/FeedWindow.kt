package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.FeedRow

/**
 * The rows a feed screen shows and its paging (iOS FeedView reload / loadOlder /
 * loadNewer / jumpToLatest / travelBack): at most [WINDOW] rows, oldest first,
 * pages of [PAGE_SIZE] from nostrdb, relays asked when nostrdb has nothing older.
 * Reads run on one IO thread at a time, in call order; the screen only observes.
 */
class FeedWindow(private val engine: Engine, val feed: String, private val scope: CoroutineScope) {
    var rows by mutableStateOf(emptyList<FeedRow>())
        private set
    /** true while the window ends at the newest row (new rows are appended) */
    var atLatest by mutableStateOf(true)
        private set
    var olderState by mutableStateOf(OlderState.IDLE)
        private set
    /** bumped to scroll to the newest row (jump to latest, a travel step, our post arrived) */
    var scrollToken by mutableIntStateOf(0)
        private set
    /** time travel: showing rows up to this time (null = following the latest) */
    var travelUntil by mutableStateOf<ULong?>(null)
        private set
    /** waiting for relays to fill the travel point */
    var travelFetching by mutableStateOf(false)
        private set
    private var awaitingMine = false
    private var version = ""

    private fun run(work: () -> Unit) {
        scope.launch(SERIAL) { work() }
    }

    private fun page(limit: UInt, before: ULong?) = readable(engine.feed(feed, limit, before))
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
        reloadNow()
    }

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
            val before = if (atLatest) null else (travelUntil ?: rows.lastOrNull()?.createdAt)?.plus(1u)
            rows = page(maxOf(PAGE_SIZE, rows.size.toUInt()), before)
            return
        }
        val last = rows.lastOrNull()
        if (atLatest && last != null) {
            val seen = rows.mapTo(HashSet()) { it.id }
            val add = pageAfter(if (last.createdAt > 0u) last.createdAt - 1u else 0u, 500u).filter { seen.add(it.id) }
            var next = rows + add
            if (next.size > WINDOW) { next = next.drop(next.size - WINDOW); olderState = OlderState.IDLE }
            rows = next
            if (awaitingMine && add.any { it.mine }) { awaitingMine = false; scrollToken += 1 }
        }
        if (metaChanged || atLatest) rows = refreshed(rows)
        // deleted by their authors (NIP-09): gone at once, with reactions / zaps on them
        val gone = engine.deletedAmong(rows.flatMap { listOfNotNull(it.id, it.target) }).toSet()
        if (gone.isNotEmpty()) {
            rows = refreshed(rows.filter { r -> r.id !in gone && !((r.kind == 7u || r.kind == 9735u) && r.target in gone) })
        }
        val t = travelUntil
        if (t != null && travelFetching) showTravel(t)
        if (olderState == OlderState.FETCHING) { olderState = OlderState.IDLE; loadOlderNow() }
    }

    /** Re-read the rows on screen (late names, pictures, target text), adding rows dated inside the range. */
    private fun refreshed(list: List<FeedRow>): List<FeedRow> {
        val first = list.firstOrNull() ?: return list
        val last = list.last().createdAt
        val fresh = pageAfter(if (first.createdAt > 0u) first.createdAt - 1u else 0u, (list.size + 50).toUInt())
        val byId = fresh.associateBy { it.id }
        val out = list.map { byId[it.id] ?: it }
        val seen = out.mapTo(HashSet()) { it.id }
        val added = fresh.filter { it.createdAt <= last && seen.add(it.id) }
        return if (added.isEmpty()) out else (out + added).sortedBy { it.createdAt }
    }

    fun loadOlder() = run { loadOlderNow() }

    private fun loadOlderNow() {
        if (olderState == OlderState.NONE) return
        val first = rows.firstOrNull() ?: return
        val older = page(PAGE_SIZE, first.createdAt)
        val same = pageAfter(first.createdAt - 1u, 200u).filter { it.createdAt == first.createdAt }
        val seen = rows.mapTo(HashSet()) { it.id }
        val add = (older + same).filter { seen.add(it.id) }
        if (add.isEmpty()) {
            if (olderState == OlderState.IDLE) {
                olderState = if (engine.loadOlderFeed(feed, first.createdAt)) OlderState.FETCHING else OlderState.NONE
                if (olderState == OlderState.FETCHING) scope.launch { delay(11_000); if (olderState == OlderState.FETCHING) olderState = OlderState.IDLE }
            }
            return
        }
        var next = add.sortedBy { it.createdAt } + rows
        if (next.size > WINDOW) { next = next.take(WINDOW); atLatest = false }
        rows = next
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
        rows = page(PAGE_SIZE, null)
        scrollToken += 1
    }

    /** Travel mode turned on: keep the current window in place until the first step back. */
    fun freeze() = run {
        travelUntil = nowSeconds()
        atLatest = false
    }

    /** Go back `minutes` from what is shown now. */
    fun travelBack(minutes: Int) = run {
        val step = maxOf(5, minutes).toULong() * 60u
        val base = travelUntil ?: nowSeconds()
        val t = if (base > step) base - step else 0u
        travelUntil = t
        showTravel(t)
        // relays may have more around that time than nostrdb
        if (rows.size < PAGE_SIZE.toInt() || (rows.lastOrNull()?.createdAt ?: 0u) + step < t) {
            travelFetching = engine.loadOlderFeed(feed, t + 1u)
            if (travelFetching) scope.launch { delay(11_000); travelFetching = false }
        }
    }

    /** Show the page that ends at `t` (inclusive), scrolled to its newest row. */
    private fun showTravel(t: ULong) {
        val p = page(PAGE_SIZE, t + 1u)
        if (p.map { it.id } != rows.map { it.id }) { rows = p; scrollToken += 1 }
        atLatest = false
        olderState = OlderState.IDLE
    }

    private fun nowSeconds() = (System.currentTimeMillis() / 1000).toULong()

    companion object {
        const val WINDOW = 600
        val PAGE_SIZE = 100u
        @OptIn(ExperimentalCoroutinesApi::class)
        private val SERIAL = Dispatchers.IO.limitedParallelism(1)
    }
}
