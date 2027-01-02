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
import androidx.compose.material3.DropdownMenu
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlin.concurrent.thread
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Bookmark
import uniffi.nosnya_core.BookmarkState
import uniffi.nosnya_core.Bookmarked
import uniffi.nosnya_core.Bookmarks
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.PrivateBookmarks
import uniffi.nosnya_core.Segment

// Bookmarking a post (NIP-51 kind 10003, public or private), or taking the bookmark off (iOS Bookmarks.swift).

/** The first time, asks at the app root (see [BookmarkConfirmHost]). */
private fun bookmarkPost(context: Context, model: AppModel, id: String, to: Bookmarked) {
    if (to == Bookmarked.PUBLIC && !model.settings.toldBookmarksArePublic) model.bookmarkTarget = id
    else {
        val done = when (to) {
            Bookmarked.NO -> R.string.unbookmarked_done
            Bookmarked.PUBLIC -> R.string.bookmarked_done
            Bookmarked.PRIVATE -> R.string.bookmarked_private_done
        }
        saveBookmark(context, model, done) { it.beginBookmark(id, to) }
    }
}

private fun moveBookmark(context: Context, model: AppModel, key: String, private: Boolean) =
    saveBookmark(context, model, if (private) R.string.bookmark_now_private else R.string.bookmark_now_public) { it.beginMoveBookmark(key, private) }

/**
 * The tap counts at once, in order; saving waits for the relays and maybe a remote signer.
 * In a thread of its own: every tap waits in one, and shared ones could run out.
 */
private fun saveBookmark(context: Context, model: AppModel, done: Int, begin: (Engine) -> ULong) {
    val app = context.applicationContext
    val engine = model.engine
    fun say(text: String, length: Int = Toast.LENGTH_SHORT) = Toast.makeText(app, text, length).show()
    val ticket = runCatching { begin(engine) }.getOrElse { say(bookmarkMessage(context, coreMessage(it)), Toast.LENGTH_LONG); return }
    if (engine.signerKind() == "remote") say(context.getString(R.string.awaiting_approval))
    thread(name = "bookmark") {
        val failure = runCatching { engine.finishBookmark(ticket) }.exceptionOrNull()
        MainScope().launch {
            if (failure == null) say(context.getString(done), if (done == R.string.bookmark_now_private) Toast.LENGTH_LONG else Toast.LENGTH_SHORT)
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
    "非公開のブックマークを読めないため、変更は保存していません。もう一度試してください" -> context.getString(R.string.bookmark_err_private_unread)
    "公開のブックマークだけ外しました。非公開のブックマークは読めないため、確かめられません" -> context.getString(R.string.bookmark_err_only_public)
    "非公開のブックマークを暗号化できませんでした。変更は保存していません" -> context.getString(R.string.bookmark_err_not_encrypted)
    else -> raw
}

/** Bookmark (public or private) / remove bookmark in the menu of a post or message. */
@Composable
fun BookmarkMenuItem(id: String, close: () -> Unit) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    if (!model.engine.canBookmark(id)) return
    @Composable
    fun item(text: Int, icon: ImageVector, to: Bookmarked) =
        DropdownMenuItem({ Text(stringResource(text)) }, { close(); bookmarkPost(context, model, id, to) }, leadingIcon = { Icon(icon, null) })
    if (model.engine.bookmarked(id) == Bookmarked.NO) {
        item(R.string.bookmark, Ph.BookmarkSimple, Bookmarked.PUBLIC)
        item(R.string.bookmark_private, Ph.Lock, Bookmarked.PRIVATE)
    } else {
        item(R.string.bookmark_remove, Ph.BookmarkSimpleFill, Bookmarked.NO)
    }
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
                bookmarkPost(context, model, id, Bookmarked.PUBLIC)
            }) { Text(stringResource(R.string.bookmark_confirm)) }
        },
        dismissButton = { TextButton(onClick = close) { Text(stringResource(R.string.cancel)) } },
    )
}

/** Next to the time of the opened post. */
@Composable
fun BookmarkMark(state: Bookmarked) {
    if (state == Bookmarked.NO) return
    val private = state == Bookmarked.PRIVATE
    val primary = MaterialTheme.colorScheme.primary
    Row(verticalAlignment = Alignment.CenterVertically) {
        Icon(Ph.BookmarkSimpleFill, stringResource(if (private) R.string.bookmarked_private_post else R.string.bookmarked_post), Modifier.size(14.dp), tint = primary)
        if (private) Icon(Ph.Lock, null, Modifier.size(12.dp), tint = primary)
    }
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

/** My bookmarks: private ones, then public ones, each newest first (iOS BookmarksView). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BookmarksScreen(model: AppModel, visit: BookmarksVisit, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val editable = model.engine.canEditBookmarks()
    val context = LocalContext.current
    var refreshing by remember { mutableStateOf(false) }
    // the private one to be made public, waiting for "everybody can see it"
    var publishing by remember(visit) { mutableStateOf<String?>(null) }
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
    publishing?.let { key ->
        AlertDialog(
            onDismissRequest = { publishing = null },
            title = { Text(stringResource(R.string.bookmark_publish_ask)) },
            text = { Text(stringResource(R.string.bookmark_publish_note)) },
            confirmButton = {
                TextButton(onClick = { publishing = null; moveBookmark(context, model, key, false) }) { Text(stringResource(R.string.bookmark_publish)) }
            },
            dismissButton = { TextButton(onClick = { publishing = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.bookmarks), onBack) }) { inner ->
        PullToRefreshBox(refreshing, { refreshing = true }, Modifier.fillMaxSize().padding(inner)) {
            LazyColumn(Modifier.fillMaxSize(), visit.scroll) {
                item {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Note(Ph.Globe, stringResource(R.string.bookmarks_who_sees))
                        if (list != null) PrivateNote(model, list)
                    }
                }
                items(list?.items.orEmpty(), key = { it.key }) { b ->
                    BookmarkRow(model, b, editable, stack) { publishing = b.key }
                    HorizontalDivider()
                }
                if (list == null || list.more || list.items.isEmpty() && list.loading) {
                    item {
                        // once for each read: the next rows are asked for when the end is reached
                        LaunchedEffect(visit.loaded) { if (list?.more == true && visit.limit == visit.loaded) visit.limit += PAGE }
                        Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) }
                    }
                } else if (list.items.isEmpty() && list.private == PrivateBookmarks.LISTED) {
                    item { Footnote(stringResource(R.string.bookmarks_empty)) }
                }
            }
        }
    }
}

/** Only when private ones are missing from the list. */
@Composable
private fun PrivateNote(model: AppModel, list: Bookmarks) {
    when (list.private) {
        PrivateBookmarks.LISTED -> {}
        PrivateBookmarks.READING -> Note(Ph.Lock, stringResource(R.string.bookmarks_private_reading))
        PrivateBookmarks.NO_KEY -> Note(Ph.Lock, stringResource(R.string.bookmarks_private_no_key))
        // while loading, they may be about to be read
        PrivateBookmarks.UNREAD -> if (!list.loading) {
            Box(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button) { thread(name = "bookmark") { model.engine.readPrivateBookmarks() } }, contentAlignment = Alignment.CenterStart) {
                Note(Ph.Lock, stringResource(R.string.bookmarks_private_unread))
            }
        }
    }
}

@Composable
private fun BookmarkRow(model: AppModel, b: Bookmark, editable: Boolean, stack: NavStack<PostRoute>, publish: () -> Unit) {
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
                if (editable) RowMenu(model, b, publish)
            }
            quoting?.let { QuoteSheet(model, it) { quoting = null } }
        }
        address != null -> Row(Modifier.padding(start = 12.dp, top = 8.dp, end = if (editable) 0.dp else 12.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { AddrCard(Segment.Addr(address.kind, address.pubkey, address.identifier, emptyList()), model.settings) }
            if (editable) RowMenu(model, b, publish)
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
            if (editable) RowMenu(model, b, publish)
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

/** Says whether it is private, and changes that. */
@Composable
private fun RowMenu(model: AppModel, b: Bookmark, publish: () -> Unit) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }) {
            Icon(if (b.private) Ph.Lock else Ph.BookmarkSimple, stringResource(if (b.private) R.string.bookmark_is_private else R.string.bookmark_is_public), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(open, { open = false }) {
            if (b.private) DropdownMenuItem({ Text(stringResource(R.string.bookmark_publish)) }, { open = false; publish() }, leadingIcon = { Icon(Ph.Globe, null) })
            else DropdownMenuItem({ Text(stringResource(R.string.bookmark_make_private)) }, { open = false; moveBookmark(context, model, b.key, true) }, leadingIcon = { Icon(Ph.Lock, null) })
            DropdownMenuItem(
                { Text(stringResource(R.string.bookmark_remove)) },
                { open = false; saveBookmark(context, model, R.string.unbookmarked_done) { it.beginRemoveBookmark(b.key) } },
                leadingIcon = { Icon(Ph.BookmarkSimpleFill, null) },
            )
        }
    }
}
