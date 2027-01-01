package io.kojira.nosnya

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.net.Uri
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
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.NowPlayingSong
import uniffi.nosnya_core.nowPlayingCoverAt
import uniffi.nosnya_core.nowPlayingInsertion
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

        /** The picture the app hands over, else the one at an address it names; null when there is none. Blocks. */
        fun cover(context: Context): ByteArray? {
            PICTURES.firstNotNullOfOrNull(data::getBitmap)?.let { picture ->
                val png = ByteArrayOutputStream()
                if (runCatching { picture.compress(Bitmap.CompressFormat.PNG, 100, png) }.getOrDefault(false)) return png.toByteArray()
            }
            return addresses.firstNotNullOfOrNull { at ->
                val uri = Uri.parse(at)
                when (uri.scheme) {
                    "https" -> nowPlayingCoverAt(at)
                    // what another app names must not be a file of ours
                    "content" -> if (uri.authority.orEmpty().substringAfterLast('@').startsWith(context.packageName)) null else read(context, uri)
                    else -> null
                }
            }
        }

        private fun read(context: Context, uri: Uri): ByteArray? = runCatching {
            val bytes = ByteArrayOutputStream()
            val whole = context.contentResolver.openInputStream(uri)?.use { PastedImages.copy(it, bytes, MAX_COVER) { false } }
            bytes.toByteArray().takeIf { whole == true }
        }.getOrNull()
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

        private val PICTURES = listOf(MediaMetadata.METADATA_KEY_ALBUM_ART, MediaMetadata.METADATA_KEY_ART)
        private val ADDRESSES = listOf(MediaMetadata.METADATA_KEY_ALBUM_ART_URI, MediaMetadata.METADATA_KEY_ART_URI, MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI)
        private const val MAX_COVER = 5L * 1024 * 1024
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

/** With the song's text at the cursor; a selection stays and the text goes after it. */
fun TextFieldValue.withSong(piece: String): TextFieldValue {
    val at = selection.max
    val put = nowPlayingInsertion(piece, text.substring(0, at), text.substring(at))
    return TextFieldValue(text.substring(0, at) + put + text.substring(at), TextRange(at + put.length))
}

/**
 * ♪: puts the song being listened to into the post being written (iOS NowPlayingButton).
 * The music apps are asked only when it is tapped. `onSong` gets the text for the cursor;
 * the cover goes into the tray like a picked photo, if the user wants it.
 */
@Composable
fun NowPlayingButton(model: AppModel, tray: AttachmentTray, text: String, modifier: Modifier = Modifier, onSong: (String) -> Unit) {
    val settings = model.settings
    if (!settings.nowPlayingButton || !model.canPost) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val format = nowPlayingFormat(settings)
    val insert by rememberUpdatedState(onSong)
    var reading by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<NowPlaying?>(null) }
    // a post emptied meanwhile gets no picture
    LaunchedEffect(text.isBlank()) { if (text.isBlank()) tray.forgetCover() }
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
                        insert(nowPlayingText(format, found.song))
                        if (settings.nowPlayingCover && tray.canAdd) tray.findCover(model, context.applicationContext) { found.cover(context.applicationContext) }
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
