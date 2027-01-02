package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconToggleButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import coil3.size.Precision
import coil3.size.Scale
import kotlinx.coroutines.flow.drop
import uniffi.nosnya_core.MediaPost

/**
 * Only the pictures and videos of a feed, in squares (iOS MediaListView). Tap opens them
 * full screen, a long press the post. `header` scrolls with them (profile).
 */
@Composable
fun MediaList(model: AppModel, feed: String, tabTag: Int = -1, header: (@Composable () -> Unit)? = null) {
    val list = remember(feed, model.npub) { MediaLists.list(feed, model) }
    val actions = LocalRichTextActions.current
    val grid = list.grid
    var opened by remember(list) { mutableStateOf<MediaPost?>(null) }
    DisposableEffect(list) {
        model.openFeed(feed)
        list.appear()
        onDispose {
            list.disappear()
            model.closeFeed(feed)
        }
    }
    OnCoreChange(model, list) { list.coreChanged() }
    OnAppReturn { list.askAgain() }
    OnRelaysReplaced(model) { list.askAgain() }
    LaunchedEffect(list) { snapshotFlow { model.tabReselect }.drop(1).collect { if (it.first == tabTag) list.goToTop() } }
    val underHeader = with(LocalDensity.current) { 60.dp.roundToPx() }
    LaunchedEffect(list) {
        snapshotFlow { list.toTop }.drop(1).collect { if (header == null || list.posts.isEmpty()) grid.scrollToItem(0) else grid.scrollToItem(1, -underHeader) }
    }
    // what comes in above the last one on screen has to wait
    LaunchedEffect(list) {
        snapshotFlow {
            val full = grid.canScrollForward || grid.canScrollBackward
            if (full) grid.layoutInfo.visibleItemsInfo.lastOrNull { it.contentType == SQUARE }?.key as? String else null
        }.collect { list.lookingAt(it) }
    }
    fun nearEnd(): Boolean {
        val shown = grid.layoutInfo.visibleItemsInfo
        return (shown.lastOrNull()?.index ?: 0) + shown.size * 3 / 2 >= grid.layoutInfo.totalItemsCount
    }
    LaunchedEffect(list) {
        snapshotFlow { list.status == MediaStatus.IDLE && list.posts.isNotEmpty() && nearEnd() }.collect { if (it) list.loadMore() }
    }
    val byHand = remember(list) {
        object : NestedScrollConnection {
            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                // stopped for now: another pull goes on
                if (nearEnd() && list.status != MediaStatus.IDLE) list.loadMore()
                return Velocity.Zero
            }
        }
    }
    val shown = rememberUpdatedState(list.posts)
    Box(Modifier.fillMaxSize()) {
        LazyVerticalGrid(
            SquareColumns, Modifier.fillMaxSize().nestedScroll(byHand), state = grid,
            horizontalArrangement = Arrangement.spacedBy(GAP), verticalArrangement = Arrangement.spacedBy(GAP),
        ) {
            if (header != null) item(key = "header", span = { GridItemSpan(maxLineSpan) }, contentType = "header") { header() }
            items(list.posts.size, key = { shown.value.getOrNull(it)?.id ?: it }, contentType = { SQUARE }) { i ->
                val post = shown.value.getOrNull(i) ?: return@items
                val covered = post.contentWarning != null && !model.settings.showContentWarnings && post.id !in RevealedWarnings.ids
                MediaSquare(post, covered, onOpen = { if (covered) RevealedWarnings.ids.add(post.id) else opened = post }, onPost = { actions.openNote(post.id) })
            }
            item(key = "end", span = { GridItemSpan(maxLineSpan) }, contentType = "end") {
                // while nothing is there yet, the header can stay where it was among the posts
                val waiting = list.posts.isEmpty() && (list.status == MediaStatus.IDLE || list.status == MediaStatus.LOADING)
                val room = when {
                    waiting && header != null -> LocalConfiguration.current.screenHeightDp.dp
                    list.posts.isEmpty() -> 220.dp
                    else -> 90.dp
                }
                MediaListEnd(list, room)
            }
        }
        if (list.newer > 0) {
            Button(onClick = list::showNewer, Modifier.align(Alignment.TopCenter).padding(top = 6.dp)) {
                Icon(Ph.ArrowUp, null, Modifier.padding(end = 6.dp).size(16.dp))
                Text(stringResource(R.string.new_media))
            }
        }
    }
    opened?.let { post ->
        ImageGallery(post.files.map { MediaItem(it.url, it.video) }, 0, onClose = { opened = null }, onOpenPost = { opened = null; actions.openNote(post.id) })
    }
}

private const val SQUARE = "square"
private val GAP = 2.dp

/** Three columns, more when each stays 150 dp wide. */
private object SquareColumns : GridCells {
    override fun Density.calculateCrossAxisCellSizes(availableSize: Int, spacing: Int): List<Int> {
        val n = maxOf(3, availableSize / 150.dp.roundToPx())
        val room = availableSize - spacing * (n - 1)
        return List(n) { room / n + if (it < room % n) 1 else 0 }
    }
}

/** sharp enough for a third of the screen */
private const val SQUARE_PX = 360

/** One post: its first picture or the first frame of its video, nothing else. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MediaSquare(post: MediaPost, covered: Boolean, onOpen: () -> Unit, onPost: () -> Unit) {
    val file = post.files.first()
    val context = LocalContext.current
    var state by remember(file) { mutableStateOf<AsyncImagePainter.State>(AsyncImagePainter.State.Empty) }
    val request = remember(file) {
        ImageRequest.Builder(context).data(if (file.video) VideoFrame(file.url) else file.url)
            .size(SQUARE_PX).scale(Scale.FILL).precision(Precision.INEXACT).still(true).impatient().build()
    }
    // a video without a first frame has its own mark
    val failed = state is AsyncImagePainter.State.Error && !file.video
    val label = stringResource(if (file.video) R.string.video_by else R.string.photo_by, post.author)
    val about = listOfNotNull(
        if (covered) stringResource(R.string.cw_post) else if (failed) stringResource(R.string.could_not_load) else null,
        if (post.files.size > 1) stringResource(R.string.media_in_total, post.files.size.toString()) else null,
    ).joinToString(", ")
    Box(
        Modifier.aspectRatio(1f).clipToBounds().background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .combinedClickable(role = Role.Button, onLongClickLabel = stringResource(R.string.open_the_post), onLongClick = onPost, onClick = onOpen)
            .semantics { contentDescription = label; if (about.isNotEmpty()) stateDescription = about },
        contentAlignment = Alignment.Center,
    ) {
        AsyncImage(request, null, Modifier.fillMaxSize().concealed(covered), contentScale = ContentScale.Crop, onState = { state = it })
        when {
            covered -> Mark(Ph.EyeSlash, 28.dp)
            failed -> Icon(Ph.ImageBroken, null, Modifier.size(28.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            file.video -> Mark(Ph.PlayFill, 28.dp)
            state is AsyncImagePainter.State.Loading -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        }
        if (post.files.size > 1) Box(Modifier.align(Alignment.TopEnd).padding(5.dp)) { Mark(Ph.Copy, 18.dp) }
    }
}

/** White, and seen on a bright picture too. */
@Composable
private fun Mark(icon: ImageVector, size: Dp) {
    Icon(icon, null, Modifier.background(Color.Black.copy(alpha = 0.4f), MaterialTheme.shapes.small).padding(3.dp).size(size), tint = Color.White)
}

/** Below the squares: loading, stopped, the end, or why there is nothing. */
@Composable
private fun MediaListEnd(list: MediaListModel, room: Dp) {
    val loading = stringResource(R.string.loading)
    Box(Modifier.fillMaxWidth().heightIn(min = room).padding(horizontal = 16.dp, vertical = 24.dp), contentAlignment = Alignment.TopCenter) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            when (list.status) {
                MediaStatus.IDLE, MediaStatus.LOADING -> CircularProgressIndicator(Modifier.size(24.dp).semantics { contentDescription = loading }, strokeWidth = 2.5.dp)
                MediaStatus.END -> Said(if (list.posts.isEmpty()) R.string.no_media else R.string.media_end)
                MediaStatus.PAUSED -> { Said(R.string.media_paused); Again(R.string.media_look_further, list) }
                MediaStatus.NO_ANSWER -> { Said(R.string.media_no_answer); Again(R.string.try_again, list) }
                MediaStatus.OFFLINE -> { Said(R.string.stats_no_relay); Again(R.string.try_again, list) }
            }
        }
    }
}

@Composable
private fun Said(text: Int) {
    Text(stringResource(text), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
}

@Composable
private fun Again(text: Int, list: MediaListModel) {
    FilledTonalButton(onClick = list::loadMore) { Text(stringResource(text)) }
}

/**
 * The posts of a feed, or its media over them (iOS TimelineFeed): the posts stay where they
 * are behind the media once they were shown.
 */
@Composable
fun PostsOrMedia(media: Boolean, posts: @Composable () -> Unit, squares: @Composable () -> Unit) {
    var postsShown by remember { mutableStateOf(!media) }
    val uncovered = LocalUncovered.current
    val behind = rememberUpdatedState(media)
    val postsUncovered = remember(uncovered) { { uncovered() && !behind.value } }
    val focus = LocalFocusManager.current
    LaunchedEffect(media) { if (media) focus.clearFocus() else postsShown = true }
    Box(Modifier.fillMaxSize()) {
        if (postsShown || !media) {
            Box(if (media) Modifier.fillMaxSize().clearAndSetSemantics {} else Modifier.fillMaxSize()) {
                CompositionLocalProvider(LocalUncovered provides postsUncovered) { posts() }
            }
        }
        // an opaque Surface: touches do not reach the posts underneath
        if (media) Surface(Modifier.fillMaxSize()) { squares() }
    }
}

/** Switches a timeline between its posts and its media. */
@Composable
fun MediaOnlyButton(on: Boolean, onChange: (Boolean) -> Unit) {
    val colors = IconButtonDefaults.filledIconToggleButtonColors(
        containerColor = Color.Transparent, contentColor = MaterialTheme.colorScheme.primary,
        checkedContainerColor = MaterialTheme.colorScheme.primary, checkedContentColor = MaterialTheme.colorScheme.onPrimary,
    )
    FilledIconToggleButton(on, onChange, colors = colors) {
        Icon(Ph.Images, stringResource(R.string.media_only))
    }
}

/** Posts or media of a profile. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProfileMediaPicker(media: Boolean, onChange: (Boolean) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
        listOf(Triple(false, Ph.ListBullets, R.string.posts_list), Triple(true, Ph.Images, R.string.media)).forEachIndexed { i, (v, icon, label) ->
            SegmentedButton(media == v, { onChange(v) }, SegmentedButtonDefaults.itemShape(i, 2), icon = {}) { Icon(icon, stringResource(label), Modifier.size(20.dp)) }
        }
    }
}
