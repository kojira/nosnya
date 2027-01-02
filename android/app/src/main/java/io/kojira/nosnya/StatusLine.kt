package io.kojira.nosnya

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.Segment

/** What is next to the name of whoever wrote a post. `song`: the event of the song; null for a general status, which is no button. */
data class StatusOf(val text: String, val segments: List<Segment>, val song: String?, val pubkey: String)

fun statusOf(text: String?, segments: List<Segment>, song: String?, pubkey: String): StatusOf? = text?.let { StatusOf(it, segments, song, pubkey) }

/** Opens the sheet of a song next to a name (iOS openSong). */
val LocalOpenSong = staticCompositionLocalOf<(StatusOf) -> Unit> { {} }

/**
 * The one song sheet of a screen with posts, and what opens it (iOS songSheet): it stays
 * when the row it was opened from goes away.
 */
@Composable
fun rememberSongSheet(model: AppModel): (StatusOf) -> Unit {
    var opened by rememberSaveable(stateSaver = SongDetail.Saver) { mutableStateOf(null) }
    var pubkey by rememberSaveable { mutableStateOf("") }
    // muted already when it was opened: no reason to close it
    var muted by rememberSaveable { mutableStateOf(false) }
    opened?.let { detail ->
        // it keeps the song it was opened with, also when that ends or another one starts
        OnCoreChange(model, detail) { if (!muted && model.read { it.isSongMuted(pubkey, detail.song) }) opened = null }
        SongSheet(detail) { opened = null }
    }
    return remember(model) {
        { status ->
            status.song?.let { event ->
                val s = model.engine.songOfStatus(event, status.text)
                pubkey = status.pubkey
                muted = model.engine.isSongMuted(status.pubkey, s.song)
                opened = SongDetail(s.song, s.segments, s.page, s.cover)
            }
        }
    }
}

private const val SIZE = 11

/**
 * A song or a general status on the line of a name (iOS StatusLine). A song opens its sheet.
 * On the opened post, a tap on a status without a song shows its custom emoji large; with a song, a long press.
 * `nameSize`: font size (sp) of that name. `above`, `below`: how far the area to press reaches
 * over and under the line, never onto the text of the post.
 */
@Composable
fun StatusLine(status: StatusOf, modifier: Modifier = Modifier, lead: String = "", nameSize: Float = SIZE.toFloat(), above: Dp = 7.dp, below: Dp = 1.dp) {
    val line = @Composable { m: Modifier ->
        StatusText(status.text, status.segments, m, lead, LocalTextStyle.current.copy(fontSize = SIZE.sp), MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val openEmoji = LocalOpenEmoji.current
    val emojis = remember(status.segments) { customEmojis(status.segments) }
    val showEmoji = if (openEmoji == null || emojis.isEmpty()) null else ({ openEmoji(emojis) })
    if (status.song == null && showEmoji == null) return line(modifier)
    val openSong = LocalOpenSong.current
    val current by rememberUpdatedState(status)
    val open = { if (current.song != null) openSong(current) else showEmoji?.invoke() }
    val tap by rememberUpdatedState(open)
    val hold by rememberUpdatedState(showEmoji)
    val songLabel = stringResource(R.string.profile_song_open)
    val emojiLabel = stringResource(R.string.emoji_show_emoji_large)
    // what the name is higher than this text, on each side (rather too little)
    val rest = with(LocalDensity.current) { (maxOf(0f, nameSize - SIZE) * 0.6f).sp.toDp() }
    val area = PaddingValues(start = 3.dp, top = rest + above, end = 5.dp, bottom = rest + below)
    val views = LocalViewConfiguration.current
    CompositionLocalProvider(LocalViewConfiguration provides remember(views) { ExactTouch(views) }) {
        line(
            modifier.reachingOut(area)
                .pointerInput(showEmoji != null) { detectTapGestures(onLongPress = if (showEmoji == null) null else ({ hold?.invoke() })) { tap() } }
                .padding(area)
                // on the row, which reads its texts as one
                .semantics {
                    customActions = listOfNotNull(
                        if (status.song == null) null else CustomAccessibilityAction(songLabel) { openSong(current); true },
                        showEmoji?.let { show -> CustomAccessibilityAction(emojiLabel) { show(); true } },
                    )
                },
        )
    }
}

/** Compose takes touches up to 48 dp around something small: here they would be those on the post below. */
private class ExactTouch(views: ViewConfiguration) : ViewConfiguration by views {
    override val minimumTouchTargetSize: DpSize get() = DpSize.Zero
}

/** What follows is larger by `area`, over what is around it: the layout does not change. */
private fun Modifier.reachingOut(area: PaddingValues): Modifier = layout { inner, limits ->
    val start = area.calculateLeftPadding(layoutDirection).roundToPx()
    val top = area.calculateTopPadding().roundToPx()
    val across = start + area.calculateRightPadding(layoutDirection).roundToPx()
    val down = top + area.calculateBottomPadding().roundToPx()
    val placed = inner.measure(limits.offset(across, down))
    layout(maxOf(0, placed.width - across), maxOf(0, placed.height - down)) { placed.place(-start, -top) }
}
