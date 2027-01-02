package io.kojira.nosnya

import android.view.WindowManager
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.EmojiChange
import uniffi.nosnya_core.EmojiDetails
import uniffi.nosnya_core.EmojiSet
import uniffi.nosnya_core.Engine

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

    /** Not while saving. */
    fun back() {
        val top = open.lastOrNull() ?: return
        if (!top.work.busy) open.remove(top)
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
        is EmojiScreen.Large -> {}
    }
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
    "セットの名前を入れてください" -> stringResource(R.string.emoji_err_set_name)
    "名前に使えるのは半角の英数字と _ だけです（64 文字まで）" -> stringResource(R.string.emoji_err_name)
    EMOJI_UNREADABLE -> stringResource(R.string.emoji_err_unreadable)
    EMOJI_TOO_LARGE -> stringResource(R.string.emoji_err_large)
    "使えるのは PNG・WebP・GIF・JPEG の画像です" -> stringResource(R.string.emoji_err_format)
    "動く画像が大きすぎます（1 MB、1024 px まで）" -> stringResource(R.string.emoji_err_moving_large)
    else -> nameTaken.find(raw)?.let { stringResource(R.string.emoji_err_taken, it.groupValues[1]) } ?: raw
}

const val EMOJI_UNREADABLE = "この画像は読めません"
const val EMOJI_TOO_LARGE = "画像が大きすぎます"
