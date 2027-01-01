package io.kojira.nosnya

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import android.provider.Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS
import android.provider.Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS
import android.provider.Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME
import android.service.notification.NotificationListenerService
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.NowPlayingSong
import uniffi.nosnya_core.PostCover
import uniffi.nosnya_core.SongSource
import uniffi.nosnya_core.nowPlayingCoverEnd
import uniffi.nosnya_core.nowPlayingInsertion
import uniffi.nosnya_core.nowPlayingPostCover
import uniffi.nosnya_core.nowPlayingText

/**
 * Android shows the songs of other apps only to an app with notification access, which
 * needs a listener service. Ours takes no notifications: the manifest turns every kind
 * off (Android 12 and later), and it disconnects as soon as the system connects it.
 */
class NowPlayingAccess : NotificationListenerService() {
    override fun onListenerConnected() = requestUnbind()

    companion object {
        private fun component(context: Context) = ComponentName(context, NowPlayingAccess::class.java)

        fun granted(context: Context): Boolean =
            context.getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(component(context))

        fun sessions(context: Context): List<MediaController> =
            context.getSystemService(MediaSessionManager::class.java).getActiveSessions(component(context))

        fun watch(context: Context, listener: MediaSessionManager.OnActiveSessionsChangedListener, on: Handler) =
            context.getSystemService(MediaSessionManager::class.java).addOnActiveSessionsChangedListener(listener, component(context), on)

        fun unwatch(context: Context, listener: MediaSessionManager.OnActiveSessionsChangedListener) =
            context.getSystemService(MediaSessionManager::class.java).removeOnActiveSessionsChangedListener(listener)

        /** Our own page of the notification access settings, or the list of apps. */
        fun openSettings(context: Context) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val ours = Intent(ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                    .putExtra(EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, component(context).flattenToString())
                if (runCatching { context.startActivity(ours) }.isSuccess) return
            }
            runCatching { context.startActivity(Intent(ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }
    }
}

/** What the ♪ button found (iOS NowPlaying). */
sealed interface NowPlaying {
    class Song(val song: NowPlayingSong, private val data: MediaMetadata) : NowPlaying {
        /** The addresses of the cover the app names, of any kind. */
        val addresses: List<String> get() = ADDRESSES.mapNotNull { data.getString(it)?.takeIf(String::isNotBlank) }.distinct()

        /** Of the addresses, the one to put into a post; null when none would show as a picture. Nobody is asked. */
        val postCover: String? get() = (nowPlayingPostCover(SongSource.Pictures(addresses), song) as? PostCover.Found)?.url
    }

    data object NoAccess : NowPlaying
    data object NothingPlaying : NowPlaying
    /** something plays, but its app does not say what */
    data object Unreadable : NowPlaying

    companion object {
        /** Asks the music apps once: what plays now, else what is paused. */
        fun read(context: Context): NowPlaying {
            if (!NowPlayingAccess.granted(context)) return NoAccess
            val sessions = try {
                NowPlayingAccess.sessions(context).filter { it.packageName != context.packageName }
            } catch (_: SecurityException) {
                return NoAccess
            }
            val playing = sessions.filter { it.playbackState?.state in PLAYING }
            playing.firstNotNullOfOrNull(::song)?.let { return it }
            if (playing.isNotEmpty()) return Unreadable
            return sessions.filter { it.playbackState?.state == PlaybackState.STATE_PAUSED }.firstNotNullOfOrNull(::song) ?: NothingPlaying
        }

        /** The song that plays now (not: paused) and its player. */
        fun playing(sessions: List<MediaController>): Pair<Song, MediaController>? =
            sessions.filter { it.playbackState?.state in PLAYING }.firstNotNullOfOrNull { player -> song(player)?.let { it to player } }

        private val ADDRESSES = listOf(MediaMetadata.METADATA_KEY_ALBUM_ART_URI, MediaMetadata.METADATA_KEY_ART_URI, MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI)
        private val PLAYING = setOf(PlaybackState.STATE_PLAYING, PlaybackState.STATE_BUFFERING)

        private fun song(from: MediaController): Song? {
            val data = from.metadata ?: return null
            fun text(vararg keys: String) = keys.firstNotNullOfOrNull { k -> data.getText(k)?.toString()?.takeIf { it.isNotBlank() } } ?: ""
            val title = text(MediaMetadata.METADATA_KEY_TITLE, MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
            if (title.isEmpty()) return null
            val song = NowPlayingSong(title, text(MediaMetadata.METADATA_KEY_ARTIST, MediaMetadata.METADATA_KEY_ALBUM_ARTIST), text(MediaMetadata.METADATA_KEY_ALBUM))
            return Song(song, data)
        }
    }
}

/** The user's format, or the first one in the display language. */
@Composable
fun nowPlayingFormat(settings: Settings): String = settings.nowPlayingFormat.ifBlank { stringResource(R.string.now_playing_format) }

/** What ♪ puts into a post: the song's text and, if wanted and known, the address of its cover. */
class SongInPost(val text: String, val cover: String?)

/** With the song's text at the cursor (after a selection) and the address of its cover at the end. */
fun TextFieldValue.withSong(song: SongInPost): TextFieldValue {
    val at = selection.max
    val put = nowPlayingInsertion(song.text, text.substring(0, at), text.substring(at))
    val all = text.substring(0, at) + put + text.substring(at)
    val end = song.cover?.let { nowPlayingCoverEnd(all, song.text, it) }.orEmpty()
    return TextFieldValue(all + end, TextRange(at + put.length))
}

/**
 * ♪: puts the song being listened to into the post being written (iOS NowPlayingButton).
 * The music apps are asked only when it is tapped. The cover is the address the music app
 * names, known at once (iOS has to ask Apple); the picture itself is never uploaded.
 */
@Composable
fun NowPlayingButton(model: AppModel, tray: AttachmentTray, text: String, modifier: Modifier = Modifier, onSong: (SongInPost) -> Unit) {
    val settings = model.settings
    if (!settings.nowPlayingButton || !model.canPost) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val format = nowPlayingFormat(settings)
    val insert by rememberUpdatedState(onSong)
    var reading by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<NowPlaying?>(null) }
    LaunchedEffect(text.isBlank()) { if (text.isBlank()) tray.forgetCoverMissing() }
    IconButton(
        onClick = {
            reading = true
            scope.launch {
                val found = try { withContext(Dispatchers.IO) { NowPlaying.read(context) } } finally { reading = false }
                when {
                    found !is NowPlaying.Song -> problem = found
                    // the post went on its way meanwhile
                    tray.sending -> {}
                    else -> {
                        val cover = if (settings.nowPlayingCover) found.postCover else null
                        insert(SongInPost(nowPlayingText(format, found.song), cover))
                        if (settings.nowPlayingCover && cover == null) tray.tellCoverMissing() else tray.forgetCoverMissing()
                    }
                }
            }
        },
        enabled = !tray.sending && !reading, modifier = modifier.size(34.dp, 38.dp),
    ) { Icon(Ph.MusicNote, stringResource(R.string.now_playing_insert), Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant) }
    problem?.let { NowPlayingProblem(it) { problem = null } }
}

/** Why there is no song, and what to do about it; for missing access, what it is for. */
@Composable
fun NowPlayingProblem(problem: NowPlaying, close: () -> Unit) {
    val context = LocalContext.current
    val (title, text) = when (problem) {
        NowPlaying.NoAccess -> R.string.now_playing_access to R.string.now_playing_access_text
        NowPlaying.Unreadable -> R.string.now_playing_unreadable to R.string.now_playing_unreadable_text
        else -> R.string.now_playing_nothing to R.string.now_playing_nothing_text
    }
    val asks = problem == NowPlaying.NoAccess
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(title)) },
        text = { Text(stringResource(text)) },
        confirmButton = {
            if (asks) TextButton(onClick = { close(); NowPlayingAccess.openSettings(context) }) { Text(stringResource(R.string.now_playing_open_settings)) }
            else TextButton(onClick = close) { Text(stringResource(R.string.close)) }
        },
        dismissButton = if (asks) ({ TextButton(onClick = close) { Text(stringResource(R.string.cancel)) } }) else null,
    )
}
