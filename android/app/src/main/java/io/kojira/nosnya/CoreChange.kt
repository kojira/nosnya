package io.kojira.nosnya

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first

/**
 * Runs `action` at once, when a key changes, and after each core change (iOS onCoreChange).
 * The tick is read in the effect, not in the composition: `LaunchedEffect(model.tick)` would
 * recompose the caller, down to each list row, up to 10 times a second.
 * `slow`: at most once a second, for work done by every visible row (iOS slowChanges).
 */
@Composable
fun OnCoreChange(model: AppModel, vararg keys: Any?, slow: Boolean = false, action: suspend () -> Unit) {
    val current by rememberUpdatedState(action)
    LaunchedEffect(model, *keys) {
        while (true) {
            val seen = model.tick
            current()
            if (slow) delay(1_000)
            snapshotFlow { model.tick }.first { it != seen }
            // no frames in the background: wait there, as recomposition does
            withFrameNanos {}
        }
    }
}

/** Runs `action` when turning the cluster on or off put other relays in use: open lists ask them (iOS relaysReplaced). */
@Composable
fun OnRelaysReplaced(model: AppModel, action: () -> Unit) {
    val current by rememberUpdatedState(action)
    LaunchedEffect(model) { snapshotFlow { model.relaysVersion }.drop(1).collect { current() } }
}
