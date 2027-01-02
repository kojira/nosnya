package io.kojira.nosnya

import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex

/** Rows of a long list moved by their handle. A row changes places only with rows of the same content type. */
class RowDrag(private val list: LazyListState) {
    var key by mutableStateOf<Any?>(null)
        private set

    /** how far the row is drawn from its place */
    var offset by mutableFloatStateOf(0f)
        private set

    fun start(row: Any) {
        offset = 0f
        key = row
    }

    fun drag(dy: Float) {
        offset += dy
    }

    fun end() {
        key = null
        offset = 0f
    }

    /** Once a frame, when the last move is laid out. */
    fun step(move: (from: Any, to: Any) -> Unit) {
        val info = list.layoutInfo
        val me = info.visibleItemsInfo.find { it.key == key } ?: return
        val top = me.offset + offset
        val middle = top + me.size / 2f
        val to = info.visibleItemsInfo.find { it.key != me.key && it.contentType == me.contentType && middle >= it.offset && middle < it.offset + it.size }
        if (to != null) {
            // where the row is laid out next
            val next = if (to.index < me.index) to.offset else to.offset + to.size - me.size
            // the list would follow its first row to the new place
            if (minOf(me.index, to.index) <= list.firstVisibleItemIndex) list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
            move(me.key, to.key)
            offset += me.offset - next
            return
        }
        // at an edge the list goes on
        val over = minOf(0f, top - info.viewportStartOffset) + maxOf(0f, top + me.size - info.viewportEndOffset)
        if (over != 0f) offset += list.dispatchRawDelta(over.coerceIn(-me.size / 3f, me.size / 3f))
    }
}

@Composable
fun rememberRowDrag(list: LazyListState, move: (from: Any, to: Any) -> Unit): RowDrag {
    val drag = remember(list) { RowDrag(list) }
    val current by rememberUpdatedState(move)
    LaunchedEffect(drag, drag.key) { while (drag.key != null) withFrameNanos { drag.step(current) } }
    return drag
}

/** On the row that is moved. */
fun Modifier.draggedBy(drag: RowDrag, key: Any): Modifier =
    if (drag.key == key) zIndex(1f).graphicsLayer { translationY = drag.offset; shadowElevation = 6.dp.toPx() } else this

/** `move`: one place up (-1) or down (1), for TalkBack. */
@Composable
fun DragHandle(drag: RowDrag, key: Any, enabled: Boolean, move: (Int) -> Unit) {
    val label = stringResource(R.string.reorder)
    val up = stringResource(R.string.move_up)
    val down = stringResource(R.string.move_down)
    val gesture = if (!enabled) Modifier else Modifier.pointerInput(drag, key) {
        detectVerticalDragGestures(onDragStart = { drag.start(key) }, onDragEnd = drag::end, onDragCancel = drag::end) { change, dy -> change.consume(); drag.drag(dy) }
    }
    Box(
        Modifier.size(48.dp).then(gesture).semantics {
            contentDescription = label
            if (enabled) customActions = listOf(CustomAccessibilityAction(up) { move(-1); true }, CustomAccessibilityAction(down) { move(1); true })
        },
        contentAlignment = Alignment.Center,
    ) { Icon(Ph.DotsSixVertical, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
}

/** The list with `from` in the place of `to`. */
fun <T> List<T>.moved(from: Int, to: Int): List<T> = if (from !in indices || to !in indices) this else toMutableList().apply { add(to, removeAt(from)) }
