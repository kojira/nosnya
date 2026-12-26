package io.kojira.nosnya

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalViewConfiguration
import kotlin.math.abs

/**
 * While the keyboard is up, a tap on a list only puts the keyboard away: the row under
 * the finger (open, react, link, profile) does not see that tap. With the keyboard down
 * nothing is taken, and drags always go on to the list (iOS KeyboardTapDismiss).
 */
@Composable
fun Modifier.keyboardTapDismiss(): Modifier {
    val focus = LocalFocusManager.current
    val imeShown = rememberUpdatedState(WindowInsets.ime.getBottom(LocalDensity.current) > 0)
    val slop = LocalViewConfiguration.current.touchSlop
    return pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            if (!imeShown.value) return@awaitEachGesture
            // a tap: up without moving past the slop; consume it before the rows see it
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change = event.changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
                val moved = change.position - down.position
                if (abs(moved.x) > slop || abs(moved.y) > slop) return@awaitEachGesture
                if (!change.pressed) {
                    change.consume()
                    focus.clearFocus()
                    return@awaitEachGesture
                }
            }
        }
    }
}
