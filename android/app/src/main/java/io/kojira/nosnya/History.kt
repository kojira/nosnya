package io.kojira.nosnya

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Engine

/**
 * Going back in a timeline or a channel (iOS History): what is stored is shown at once.
 * What the relays have not answered for yet (core `history.rs`) is asked for behind it,
 * and rows that come are put in their place.
 */
object History {
    /** for showing: posts from slightly fast clocks too */
    val now: ULong get() = seconds() + 60u
    /** for asking: relays can only answer up to this moment */
    val present: ULong get() = seconds() + 1u

    fun seconds(): ULong = (System.currentTimeMillis() / 1000).toULong()

    /** Ask the relays for the part just before `before`. False: no relay answered. */
    suspend fun load(engine: Engine, name: String, before: ULong): Boolean = away { engine.loadHistory(name, before) }

    /** Run a blocking core call (some take seconds) without holding up the list's other work. */
    suspend fun <T> away(work: () -> T): T = withContext(Dispatchers.IO) { work() }

    /** How a fill ended; `hole`: there is still one just below this, too long to fill at once. */
    class Filled(val answered: Boolean, val hole: ULong? = null)

    /** How far down from `before` there are no holes. */
    suspend fun covered(engine: Engine, name: String, before: ULong): ULong = away { engine.historyCovered(name, before) }

    /**
     * Fill the holes from `top` down to the oldest row on screen, further while there are
     * `few` rows. `merge` shows what is stored from its first argument up to the second
     * (exclusive), after each answer. No answer: again a while later, `retries` times.
     */
    suspend fun fill(
        engine: Engine, name: String, top: ULong, retries: Int, oldest: () -> ULong?, few: () -> Boolean,
        merge: suspend (ULong, ULong) -> Unit,
    ): Filled {
        var floor = covered(engine, name, top)
        var asked = 0
        var left = retries
        while (true) {
            if (floor == 0uL || (floor < top && floor <= (oldest() ?: 0u) && !few())) return Filled(answered = true)
            if (asked == 12) return Filled(answered = true, hole = floor)
            if (load(engine, name, floor)) {
                asked += 1
                val next = covered(engine, name, top)
                // (other relays are in use by now)
                if (next >= floor) return Filled(answered = false)
                merge(next, floor)
                floor = next
            } else {
                if (left == 0) return Filled(answered = false)
                left -= 1
                delay(10_000)
                floor = covered(engine, name, top)
            }
        }
    }

    /** All stored rows from `floor` up to `before` (exclusive), page by page. */
    fun <T> stored(floor: ULong, before: ULong, id: (T) -> String, at: (T) -> ULong, page: (ULong) -> List<T>): List<T> {
        val all = ArrayList<T>()
        val seen = HashSet<String>()
        var end = before
        while (end > floor) {
            val new = page(end).filter { seen.add(id(it)) }
            if (new.isEmpty()) break
            all += new
            // the rest of the same second too
            end = minOf(new.minOf(at) + 1u, end)
        }
        return all
    }
}

/** Runs `action` each time the app comes back from the background (not when the screen opens). */
@Composable
fun OnAppReturn(action: () -> Unit) {
    val current by rememberUpdatedState(action)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        var away = false
        val watch = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) away = true
            // resumed, not started: MainActivity has told the relays to reconnect by then
            if (event == Lifecycle.Event.ON_RESUME && away) { away = false; current() }
        }
        lifecycle.addObserver(watch)
        onDispose { lifecycle.removeObserver(watch) }
    }
}
