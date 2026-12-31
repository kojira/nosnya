package io.kojira.nosnya

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import uniffi.nosnya_core.FeedRow

/**
 * The timeline around the time of `post`, opened from its screen. Outlives the
 * screen: covered by another post and uncovered again, it is as it was left.
 */
class MomentTimeline(private val model: AppModel, private val post: FeedRow) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var account = model.npub
    var window by mutableStateOf(open(firstFeed()))
        private set
    /** the row at the start of the list and its scroll offset when the screen went away */
    private var place: Pair<Any, Int>? = null

    /** the timeline its author is in (`post.mine` is of the account it was opened with) */
    private fun firstFeed(): String =
        if (model.npub != null && (post.pubkey == model.engine.myPubkey() || model.engine.profile(post.pubkey).followedByMe)) "home" else "global"

    private fun open(feed: String) = FeedWindow(model.engine, feed, scope, around = post)

    /** The other timeline, around the same post. */
    fun show(feed: String) {
        if (feed == window.feed) return
        place = null
        window = open(feed)
    }

    /** Logged in, out or as someone else while this was open. */
    fun checkAccount() {
        if (account == model.npub) return
        account = model.npub
        place = null
        window = open(firstFeed())
    }

    fun listState(): LazyListState {
        val (key, offset) = place ?: return LazyListState()
        return LazyListState(maxOf(0, window.rows.asReversed().indexOfFirst { it.id == key }), offset)
    }

    fun leave(state: LazyListState) {
        val first = state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == state.firstVisibleItemIndex } ?: return
        place = first.key to state.firstVisibleItemScrollOffset
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MomentScreen(model: AppModel, moment: MomentTimeline, onBack: () -> Unit) {
    LaunchedEffect(model.npub) { moment.checkAccount() }
    val window = moment.window
    val listState = remember(window) { moment.listState() }
    DisposableEffect(window) { onDispose { if (moment.window === window) moment.leave(listState) } }
    Scaffold(contentWindowInsets = WindowInsets(0), topBar = {
        CenterAlignedTopAppBar(
            title = {
                if (model.npub == null) Text(stringResource(R.string.feed_global), style = MaterialTheme.typography.titleMedium)
                else FeedSwitch(window.feed) { moment.show(it) }
            },
            navigationIcon = { IconButton(onClick = onBack) { Icon(Ph.CaretLeft, stringResource(R.string.back)) } },
        )
    }) { inner ->
        Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) {
            FeedScreen(model, window.feed, composer = false, listState = listState, around = window)
        }
    }
}
