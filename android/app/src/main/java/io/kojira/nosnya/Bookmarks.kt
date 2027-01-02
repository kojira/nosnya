package io.kojira.nosnya

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlin.concurrent.thread
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Bookmark
import uniffi.nosnya_core.BookmarkState
import uniffi.nosnya_core.Bookmarks
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Segment

// Bookmarking a post (NIP-51 kind 10003, public), or taking the bookmark off (iOS Bookmarks.swift).

/** The first time, asks at the app root (see [BookmarkConfirmHost]). */
private fun bookmarkPost(context: Context, model: AppModel, id: String, on: Boolean) {
    if (on && !model.settings.toldBookmarksArePublic) model.bookmarkTarget = id
    else saveBookmark(context, model, on) { it.beginBookmark(id, on) }
}

/**
 * The tap counts at once, in order; saving waits for the relays and maybe a remote signer.
 * In a thread of its own: every tap waits in one, and shared ones could run out.
 */
private fun saveBookmark(context: Context, model: AppModel, on: Boolean, begin: (Engine) -> ULong) {
    val app = context.applicationContext
    val engine = model.engine
    fun say(text: String, length: Int = Toast.LENGTH_SHORT) = Toast.makeText(app, text, length).show()
    val ticket = runCatching { begin(engine) }.getOrElse { say(bookmarkMessage(context, coreMessage(it)), Toast.LENGTH_LONG); return }
    if (engine.signerKind() == "remote") say(context.getString(R.string.awaiting_approval))
    thread(name = "bookmark") {
        val failure = runCatching { engine.finishBookmark(ticket) }.exceptionOrNull()
        MainScope().launch {
            if (failure == null) say(context.getString(if (on) R.string.bookmarked_done else R.string.unbookmarked_done))
            else say(bookmarkMessage(context, coreMessage(failure)), Toast.LENGTH_LONG)
        }
    }
}

/** The core's messages about bookmarks, in the app's language. Short, "not saved" first: a toast is cut after two lines. */
private fun bookmarkMessage(context: Context, raw: String): String = when (raw) {
    "今のブックマークをリレーで確かめられませんでした。変更は保存していません。もう一度試してください" -> context.getString(R.string.bookmark_err_not_read)
    "保存している間に、別の端末でブックマークが変わりました。もう一度試してください" -> context.getString(R.string.bookmark_err_changed)
    "ブックマークの一覧が大きすぎて保存できません" -> context.getString(R.string.bookmark_err_too_big)
    "アカウントが変わったため、ブックマークを保存していません" -> context.getString(R.string.bookmark_err_switched)
    "ブックマークを受け取ったリレーを確認できませんでした。もう一度試してください" -> context.getString(R.string.bookmark_err_not_accepted)
    "この投稿はブックマークできません" -> context.getString(R.string.bookmark_err_impossible)
    else -> raw
}

/** Bookmark / remove bookmark in the menu of a post or message. */
@Composable
fun BookmarkMenuItem(id: String, close: () -> Unit) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    if (!model.engine.canBookmark(id)) return
    val on = model.engine.isBookmarked(id)
    DropdownMenuItem(
        { Text(stringResource(if (on) R.string.bookmark_remove else R.string.bookmark)) },
        { close(); bookmarkPost(context, model, id, !on) },
        leadingIcon = { Icon(if (on) Ph.BookmarkSimpleFill else Ph.BookmarkSimple, null) },
    )
}

/** "Bookmarks are public", before the first one. Presented from the root for `model.bookmarkTarget`. */
@Composable
fun BookmarkConfirmHost(model: AppModel) {
    val id = model.bookmarkTarget ?: return
    val context = LocalContext.current
    val close = { model.bookmarkTarget = null }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.bookmark_ask)) },
        text = { Text(stringResource(R.string.bookmarks_public)) },
        confirmButton = {
            TextButton(onClick = {
                close()
                model.settings.toldBookmarksArePublic = true
                bookmarkPost(context, model, id, true)
            }) { Text(stringResource(R.string.bookmark_confirm)) }
        },
        dismissButton = { TextButton(onClick = close) { Text(stringResource(R.string.cancel)) } },
    )
}

/** Next to the time of the opened post. */
@Composable
fun BookmarkMark(shown: Boolean) {
    if (shown) Icon(Ph.BookmarkSimpleFill, stringResource(R.string.bookmarked_post), Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
}

private const val PAGE = 100u

/** What the list shows, kept while a post is open over it. */
class BookmarksVisit {
    var list by mutableStateOf<Bookmarks?>(null)
    var limit by mutableStateOf(PAGE)
    /** the limit `list` was read with */
    var loaded by mutableStateOf(0u)
    var version = ""
    val scroll = LazyListState()
}

/** My bookmarks, newest first (iOS BookmarksView). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BookmarksScreen(model: AppModel, visit: BookmarksVisit, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val editable = model.engine.canEditBookmarks()
    var refreshing by remember { mutableStateOf(false) }
    LaunchedEffect(visit, visit.limit) {
        val limit = visit.limit
        model.read { it.openBookmarks(limit, false) }
    }
    LaunchedEffect(refreshing) {
        if (!refreshing) return@LaunchedEffect
        val limit = visit.limit
        model.read { it.openBookmarks(limit, true) }
        delay(800)
        refreshing = false
    }
    OnCoreChange(model, visit, visit.limit) {
        val limit = visit.limit
        val seen = visit.version
        val read = model.read { e -> "$limit:${e.bookmarksVersion()}".takeIf { it != seen }?.let { it to e.bookmarks(limit) } }
        if (read != null) {
            visit.version = read.first
            if (read.second != visit.list) visit.list = read.second
            visit.loaded = limit
        }
    }
    val list = visit.list
    val posts = remember(list) { list?.items.orEmpty().mapNotNull { b -> (b.row?.id ?: b.address?.id)?.let { b.key to it } }.toMap() }
    ShowsPosts { visit.scroll.layoutInfo.visibleItemsInfo.mapNotNull { posts[it.key] } }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.bookmarks), onBack) }) { inner ->
        PullToRefreshBox(refreshing, { refreshing = true }, Modifier.fillMaxSize().padding(inner)) {
            LazyColumn(Modifier.fillMaxSize(), visit.scroll) {
                item {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Note(Ph.Globe, stringResource(R.string.bookmarks_public))
                        if (list?.hasPrivate == true) Note(Ph.Lock, stringResource(R.string.bookmarks_private))
                    }
                }
                items(list?.items.orEmpty(), key = { it.key }) { b ->
                    BookmarkRow(model, b, editable, stack)
                    HorizontalDivider()
                }
                if (list == null || list.more || list.items.isEmpty() && list.loading) {
                    item {
                        // once for each read: the next rows are asked for when the end is reached
                        LaunchedEffect(visit.loaded) { if (list?.more == true && visit.limit == visit.loaded) visit.limit += PAGE }
                        Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) }
                    }
                } else if (list.items.isEmpty()) {
                    item { Footnote(stringResource(R.string.bookmarks_empty)) }
                }
            }
        }
    }
}

@Composable
private fun BookmarkRow(model: AppModel, b: Bookmark, editable: Boolean, stack: NavStack<PostRoute>) {
    val row = b.row
    val address = b.address
    when {
        row != null -> {
            val open = { stack.push(PostRoute.Note(row.id)) }
            var quoting by rememberSaveable(stateSaver = QuoteTarget.Saver) { mutableStateOf<QuoteTarget?>(null) }
            Row(Modifier.clickable(onClick = open).padding(vertical = 8.dp), verticalAlignment = Alignment.Bottom) {
                Box(Modifier.weight(1f)) {
                    FeedRowView(row, model.settings, { open() }, { open() }, { quoting = QuoteTarget(null, it.id, it.author, it.text) })
                }
                // the others have "…", which means this very post
                if (editable && row.kind != 1u && row.kind != 1068u) RemoveButton(model, b)
            }
            quoting?.let { QuoteSheet(model, it) { quoting = null } }
        }
        address != null -> Row(Modifier.padding(start = 12.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { AddrCard(Segment.Addr(address.kind, address.pubkey, address.identifier, emptyList()), model.settings) }
            if (editable) RemoveButton(model, b)
        }
        else -> Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                when (b.state) {
                    BookmarkState.SEARCHING -> Note(Ph.MagnifyingGlass, stringResource(R.string.loading))
                    BookmarkState.DELETED -> Note(Ph.Trash, stringResource(R.string.bookmark_deleted))
                    BookmarkState.HIDDEN -> Note(Ph.EyeSlash, stringResource(R.string.bookmark_muted))
                    BookmarkState.OTHER -> Note(Ph.Question, stringResource(R.string.bookmark_other, b.label))
                    else -> Note(Ph.Question, stringResource(R.string.bookmark_missing))
                }
            }
            if (editable) RemoveButton(model, b)
        }
    }
}

@Composable
private fun Note(icon: ImageVector, text: String) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(icon, null, Modifier.size(16.dp), tint = secondary)
        Text(text, style = MaterialTheme.typography.bodySmall, color = secondary, maxLines = 3)
    }
}

@Composable
private fun RemoveButton(model: AppModel, b: Bookmark) {
    val context = LocalContext.current
    IconButton(onClick = { saveBookmark(context, model, false) { it.beginRemoveBookmark(b.key) } }) {
        Icon(Ph.BookmarkSimpleFill, stringResource(R.string.bookmark_remove), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
