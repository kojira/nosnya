package io.kojira.nosnya

import android.content.Context
import android.net.Uri
import android.view.WindowManager
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.EmojiChange
import uniffi.nosnya_core.EmojiDetails
import uniffi.nosnya_core.EmojiList
import uniffi.nosnya_core.EmojiSet
import uniffi.nosnya_core.EmojiSetInfo
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.emojiChanges
import uniffi.nosnya_core.emojiPicture
import uniffi.nosnya_core.emojiSetChanges

/** Runs one save at a time, off the main thread. The core refuses it when the account is no longer the one it was meant for. */
class EmojiWork(private val model: AppModel) {
    private val scope = MainScope()
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)

    fun <T> run(save: (Engine) -> T, done: (T) -> Unit) {
        if (busy) return
        busy = true
        error = null
        scope.launch {
            val result = runCatching { model.read(save) }
            busy = false
            result.onSuccess(done).onFailure { error = coreMessage(it) }
            model.bump()
        }
    }
}

/** One screen about custom emoji; it holds what is being done there, so a rotation keeps it. */
sealed class EmojiScreen(protected val model: AppModel) {
    val work = EmojiWork(model)

    /** something typed or chosen here is not saved yet */
    open val changed: Boolean get() = false

    /** asks whether to throw that away */
    var leaving by mutableStateOf(false)

    class Large(model: AppModel, val emojis: List<CustomEmoji>, private val note: String?, val inSet: Boolean) : EmojiScreen(model) {
        var index by mutableIntStateOf(0)
            private set
        var details by mutableStateOf<EmojiDetails?>(null)
            private set
        val emoji get() = emojis[index]

        fun choose(i: Int) {
            if (i == index) return
            index = i
            details = null
            work.error = null
        }

        suspend fun readDetails() {
            val e = emoji
            val d = model.read { it.emojiDetails(e.shortcode, e.url, note) }
            if (e == emoji && d != details) details = d
        }

        fun add() {
            val me = model.engine.myPubkey() ?: return
            val e = emoji
            work.run({ it.editEmojiList(me, listOf(EmojiChange.Add(e.shortcode, e.url))) }) {}
        }
    }

    class SetView(model: AppModel, val address: String, private val relays: List<String>) : EmojiScreen(model) {
        var set by mutableStateOf<EmojiSet?>(null)
            private set

        /** the relays were asked */
        var waited by mutableStateOf(false)
            private set

        suspend fun read() {
            val now = model.read { it.emojiSet(address) }
            if (now != set) set = now
        }

        suspend fun refresh() {
            read()
            model.read { it.refreshEmojiSet(address, relays) }
            read()
            waited = true
        }

        /** Puts the set on our list or takes it off. The set itself stays as it is. */
        fun toggleUse() {
            val me = model.engine.myPubkey() ?: return
            val info = set?.info ?: return
            val change = if (info.used) EmojiChange.RemoveSet(info.address) else EmojiChange.AddSet(info.address)
            work.run({ it.editEmojiList(me, listOf(change)) }) {}
        }

        /** The set is gone for everyone; our list keeps naming it until it is taken off. */
        fun delete() {
            val info = set?.info ?: return
            work.run({ it.deleteEmojiSet(info.pubkey, info.address) }) {}
        }
    }

    /** Our emoji: those added one by one, and the sets we use. Changes wait here until they are saved together. */
    class Own(model: AppModel) : EmojiScreen(model) {
        /** as read when the first change was made here */
        var list by mutableStateOf<EmojiList?>(null)
            private set
        var emojis by mutableStateOf(emptyList<CustomEmoji>())
        var sets by mutableStateOf(emptyList<EmojiSetInfo>())
        var editing by mutableStateOf(false)
        override val changed: Boolean
            get() = list?.let { l -> emojis != l.emojis || sets.map { it.address } != l.sets.map { it.address } } ?: false

        suspend fun refresh() {
            read()
            model.read { it.refreshEmojiList() }
            read()
        }

        suspend fun read() {
            val now = model.read { it.emojiList() }
            // what was changed here stays as it is until saved or discarded
            if (!changed && !work.busy && now != null && now != list) show(now)
        }

        private fun show(now: EmojiList) {
            list = now
            emojis = now.emojis
            sets = now.sets
        }

        fun save() {
            val l = list ?: return
            val changes = emojiChanges(l.emojis, emojis) + emojiSetChanges(l.sets.map { it.address }, sets.map { it.address })
            work.run({ it.editEmojiList(l.pubkey, changes); it.emojiList() }) { now ->
                editing = false
                if (now != null) show(now)
            }
        }
    }

    /**
     * Makes one emoji: a picture, a name, then it goes onto our list or into a set of ours (`set`).
     * The picture is that of `drawing` when given; otherwise one is chosen here.
     */
    class Make(model: AppModel, context: Context, private val pubkey: String, private val set: String?, val drawing: Drawing? = null) : EmojiScreen(model) {
        private val resolver = context.applicationContext.contentResolver
        private val scope = MainScope()
        var name by mutableStateOf("")
            private set

        /** why the name cannot be used */
        var problem by mutableStateOf<String?>(null)
            private set

        /** the picture as it will be uploaded */
        var file by mutableStateOf<ByteArray?>(null)
            private set
        var reading by mutableStateOf(false)
            private set

        /** the paper of the drawing stays under it */
        var keepPaper by mutableStateOf(false)
            private set

        /** where pictures were uploaded; kept when saving fails, so that none is sent twice */
        private val uploaded = mutableListOf<Pair<ByteArray, String>>()
        // a drawing is not lost with this page
        override val changed get() = (if (drawing != null) keepPaper else file != null) || name.isNotEmpty()
        val ready get() = file != null && !reading && name.isNotEmpty() && problem == null

        fun rename(to: String) {
            name = to
            problem = if (to.isEmpty()) null else model.engine.emojiNameProblem(to, set)
        }

        init { takeDrawing() }

        fun keepPaper(keep: Boolean) {
            if (reading || work.busy) return
            keepPaper = keep
            takeDrawing()
        }

        private fun takeDrawing() {
            val d = drawing ?: return
            val paper = keepPaper
            take { emojiPicture(DrawRender.emoji(d, paper) ?: error(EMOJI_NOTHING_DRAWN)).data to "" }
        }

        fun take(uri: Uri, named: Boolean) = take { EmojiPictures.read(resolver, uri) to if (named) EmojiPictures.name(resolver, uri) else "" }

        /** Reads and prepares a picture; the one before stays when this one cannot be used. */
        private fun take(read: () -> Pair<ByteArray, String>) {
            if (reading || work.busy) return
            reading = true
            work.error = null
            scope.launch {
                val made = withContext(Dispatchers.IO) { runCatching(read) }
                reading = false
                made.onSuccess { (data, suggested) ->
                    file = data
                    if (name.isEmpty()) rename(suggested)
                }.onFailure { work.error = coreMessage(it) }
            }
        }

        fun save() {
            val data = file ?: return
            val url = uploaded.find { it.first.contentEquals(data) }?.second
            if (url == null) {
                val server = model.blossomServer
                return work.run({ it.uploadEmoji(pubkey, data, server) }) {
                    uploaded.add(data to it)
                    save()
                }
            }
            val add = listOf(EmojiChange.Add(name, url))
            work.run({ if (set != null) it.saveEmojiSet(pubkey, set, null, add) else it.editEmojiList(pubkey, add) }) { model.emojiScreens.close(this) }
        }
    }

    /** Makes a set and puts it on our list: two events, one after the other. */
    class MakeSet(model: AppModel, private val pubkey: String) : EmojiScreen(model) {
        var title by mutableStateOf("")

        /** made already, when only the list is left to do */
        var made by mutableStateOf<String?>(null)
            private set
        override val changed get() = made == null && title.isNotBlank()

        fun save() {
            val address = made
            if (address == null) {
                val name = title.trim()
                work.run({ it.saveEmojiSet(pubkey, null, name, emptyList()) }) {
                    made = it
                    save()
                }
            } else {
                work.run({ it.editEmojiList(pubkey, listOf(EmojiChange.AddSet(address))) }) { model.emojiScreens.close(this) }
            }
        }
    }

    /** Name, contents and order of a set we made. */
    class EditSet(model: AppModel, private val set: EmojiSet) : EmojiScreen(model) {
        var title by mutableStateOf(set.info.title)
        var emojis by mutableStateOf(set.emojis)

        /** choosing among the emoji we have */
        var choosing by mutableStateOf(false)
        override val changed get() = title.trim() != set.info.title || emojis != set.emojis

        /** Ours that can be added, as the set will have them. */
        suspend fun mine(): List<CustomEmoji> =
            model.read { it.myEmojis() }.map { CustomEmoji(it.shortcode, it.url, set.info.title) }.distinct()

        fun save() {
            val name = title.trim().takeIf { it != set.info.title }
            val changes = emojiChanges(set.emojis, emojis)
            work.run({ it.saveEmojiSet(set.info.pubkey, set.info.address, name, changes) }) { model.emojiScreens.close(this) }
        }
    }
}

/** The screens about custom emoji, one over another, opened from a post, the palette or the settings. */
class EmojiScreens(private val model: AppModel) {
    val open = mutableStateListOf<EmojiScreen>()

    fun showLarge(emojis: List<CustomEmoji>, note: String? = null, inSet: Boolean = false) {
        if (emojis.isNotEmpty()) open.add(EmojiScreen.Large(model, emojis, note, inSet))
    }

    fun openSet(address: String, relays: List<String> = emptyList()) {
        open.add(EmojiScreen.SetView(model, address, relays))
    }

    fun show(screen: EmojiScreen) {
        open.add(screen)
    }

    fun close(screen: EmojiScreen) {
        open.remove(screen)
    }

    /** Not while saving; asks before what was typed is lost. */
    fun back() {
        val top = open.lastOrNull() ?: return
        when {
            top.work.busy -> {}
            top is EmojiScreen.EditSet && top.choosing -> top.choosing = false
            top.changed -> top.leaving = true
            else -> close(top)
        }
    }
}

/** A window of its own: it also covers the sheets it is opened from. */
@Composable
fun EmojiScreensHost(model: AppModel) {
    val screens = model.emojiScreens
    if (screens.open.isEmpty()) return
    Dialog(screens::back, DialogProperties(dismissOnClickOutside = false, usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val view = LocalView.current
        val dark = LocalDarkTheme.current
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let {
                // these fill the screen: dimming would only show behind the system bars
                it.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                WindowCompat.getInsetsController(it, view).isAppearanceLightStatusBars = !dark
            }
        }
        // a large emoji lets through what it was opened from
        val page = screens.open.lastOrNull { it !is EmojiScreen.Large }
        if (page != null) key(page) { Surface(Modifier.fillMaxSize()) { EmojiPage(model, page) } }
        (screens.open.lastOrNull() as? EmojiScreen.Large)?.let { key(it) { LargeEmojiView(model, it) } }
    }
}

@Composable
private fun EmojiPage(model: AppModel, page: EmojiScreen) {
    when (page) {
        is EmojiScreen.SetView -> EmojiSetPage(model, page)
        is EmojiScreen.Own -> OwnEmojiPage(model, page)
        is EmojiScreen.Make -> EmojiMakerPage(model, page)
        is EmojiScreen.MakeSet -> EmojiSetMakerPage(model, page)
        is EmojiScreen.EditSet -> EmojiSetEditorPage(model, page)
        is EmojiScreen.Large -> {}
    }
    if (page.leaving) AlertDialog(
        onDismissRequest = { page.leaving = false },
        title = { Text(stringResource(R.string.badge_leave_ask)) },
        confirmButton = { TextButton(onClick = { page.leaving = false; model.emojiScreens.close(page) }) { Text(stringResource(R.string.discard_changes)) } },
        dismissButton = { TextButton(onClick = { page.leaving = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

/** What a save is waiting for, or why it failed. */
@Composable
fun EmojiWorkNotice(model: AppModel, work: EmojiWork) {
    if (work.busy && model.engine.signerKind() == "remote") LoadingNote(stringResource(R.string.awaiting_approval))
    work.error?.let {
        Text(emojiMessage(it), Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
}

private val nameTaken = Regex("^この名前の絵文字はもうあります（(.+)）$")

/** The core's messages about emoji, in the app's language. */
@Composable
fun emojiMessage(raw: String): String = when (raw) {
    "今の絵文字の一覧をリレーで確かめられませんでした。変更は保存していません。もう一度試してください" -> stringResource(R.string.emoji_err_not_read)
    "保存している間に、別の端末で絵文字が変わりました。もう一度保存してください" -> stringResource(R.string.emoji_err_changed)
    "絵文字が多すぎて保存できません。別のセットに分けてください" -> stringResource(R.string.emoji_err_too_big)
    "アカウントが切り替わったため、保存していません" -> stringResource(R.string.emoji_err_switched)
    "自分が作ったセットではありません" -> stringResource(R.string.emoji_err_not_mine)
    "このセットは見つからないか、もう消されています" -> stringResource(R.string.emoji_err_gone)
    "この絵文字は追加できません" -> stringResource(R.string.emoji_err_cannot_add)
    "セットの中にセットは入れられません" -> stringResource(R.string.emoji_err_nested)
    "セットの名前を入れてください" -> stringResource(R.string.emoji_err_set_name)
    "名前に使えるのは半角の英数字と _ だけです（64 文字まで）" -> stringResource(R.string.emoji_err_name)
    EMOJI_UNREADABLE -> stringResource(R.string.emoji_err_unreadable)
    EMOJI_NOTHING_DRAWN -> stringResource(R.string.emoji_err_nothing_drawn)
    EMOJI_TOO_LARGE -> stringResource(R.string.emoji_err_large)
    "使えるのは PNG・WebP・GIF・JPEG の画像です" -> stringResource(R.string.emoji_err_format)
    "動く画像が大きすぎます（1 MB、1024 px まで）" -> stringResource(R.string.emoji_err_moving_large)
    else -> nameTaken.find(raw)?.let { stringResource(R.string.emoji_err_taken, it.groupValues[1]) } ?: raw
}

const val EMOJI_UNREADABLE = "この画像は読めません"
const val EMOJI_NOTHING_DRAWN = "見えるものが描かれていません"
const val EMOJI_TOO_LARGE = "画像が大きすぎます"
