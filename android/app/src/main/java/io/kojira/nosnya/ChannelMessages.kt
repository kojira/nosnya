package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Message42

/** Older history: nothing pending, asking relays, or the channel's first message is shown. */
enum class OlderState { IDLE, FETCHING, NONE }

/**
 * The window of messages a channel screen shows and its paging (iOS ChannelView
 * reload / loadOlder / loadNewer / jumpToLatest): at most [WINDOW] messages, pages
 * of [PAGE_SIZE] from nostrdb, relays asked when nostrdb has nothing older.
 */
class ChannelMessages(private val engine: Engine, private val channelId: String) {
    var messages by mutableStateOf(emptyList<Message42>())
        private set
    /** true while the window ends at the newest message (new messages are appended) */
    var atLatest by mutableStateOf(true)
        private set
    var olderState by mutableStateOf(OlderState.IDLE)
    /** bumped to scroll to the newest message (after posting / jump to latest) */
    var scrollToken by mutableIntStateOf(0)
        private set
    /** after posting: scroll to our message when it shows up */
    var awaitingMine = false
    private var version = ""

    fun reload() {
        // cheap check first; only copy messages across the FFI when something changed
        val v = engine.channelVersion(channelId, PAGE_SIZE)
        if (v == version) return
        // the last field is the mute generation: rebuild the window on mute changes
        val mutesChanged = version.substringAfterLast(':') != v.substringAfterLast(':')
        version = v
        if (messages.isEmpty() || mutesChanged) {
            val before = if (atLatest) null else messages.lastOrNull()?.let { it.createdAt + 1u }
            messages = engine.messages(channelId, maxOf(PAGE_SIZE, messages.size.toUInt()), before)
            return
        }
        if (atLatest) {
            // append what is new after the last message we show; refresh names / pictures
            val last = messages.lastOrNull()?.createdAt ?: 0u
            val seen = messages.mapTo(HashSet()) { it.id }
            val add = engine.messagesAfter(channelId, if (last > 0u) last - 1u else 0u, 500u).filter { seen.add(it.id) }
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
        if (olderState == OlderState.FETCHING) { olderState = OlderState.IDLE; loadOlder() }
    }

    /** Re-read the visible range so late names / pictures and messages dated inside it appear. */
    private fun refreshed(list: List<Message42>): List<Message42> {
        val first = list.firstOrNull() ?: return list
        val last = list.last().createdAt
        val fresh = engine.messagesAfter(channelId, if (first.createdAt > 0u) first.createdAt - 1u else 0u, (list.size + 50).toUInt())
        val byId = fresh.associateBy { it.id }
        val rows = list.map { byId[it.id] ?: it }
        val seen = rows.mapTo(HashSet()) { it.id }
        val added = fresh.filter { it.createdAt <= last && seen.add(it.id) }
        // stable sort: same-second messages keep their order
        return if (added.isEmpty()) rows else (rows + added).sortedBy { it.createdAt }
    }

    /** Prepend an older page from nostrdb; if nostrdb has nothing older, ask relays. Returns true when relays are asked. */
    fun loadOlder(): Boolean {
        if (olderState == OlderState.NONE) return false
        val first = messages.firstOrNull() ?: return false
        val older = engine.messages(channelId, PAGE_SIZE, first.createdAt)
        // same-second messages: before is exclusive, so pick up the rest of that second
        val sameSecond = engine.messagesAfter(channelId, first.createdAt - 1u, 200u).filter { it.createdAt == first.createdAt }
        val seen = messages.mapTo(HashSet()) { it.id }
        val add = (older + sameSecond).filter { seen.add(it.id) }
        if (add.isEmpty()) {
            if (olderState == OlderState.IDLE) {
                olderState = if (engine.loadOlderMessages(channelId, first.createdAt)) OlderState.FETCHING else OlderState.NONE
                return olderState == OlderState.FETCHING
            }
            return false
        }
        var next = add.sortedBy { it.createdAt } + messages
        if (next.size > WINDOW) {
            next = next.take(WINDOW)
            atLatest = false
        }
        messages = next
        return false
    }

    /** Relays answered with nothing new: stop asking (called after a timeout). */
    fun olderTimedOut() {
        if (olderState != OlderState.FETCHING) return
        val first = messages.firstOrNull()?.createdAt ?: 0u
        if (engine.messages(channelId, 1u, first).isEmpty()) {
            olderState = if (engine.loadOlderMessages(channelId, first)) OlderState.IDLE else OlderState.NONE
        }
    }

    /** Append a newer page when the window does not reach the latest message. */
    fun loadNewer() {
        if (atLatest) return
        val last = messages.lastOrNull() ?: return
        val newer = engine.messagesAfter(channelId, last.createdAt, PAGE_SIZE)
        val same = engine.messagesAfter(channelId, last.createdAt - 1u, 200u).filter { it.createdAt == last.createdAt }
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

    fun jumpToLatest() {
        atLatest = true
        olderState = OlderState.IDLE
        messages = engine.messages(channelId, PAGE_SIZE, null)
        scrollToken += 1
    }

    companion object {
        /** messages kept on screen at most; older / newer pages are dropped from the other end */
        const val WINDOW = 600
        val PAGE_SIZE = 100u
    }
}
