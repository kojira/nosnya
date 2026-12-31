package io.kojira.nosnya

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf

/** Whether the screen is not covered by another one: covered screens stay composed, see [PostStackHost]. */
val LocalUncovered = staticCompositionLocalOf<() -> Boolean> { { true } }

/**
 * This part of the screen shows the events `ids` returns, for [ShownPosts]. A lazy list
 * says it once for all its rows, from its layout: rows prepared for scrolling are composed
 * too. What a post embeds (quotes, songs) need not be named: the core finds those itself.
 */
@Composable
fun ShowsPosts(ids: () -> List<String>) {
    val shown = LocalAppModel.current.shownPosts
    val uncovered = LocalUncovered.current
    val current by rememberUpdatedState(ids)
    DisposableEffect(shown, uncovered) {
        val source = { if (uncovered()) current() else emptyList() }
        shown.add(source)
        onDispose { shown.remove(source) }
    }
}
