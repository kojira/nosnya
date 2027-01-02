package io.kojira.nosnya

import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.withTimeoutOrNull

/** Timeline tab: フォロー / グローバル (global only without a key) (iOS TimelineView). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TimelineTab(model: AppModel) {
    var feed by rememberSaveable { mutableStateOf("home") }
    val shown = if (model.npub == null) "global" else feed
    val listState = rememberLazyListState()
    val settings = model.settings
    val media = if (shown == "home") settings.mediaOnlyHome else settings.mediaOnlyGlobal
    // insets are handled by the root (tab bar) and the feed (keyboard)
    Scaffold(contentWindowInsets = WindowInsets(0), topBar = {
        CenterAlignedTopAppBar(title = {
            if (model.npub == null) {
                Text(stringResource(R.string.feed_global), style = MaterialTheme.typography.titleMedium)
            } else {
                FeedSwitch(feed) { feed = it }
            }
        }, navigationIcon = {
            IconButton(onClick = { model.timelineStack.push(PostRoute.Search()) }) { Icon(Ph.MagnifyingGlass, stringResource(R.string.search)) }
        }, actions = {
            MediaOnlyButton(media) { if (shown == "home") settings.mediaOnlyHome = it else settings.mediaOnlyGlobal = it }
            SignalButton(model)
        })
    }) { inner ->
        // the root already keeps clear of the tab bar
        Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) {
            key(shown) {
                PostsOrMedia(
                    media,
                    posts = { FeedScreen(model, shown, composer = true, tabTag = if (media) -1 else TAB_TIMELINE, listState = listState) },
                    squares = { MediaList(model, shown, TAB_TIMELINE) },
                )
            }
        }
    }
}

/** フォロー / グローバル in the title. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FeedSwitch(feed: String, onChange: (String) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.width(240.dp)) {
        val feeds = listOf("home" to R.string.feed_following, "global" to R.string.feed_global)
        feeds.forEachIndexed { i, (f, label) ->
            SegmentedButton(selected = feed == f, onClick = { onChange(f) }, shape = SegmentedButtonDefaults.itemShape(i, feeds.size)) { Text(stringResource(label)) }
        }
    }
}

/**
 * Long press on the timeline tab switches what re-tapping it does (latest ⇄ go back
 * in time), with a light haptic (iOS TimelineTabPress / toggleTravel). The touch that
 * long-pressed is consumed, so it does not also select the tab.
 */
fun Modifier.timelineTabPress(haptic: HapticFeedback, toggle: () -> Unit): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) { waitForUpOrCancellation(PointerEventPass.Initial) }
        if (up != null) return@awaitEachGesture
        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        toggle()
        // swallow the rest of this touch (the lift would select the tab)
        do {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            event.changes.forEach { it.consume() }
        } while (event.changes.any { it.pressed })
    }
}
