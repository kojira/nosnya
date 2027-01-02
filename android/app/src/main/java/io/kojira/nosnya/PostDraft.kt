package io.kojira.nosnya

import android.content.ContentResolver
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.TextFieldValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * What is being written on one screen: the text, the photos, the protection and whom a reply
 * notifies. The small text field and the big composer of the screen show the same one.
 */
class PostDraft(
    private val model: AppModel, private val scope: CoroutineScope, private val resolver: ContentResolver,
    val tray: AttachmentTray, val protection: ProtectedChoice, input: MutableState<TextFieldValue>, choice: MutableState<ReplyChoice>,
) {
    /** What goes out. `recipients`: of a reply, null for a new post. */
    class Outgoing(val text: String, val warning: String?, val protected: Boolean, val recipients: List<String>?)

    /** As the screen has them now: the post answered, and what sends. */
    internal class Screen(val replyId: String?, val labels: UploadLabels, val notHere: String, val onError: (String) -> Unit, val send: (Outgoing) -> Boolean)

    var input by input
    var choice by choice
    /** how many went out from here: a text field that goes away with the post it sent still reports its last text */
    var sent by mutableIntStateOf(0)
        private set
    internal lateinit var screen: Screen

    val isEmpty: Boolean get() = input.text.isBlank() && tray.items.isEmpty()
    val canSend: Boolean get() = !isEmpty && !tray.busy && !tray.hasFailed

    /**
     * Photos are uploaded first; the post goes out only with all of them, to the people shown
     * when it was sent, and not if the text or the post answered is another one by then.
     */
    fun submit(warning: String?) {
        if (isEmpty) return
        val submitted = input.text
        val replyId = screen.replyId
        val recipients = replyId?.let { choice.chosen(it) }
        if (replyId != null && recipients == null) {
            screen.onError(screen.notHere)
            return
        }
        scope.launch {
            tray.submit(model, resolver, screen.labels) {
                if (input.text == submitted && screen.replyId == replyId && screen.send(Outgoing(tray.compose(submitted), warning, protection.on, recipients))) clear()
            }
        }
    }

    /** It went out: the next one starts empty. */
    fun clear() {
        sent++
        input = TextFieldValue("")
        choice = choice.copy(picked = emptyMap())
        protection.reset()
        tray.clear()
    }
}

private val ChoiceSaver = listSaver<ReplyChoice, String?>({ it.saved() }) { ReplyChoice.restored(it) }

/**
 * The draft of a screen; it stays when the screen is rotated or made again. `replyId`: the post
 * answered; while it is null the people chosen last are kept. `send` returns true when the post went out.
 */
@Composable
fun rememberPostDraft(model: AppModel, replyId: String?, onError: (String) -> Unit, send: (PostDraft.Outgoing) -> Boolean): PostDraft {
    val input = rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val choice = rememberSaveable(stateSaver = ChoiceSaver) { mutableStateOf(ReplyChoice()) }
    val protection = rememberProtectedChoice(model.settings)
    val tray = rememberComposerTray(model)
    val scope = rememberCoroutineScope()
    val resolver = LocalContext.current.contentResolver
    val draft = remember(tray, protection, input, choice) { PostDraft(model, scope, resolver, tray, protection, input, choice) }
    val screen = PostDraft.Screen(replyId, uploadLabels(), stringResource(R.string.reply_target_not_here), onError, send)
    SideEffect { draft.screen = screen }
    val owner = model.npub
    // the post itself, or names and pictures, may arrive later
    OnCoreChange(model, draft, replyId, owner) {
        if (replyId == null) return@OnCoreChange
        // at once the first time: the big composer opens with the people in it
        val people = if (draft.choice.chosen(replyId) == null) model.engine.replyRecipients(replyId) else model.read { it.replyRecipients(replyId) }
        draft.choice = draft.choice.answering(replyId, owner, people)
    }
    return draft
}
