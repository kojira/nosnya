package io.kojira.nosnya

import android.content.Intent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Bookmarked
import uniffi.nosnya_core.Conversation
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.ZapTotal

/** What the opened post shows, read together off the main thread. */
private data class Opened(
    val note: FeedRow?,
    val reactions: List<ReactionCount>,
    val zaps: ZapTotal?,
    val seenOn: List<String>,
    val bookmarked: Bookmarked,
)

/** Conversations are opened, read and closed here, in that order, also after the screen is gone: a long one takes a while. */
private val conversations = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))

/**
 * One note (iOS NoteView): the posts it answers above, the note itself large, all
 * replies below and a reply box. Reactions / Yo / profile events show as an event card
 * and get no reply box. `channel`, `opening`: see [PostRoute.Note].
 */
@Composable
fun NoteScreen(model: AppModel, id: String, channel: String?, opening: Int, onBack: () -> Unit) {
    val engine = model.engine
    val settings = model.settings
    var opened by remember(id) { mutableStateOf(Opened(null, emptyList(), null, emptyList(), Bookmarked.NO)) }
    // null until it was read once: the opened post and the posts above come together
    var talk by remember(id) { mutableStateOf<Conversation?>(null) }
    var waited by remember(id) { mutableStateOf(false) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var quoting by rememberSaveable(stateSaver = QuoteTarget.Saver) { mutableStateOf<QuoteTarget?>(null) }
    var showJson by rememberSaveable { mutableStateOf(false) }
    val openSong = rememberSongSheet(model)
    val openEmoji: (List<CustomEmoji>) -> Unit = remember(id) { { model.emojiScreens.showLarge(it, id) } }
    var focusSeq by remember { mutableStateOf(0) }
    // a post of the conversation answered instead of the opened one
    var other by rememberSaveable(id, stateSaver = NoteRef.Saver) { mutableStateOf<NoteRef?>(null) }
    var sheetOpen by rememberSaveable(id) { mutableStateOf(false) }
    val replyId = other?.id ?: id
    val draft = rememberPostDraft(model, replyId, onError = { error = it }) { p ->
        // a channel message is answered in its channel: the core decides
        runCatching { engine.replyToEvent(replyId, p.text, p.warning, p.protected, p.recipients) }
            .onSuccess { error = null; other = null; sheetOpen = false }.onFailure { error = coreMessage(it) }.isSuccess
    }
    fun answer(post: NoteRef?) {
        if (post?.id != other?.id) error = null
        other = post
    }
    fun chooseRecipients(r: FeedRow) {
        if (model.npub == null) {
            model.askToStart()
            return
        }
        answer(r.noteRef().takeIf { it.id != id })
        sheetOpen = true
    }

    DisposableEffect(id) {
        conversations.launch { engine.openConversation(id) }
        onDispose { conversations.launch { engine.closeConversation(id) } }
    }
    val talkVersion = remember(id) { arrayOf("") }
    OnCoreChange(model, id) {
        val o = model.read { e -> Opened(e.note(id), e.noteReactions(id), e.noteZaps(id), e.seenOn(id), e.bookmarked(id)) }
        if (o != opened) opened = o
        val read = withContext(conversations.coroutineContext.minusKey(Job)) {
            val version = engine.conversationVersion(id)
            // empty: closed meanwhile
            if (version.isEmpty() || version == talkVersion[0]) null else version to engine.conversation(id)
        }
        if (read != null) {
            talkVersion[0] = read.first
            if (read.second != talk) talk = read.second
        }
    }
    LaunchedEffect(id) { delay(10_000); waited = true }

    val note = opened.note
    val eventLike = note != null && isEventLike(note)
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.post), onBack) { NoteMenu(note, id) { showJson = true } }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding()) {
            talk?.let {
                CompositionLocalProvider(LocalOpenSong provides openSong) {
                    ThreadList(it, id, opening, settings, ::chooseRecipients, Modifier.weight(1f).keyboardTapDismiss()) {
                        CompositionLocalProvider(LocalOpenEmoji provides openEmoji) { when {
                            note != null && eventLike -> EventCard(model, note, opened.seenOn, opened.bookmarked) { showJson = true }
                            note != null -> MainNote(note, statusOf(it.status, it.statusSegments, it.statusSong, note.pubkey), opened.reactions, opened.zaps, opened.seenOn, opened.bookmarked, settings, onReply = { answer(null); focusSeq++ }, onChooseRecipients = { chooseRecipients(note) }, onQuote = {
                                quoting = QuoteTarget(channel, note.id, note.author, note.content)
                            })
                            waited -> LoadingNote(stringResource(R.string.event_not_found), Modifier.padding(40.dp))
                            else -> LoadingNote(stringResource(R.string.loading), Modifier.padding(40.dp))
                        } }
                        HorizontalDivider(thickness = 0.5.dp)
                    }
                }
            } ?: Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                // (stays so for an id that is none)
                LoadingNote(stringResource(if (waited) R.string.event_not_found else R.string.loading))
            }
            if (!eventLike || other != null) {
                Composer(
                    model, draft, stringResource(R.string.reply_to_name, other?.author ?: note?.author ?: ""), replyLine = other?.let { "${it.author}: ${it.text}" },
                    onCancelReply = { answer(null) }, error = error,
                    loggedOutHint = stringResource(R.string.reply_needs_key), focusKey = focusSeq,
                    mentionContext = { listOfNotNull(other?.pubkey ?: note?.pubkey) },
                    onChooseRecipients = { sheetOpen = true }, covered = sheetOpen,
                )
            }
        }
    }
    val answered = other ?: note?.noteRef()
    if (sheetOpen && answered != null && model.npub != null) {
        ComposeSheet(model, draft, answered, error, onCancelReply = if (other == null) null else ({ answer(null) }), onDismiss = { sheetOpen = false })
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
