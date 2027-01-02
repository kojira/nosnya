package io.kojira.nosnya

import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.MediaLoad
import uniffi.nosnya_core.MediaPost

/** PAUSED: looked far enough for one time. */
enum class MediaStatus { IDLE, LOADING, PAUSED, END, NO_ANSWER, OFFLINE }

/**
 * The pictures and videos of a feed, kept while the app runs: coming back shows them at
 * once, where they were left (iOS MediaListModel). Paging and order are the core's (`MediaFeed`).
 */
class MediaListModel(private val engine: Engine, name: String) {
    private val feed = engine.mediaFeed(name)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    /** where the list is */
    val grid = LazyGridState()
    var posts by mutableStateOf(emptyList<MediaPost>())
        private set
    var newer by mutableIntStateOf(0)
        private set
    var status by mutableStateOf(MediaStatus.IDLE)
        private set
    /** bumped to scroll to the top */
    var toTop by mutableIntStateOf(0)
        private set
    private var shown: ULong? = null
    private var visible = false

    fun appear() {
        visible = true
        feed.reopen()
        val first = posts.isEmpty()
        scope.launch {
            // what the device has first, then the relays
            if (first) away { feed.stored(PAGE * 2u) }
            publish()
            catchUp()
            if (first || status == MediaStatus.IDLE) loadMore()
        }
    }

    fun disappear() {
        visible = false
        feed.leave()
    }

    /** The app was away, or other relays are in use. */
    fun askAgain() { scope.launch { catchUp() } }

    private suspend fun catchUp() {
        away { feed.catchUp() }
        publish()
        // not the end any more: other relays, or answers that no longer count
        if (status == MediaStatus.END && !away { feed.ended() }) { status = MediaStatus.IDLE; loadMore() }
    }

    suspend fun coreChanged() {
        if (!visible) return
        away { feed.refresh() }
        publish()
        // connected again
        if (status == MediaStatus.OFFLINE && away { engine.connectedRelays() } > 0u) loadMore()
    }

    fun loadMore() {
        if (!visible || status == MediaStatus.LOADING || status == MediaStatus.END) return
        status = MediaStatus.LOADING
        scope.launch {
            val result = away { feed.load(PAGE) }
            publish()
            status = when (result) {
                MediaLoad.MORE -> MediaStatus.IDLE
                MediaLoad.PAUSED -> if (visible) MediaStatus.PAUSED else MediaStatus.IDLE
                MediaLoad.END -> MediaStatus.END
                MediaLoad.NO_ANSWER -> MediaStatus.NO_ANSWER
                MediaLoad.OFFLINE -> MediaStatus.OFFLINE
            }
        }
    }

    fun showNewer() {
        scope.launch {
            val kept = away { feed.showNewer() }
            if (!kept) away { feed.stored(PAGE * 2u) }
            publish()
            toTop++
            if (!kept) {
                if (status != MediaStatus.LOADING) status = MediaStatus.IDLE
                loadMore()
            }
        }
    }

    fun goToTop() { if (newer > 0) showNewer() else toTop++ }

    /** The last post on screen (null: the screen is not full). */
    suspend fun lookingAt(last: String?) { if (away { feed.lookingAt(last) }) publish() }

    private suspend fun publish() {
        val changes = feed.changes()
        if (changes == shown) return
        val (now, waiting) = away { feed.posts() to feed.newer().toInt() }
        // a later one was faster
        if ((shown ?: 0u) > changes) return
        shown = changes
        if (now != posts) {
            // the grid would stay at what was first: the end of an empty list
            if (posts.isEmpty() && grid.firstVisibleItemIndex == 0 && grid.layoutInfo.totalItemsCount == 1) grid.requestScrollToItem(0)
            posts = now
        }
        newer = waiting
    }

    private suspend fun <T> away(block: () -> T): T = withContext(Dispatchers.IO) { block() }

    private companion object {
        /** a page: a few screens of squares */
        const val PAGE = 30u
    }
}

/** The lists opened last. */
object MediaLists {
    private const val MOST = 4
    private var account: String? = null
    private val open = LinkedHashMap<String, MediaListModel>()

    fun list(name: String, model: AppModel): MediaListModel {
        if (account != model.npub) {
            account = model.npub
            open.clear()
        }
        val list = open.remove(name) ?: MediaListModel(model.engine, name)
        open[name] = list
        if (open.size > MOST) open.remove(open.keys.first())
        return list
    }
}
