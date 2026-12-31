package io.kojira.nosnya

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Engine

/**
 * Going back in a timeline or a channel without holes (iOS History): stored rows are
 * shown only down to where the relays have answered for (core `history.rs`).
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

    /**
     * Fill the holes from `top` down to the oldest row on screen. `enough` may stop it
     * earlier. Returns how far down there are no holes, null when no relay answered.
     */
    suspend fun fill(engine: Engine, name: String, top: ULong, oldest: () -> ULong?, enough: (ULong) -> Boolean): ULong? {
        var floor = engine.historyCovered(name, top)
        repeat(12) {
            if (floor == 0uL || (floor < top && (floor <= (oldest() ?: 0u) || enough(floor)))) return floor
            if (!load(engine, name, floor)) return null
            floor = engine.historyCovered(name, top)
        }
        return floor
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
