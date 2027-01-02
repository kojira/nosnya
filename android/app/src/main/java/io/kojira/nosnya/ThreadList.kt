package io.kojira.nosnya

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import uniffi.nosnya_core.Conversation
import uniffi.nosnya_core.ConversationPost
import uniffi.nosnya_core.ConversationPostState
import uniffi.nosnya_core.FeedRow

/**
 * The conversation around an opened post (iOS ThreadList): the posts above it, the post
 * itself (`main`, the event `id`), a heading and the replies. The opened post is at the top when the
 * screen opens, and what is on screen stays put when posts arrive above it.
 * `opening`: the place is kept for this one (see [PostRoute.Note]).
 */
@Composable
fun ThreadList(talk: Conversation, id: String, opening: Int, settings: Settings, onChooseRecipients: (FeedRow) -> Unit, modifier: Modifier = Modifier, main: @Composable () -> Unit) {
    // named: the key made from the composition is another one after a rotation when posts were opened from posts
    val place = rememberSaveable(saver = ThreadPlace.Saver, key = "thread:$opening") { ThreadPlace() }
    val peek = with(LocalDensity.current) { PEEK.roundToPx() }
    val keys = remember(talk) { threadKeys(talk) }
    val foldPlace = rememberFoldPlace(place.list) { place.indexOf(it) }
    // before the new rows are laid out: the state still tells where the list was
    SideEffect { place.show(talk, keys, peek) }
    LaunchedEffect(place) { place.keep() }
    ShowsPosts { place.list.layoutInfo.visibleItemsInfo.mapNotNull { if (it.key == MAIN) id else (it.key as String).takeIf { key -> key !in NO_POSTS } } }
    CompositionLocalProvider(LocalFoldPlace provides foldPlace) {
        LazyColumn(modifier, state = place.list) {
            if (talk.moreAbove) item(key = MORE_ABOVE, contentType = "note") { Omitted(Modifier.padding(start = TEXT_START)) }
            itemsIndexed(talk.above, key = { _, p -> p.id }, contentType = { _, p -> p.state }) { i, p ->
                PostAbove(p, first = i == 0 && !talk.moreAbove, settings, onChooseRecipients)
            }
            item(key = MAIN, contentType = MAIN) { Column(Modifier.measured(place, MAIN)) { main() } }
            if (talk.replies.isNotEmpty()) {
                item(key = REPLIES, contentType = "header") {
                    Text(
                        stringResource(R.string.replies_count, talk.replies.size),
                        Modifier.measured(place, REPLIES).fillMaxWidth().padding(start = 16.dp, top = 10.dp).semantics { heading() },
                        style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            items(talk.replies, key = { it.id }, contentType = { "reply" }) { Reply(it, settings, onChooseRecipients, Modifier.measured(place, it.id)) }
            if (talk.moreReplies) item(key = MORE_REPLIES, contentType = "note") { Omitted(Modifier.measured(place, MORE_REPLIES).padding(start = 16.dp)) }
            // room below a short conversation, so the opened post can be at the top
            item(key = ROOM, contentType = ROOM) {
                Spacer(Modifier.layout { screen, constraints ->
                    val placed = screen.measure(constraints)
                    layout(placed.width, place.room(placed.height, peek)) {}
                }.fillParentMaxHeight())
            }
        }
    }
}

private const val MORE_ABOVE = "more_above"
private const val MAIN = "main"
private const val REPLIES = "replies"
private const val MORE_REPLIES = "more_replies"
private const val ROOM = "room"
private val NO_POSTS = setOf(MORE_ABOVE, REPLIES, MORE_REPLIES, ROOM)

/** how much of the post above shows over the opened one */
private val PEEK = 44.dp

/** where the text of a post starts, right of its icon */
private val TEXT_START = 62.dp
private val ICON = 36.dp

/** replies are set in up to this many levels */
private const val LEVELS = 3
private val STEP = 14.dp

/** The keys of the list, in order. */
private fun threadKeys(talk: Conversation): List<String> = buildList {
    if (talk.moreAbove) add(MORE_ABOVE)
    talk.above.mapTo(this) { it.id }
    add(MAIN)
    if (talk.replies.isNotEmpty()) add(REPLIES)
    talk.replies.mapTo(this) { it.id }
    if (talk.moreReplies) add(MORE_REPLIES)
    add(ROOM)
}

/**
 * Where the list is. Until it is scrolled the opened post is held at the top; after
 * that the first row on screen stays where it is, also when coming back to the screen.
 */
private class ThreadPlace(private var holding: Boolean = true, private var left: Pair<String, Int>? = null) {
    val list = LazyListState()
    private var talk: Conversation? = null
    private var keys: List<String> = emptyList()
    private var target = 0
    private val heights = mutableStateMapOf<String, Int>()

    fun indexOf(key: String): Int = keys.indexOf(key)

    fun show(next: Conversation, nextKeys: List<String>, peek: Int) {
        val before = talk
        if (before === next) return
        talk = next
        keys = nextKeys
        val main = indexOf(MAIN)
        target = if (main > 0) peek else 0
        if (list.isScrollInProgress) holding = false
        if (holding) {
            list.requestScrollToItem(main, -target)
            return
        }
        if (before == null) {
            val index = left?.let { indexOf(it.first) } ?: -1
            if (index >= 0) list.requestScrollToItem(index, -left!!.second) else list.requestScrollToItem(main, -target)
            return
        }
        // LazyColumn keeps the first row by itself, if it is still nearby and as high as before
        val visible = list.layoutInfo.visibleItemsInfo
        val first = visible.firstOrNull() ?: return
        val index = indexOf(first.key as String)
        val states = { c: Conversation -> c.above.associate { it.id to it.state } }
        val (was, now) = states(before) to states(next)
        val stays = { key: Any -> key in nextKeys && was[key] == now[key] }
        if (index >= 0 && abs(index - first.index) <= NEARBY && (list.isScrollInProgress || stays(first.key))) return
        val anchor = visible.firstOrNull { stays(it.key) } ?: return
        list.requestScrollToItem(indexOf(anchor.key as String), -anchor.offset)
    }

    /** Holds the opened post at the top while rows above it change their height, until anything scrolls the list. */
    suspend fun keep() {
        if (!holding) return
        snapshotFlow { list.isScrollInProgress to list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == MAIN } }.collect { (scrolling, main) ->
            if (scrolling) holding = false
            if (holding && main != null && main.offset != target) list.requestScrollToItem(main.index, -target)
        }
    }

    fun measured(key: String, height: Int) {
        if (heights[key] != height) heights[key] = height
    }

    /** What is missing to fill the screen from the opened post on (rows are laid out from the top: those above are known). */
    fun room(screen: Int, peek: Int): Int {
        val main = indexOf(MAIN)
        var left = screen - if (main > 0) peek else 0
        for (i in main until keys.size - 1) {
            left -= heights[keys[i]] ?: return 0
            if (left <= 0) return 0
        }
        return left
    }

    companion object {
        /** LazyColumn finds a moved row by itself up to here */
        private const val NEARBY = 100

        val Saver = Saver<ThreadPlace, List<Any>>(
            save = { p ->
                val first = p.list.layoutInfo.visibleItemsInfo.firstOrNull()?.let { it.key as String to it.offset } ?: p.left
                listOfNotNull(p.holding, first?.first, first?.second)
            },
            restore = { s -> ThreadPlace(s[0] as Boolean, if (s.size == 3) s[1] as String to s[2] as Int else null) },
        )
    }
}

/** Tells `place` the height, for the opened post and everything under it. */
private fun Modifier.measured(place: ThreadPlace, key: String): Modifier = layout { row, constraints ->
    val placed = row.measure(constraints)
    place.measured(key, placed.height)
    layout(placed.width, placed.height) { placed.place(0, 0) }
}

/** A post above the opened one, joined to the next by a line through the icons. */
@Composable
private fun PostAbove(post: ConversationPost, first: Boolean, settings: Settings, onChooseRecipients: (FeedRow) -> Unit) {
    val line = MaterialTheme.colorScheme.outlineVariant
    Column(
        Modifier.fillMaxWidth().drawBehind {
            val top = if (first) 28.dp.toPx() else 0f
            drawRect(line, Offset(33.dp.toPx(), top), Size(2.dp.toPx(), size.height - top))
        },
    ) {
        val row = post.row
        if (row != null) {
            CompactNote(row, null, settings) { onChooseRecipients(row) }
        } else if (post.state == ConversationPostState.MUTED) {
            MutedLine(TEXT_START)
        } else {
            Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(start = TEXT_START, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                if (post.state == ConversationPostState.LOADING) {
                    val loading = stringResource(R.string.loading)
                    CircularProgressIndicator(Modifier.size(18.dp).semantics { contentDescription = loading }, strokeWidth = 2.dp)
                } else {
                    Text(stringResource(R.string.post_not_found), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** A reply, set in by its level; past the last level it says whom it answers. */
@Composable
private fun Reply(post: ConversationPost, settings: Settings, onChooseRecipients: (FeedRow) -> Unit, modifier: Modifier) {
    val row = post.row
    val level = post.depth.toInt().coerceIn(1, LEVELS) - 1
    val inset: Dp = STEP * level
    val line = MaterialTheme.colorScheme.outlineVariant
    Column(
        modifier.fillMaxWidth().drawBehind {
            if (level > 0) drawRect(line, Offset((inset + 6.dp).toPx(), 0f), Size(2.dp.toPx(), size.height))
        }.padding(start = inset),
    ) {
        if (row != null) CompactNote(row, post.parentAuthor.takeIf { post.depth.toInt() > LEVELS }, settings) { onChooseRecipients(row) } else MutedLine(16.dp)
        HorizontalDivider(Modifier.padding(start = 60.dp), thickness = 0.5.dp)
    }
}

/** A muted post between posts that are shown: says that one is missing, not whose or what. */
@Composable
private fun MutedLine(start: Dp) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().heightIn(min = 32.dp).padding(start = start, end = 16.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Ph.EyeSlash, null, Modifier.size(16.dp), tint = secondary)
        Text(stringResource(R.string.muted), style = MaterialTheme.typography.bodySmall, color = secondary)
    }
}

/** A post around the opened one; tap opens it, a long press offers to choose whom a reply notifies (iOS ThreadRow.compact). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun CompactNote(r: FeedRow, answers: String?, settings: Settings, onChooseRecipients: () -> Unit) {
    val actions = LocalRichTextActions.current
    val ground: Color = MaterialTheme.colorScheme.background
    val choose = stringResource(R.string.choose_recipients)
    var menu by remember { mutableStateOf(false) }
    Box {
    Column(
        Modifier.fillMaxWidth().combinedClickable(onLongClick = { menu = true }) { actions.openNote(r.id) }
            .semantics { customActions = listOf(CustomAccessibilityAction(choose) { onChooseRecipients(); true }) }
            // the line does not show through the icon
            .drawBehind { drawCircle(ground, ICON.toPx() / 2, Offset(34.dp.toPx(), 10.dp.toPx() + ICON.toPx() / 2)) }
            .padding(horizontal = 4.dp, vertical = 10.dp),
    ) {
        NoteLayout(r.pubkey, r.author, r.picture, r.createdAt, r.protected, null, settings, avatar = ICON, status = statusOf(r.status, r.statusSegments, r.statusSong, r.pubkey)) {
            answers?.let {
                val description = stringResource(R.string.reply_to_name, it)
                Text(
                    "@$it", Modifier.semantics { contentDescription = description }, fontSize = 12.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            ContentWarningCover(r.id, r.contentWarning, settings) {
                RichContent(r.segments, settings.bodySize - 1, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, depth = 1, settings = settings, foldId = r.id)
            }
            ReactionRow(r.reactions, r.id, r.pubkey)
        }
    }
    DropdownMenu(menu, { menu = false }) {
        DropdownMenuItem({ Text(choose) }, { menu = false; onChooseRecipients() }, leadingIcon = { Icon(Ph.Users, null) })
    }
    }
}

/** The conversation goes on here, past what is shown at once. */
@Composable
private fun Omitted(modifier: Modifier) {
    Text(
        stringResource(R.string.conversation_omitted), modifier.fillMaxWidth().padding(top = 12.dp, end = 16.dp, bottom = 12.dp),
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
