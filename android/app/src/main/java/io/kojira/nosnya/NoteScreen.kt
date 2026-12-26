package io.kojira.nosnya

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.ZapTotal

/** What the thread screen shows, read together off the main thread. */
private data class Thread(
    val note: FeedRow?,
    val parent: FeedRow?,
    val replies: List<FeedRow>,
    val reactions: List<ReactionCount>,
    val zaps: ZapTotal?,
    val seenOn: List<String>,
)

/**
 * One note (iOS NoteView): its parent above, the note itself large, the replies
 * below and a reply box. Reactions / Yo / profile events show as an event card
 * and get no reply box.
 */
@Composable
fun NoteScreen(model: AppModel, id: String, onBack: () -> Unit) {
    val engine = model.engine
    val settings = model.settings
    var thread by remember(id) { mutableStateOf(Thread(null, null, emptyList(), emptyList(), null, emptyList())) }
    var waited by remember(id) { mutableStateOf(false) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var quoting by rememberSaveable(stateSaver = QuoteTarget.Saver) { mutableStateOf<QuoteTarget?>(null) }
    var showJson by rememberSaveable { mutableStateOf(false) }
    var focusSeq by remember { mutableStateOf(0) }
    val listState = rememberLazyListState()

    DisposableEffect(id) {
        engine.openThread(id)
        onDispose { engine.closeThread(id) }
    }
    OnCoreChange(model, id) {
        val t = model.read { e ->
            val parent = e.parentId(id)?.let { e.note(it) }
            Thread(e.note(id), parent, e.replies(id, 300u), e.noteReactions(id), e.noteZaps(id), e.seenOn(id))
        }
        if (t != thread) thread = t
    }
    LaunchedEffect(id) { delay(10_000); waited = true }
    // the parent arriving above would push the note down: keep the note at the top
    LaunchedEffect(thread.parent?.id) { if (thread.parent != null) listState.scrollToItem(1) }

    val foldPlace = rememberFoldPlace(listState) { post ->
        // the parent (if any), the note, the "replies" line, then the replies
        val before = if (thread.parent != null) 1 else 0
        val reply = thread.replies.indexOfFirst { it.id == post }
        if (thread.parent?.id == post) 0 else if (reply >= 0) before + 2 + reply else -1
    }

    val note = thread.note
    val eventLike = note != null && isEventLike(note)
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.post), onBack) { NoteMenu(note, id) { showJson = true } }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding()) {
            LazyColumn(Modifier.weight(1f).keyboardTapDismiss(), state = listState) {
                thread.parent?.let { p ->
                    item(key = "parent:" + p.id, contentType = "compact") {
                        MutedFold(p.muted, inset = 16.dp) { CompositionLocalProvider(LocalFoldPlace provides foldPlace) { CompactNote(p, settings) } }
                        Box(Modifier.padding(start = 34.dp).width(2.dp).height(14.dp).background(MaterialTheme.colorScheme.outlineVariant))
                    }
                }
                item(key = "main", contentType = "main") {
                    when {
                        note != null && eventLike -> EventCard(model, note, thread.seenOn) { showJson = true }
                        note != null -> MainNote(note, thread.reactions, thread.zaps, thread.seenOn, settings, onReply = { focusSeq++ }, onQuote = {
                            quoting = QuoteTarget(null, note.id, note.author, note.content)
                        })
                        waited -> LoadingNote(stringResource(R.string.event_not_found), Modifier.padding(40.dp))
                        else -> LoadingNote(stringResource(R.string.loading), Modifier.padding(40.dp))
                    }
                    HorizontalDivider(thickness = 0.5.dp)
                }
                if (thread.replies.isNotEmpty()) {
                    item(key = "replies", contentType = "header") {
                        Text(
                            stringResource(R.string.replies_count, thread.replies.size), Modifier.padding(start = 16.dp, top = 10.dp),
                            style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                items(thread.replies, key = { it.id }, contentType = { "compact" }) { r ->
                    CompositionLocalProvider(LocalFoldPlace provides foldPlace) { CompactNote(r, settings) }
                    HorizontalDivider(Modifier.padding(start = 60.dp), thickness = 0.5.dp)
                }
            }
            if (!eventLike) {
                Composer(
                    model, stringResource(R.string.reply_to_name, note?.author ?: ""), replyLine = null, onCancelReply = {}, error = error,
                    loggedOutHint = stringResource(R.string.reply_needs_key), focusKey = focusSeq,
                    mentionContext = { listOfNotNull(note?.pubkey) },
                ) { text, warning, protected ->
                    runCatching {
                        val channel = if (note?.kind == 42u) engine.channelOf(id) else null
                        if (channel != null) engine.postMessage(channel, text, id, warning, protected) else engine.postNote(text, id, warning, protected)
                    }.onSuccess { error = null }.onFailure { error = coreMessage(it) }.isSuccess
                }
            }
        }
    }
    quoting?.let { QuoteSheet(model, it) { quoting = null } }
    if (showJson) EventJsonSheet(model, id) { showJson = false }
}

/** Not a text post: reactions, Yo, profiles, and anything that is not kind 1 / 42 / 1068 / 30023 (iOS isEventLike). */
fun isEventLike(n: FeedRow): Boolean = n.isYo || !(n.kind == 1u || n.kind == 42u || n.kind == 1068u || n.kind == 30023u)

/** ⋮ in the top bar: copy the text / the note id, view the JSON. */
@Composable
private fun NoteMenu(note: FeedRow?, id: String, showJson: () -> Unit) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    val share = stringResource(R.string.share)
    val noteUri = "nostr:" + (runCatching { uniffi.nosnya_core.noteBech32(id) }.getOrNull() ?: id)
    IconButton(onClick = { open = true }) { Icon(Ph.DotsThreeCircle, stringResource(R.string.more)) }
    DropdownMenu(open, { open = false }) {
        if (note != null) DropdownMenuItem({ Text(stringResource(R.string.copy_content)) }, { open = false; copyText(context, note.content) })
        DropdownMenuItem({ Text(stringResource(R.string.copy_note_id)) }, { open = false; copyText(context, noteUri) })
        DropdownMenuItem({ Text(share) }, {
            open = false
            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, noteUri), share))
        })
        DropdownMenuItem({ Text(stringResource(R.string.view_json)) }, { open = false; showJson() })
    }
}

/** Parent / replies, compact; tap opens that note (iOS NoteView.compact). */
@Composable
private fun CompactNote(r: FeedRow, settings: Settings) {
    val actions = LocalRichTextActions.current
    Column(Modifier.fillMaxWidth().clickable { actions.openNote(r.id) }.padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        NoteLayout(r.pubkey, r.author, r.picture, r.createdAt, r.protected, null, settings, avatar = 36.dp) {
            ContentWarningCover(r.id, r.contentWarning, settings) {
                RichContent(r.segments, settings.bodySize - 1, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, depth = 1, settings = settings, foldId = r.id)
            }
            ReactionRow(r.reactions, r.id, r.pubkey)
        }
    }
}
