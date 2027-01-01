package io.kojira.nosnya

import android.content.Context
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.SongSource

/**
 * Tells the core what plays, for a profile that shows its songs (iOS MusicWatcher). Only
 * while the app is in front and the account wants it; the players announce the changes.
 */
class MusicWatcher(private val context: Context, private val engine: Engine) {
    private val main = Handler(Looper.getMainLooper())
    private var inFront = false
    private var watching = false
    private var players = emptyList<MediaController>()
    private val sessionsChanged = MediaSessionManager.OnActiveSessionsChangedListener { update() }
    private val playerChanged = object : MediaController.Callback() {
        override fun onPlaybackStateChanged(state: PlaybackState?) = tell()
        override fun onMetadataChanged(metadata: MediaMetadata?) = tell()
    }

    fun appeared() {
        inFront = true
        update()
    }

    fun left() {
        inFront = false
        stop()
    }

    /** The account, its setting, the access or the list of players may have changed. */
    fun update() {
        if (!inFront || !engine.musicStatus().on || !NowPlayingAccess.granted(context)) return stop()
        try {
            if (!watching) {
                NowPlayingAccess.watch(context, sessionsChanged, main)
                watching = true
            }
            players.forEach { it.unregisterCallback(playerChanged) }
            players = NowPlayingAccess.sessions(context).filter { it.packageName != context.packageName }
        } catch (_: SecurityException) {
            return stop()
        }
        players.forEach { it.registerCallback(playerChanged, main) }
        tell()
    }

    private fun tell() {
        // turned off by itself, see MusicStatus.error
        if (!engine.musicStatus().on) return stop()
        val now = NowPlaying.playing(players)
        engine.musicPlaying(now?.first?.song, now?.first?.let { SongSource.Pictures(it.addresses) }, now?.second?.let(::secondsLeft))
    }

    private fun stop() {
        if (!watching) return
        watching = false
        NowPlayingAccess.unwatch(context, sessionsChanged)
        players.forEach { it.unregisterCallback(playerChanged) }
        players = emptyList()
        engine.musicAway()
    }

    /** Until the end of the song; null when the player does not say. */
    private fun secondsLeft(player: MediaController): UInt? {
        val length = player.metadata?.getLong(MediaMetadata.METADATA_KEY_DURATION)?.takeIf { it > 0 } ?: return null
        val state = player.playbackState?.takeIf { it.position >= 0 } ?: return null
        val speed = state.playbackSpeed.takeIf { it > 0f } ?: 1f
        val since = if (state.lastPositionUpdateTime > 0) android.os.SystemClock.elapsedRealtime() - state.lastPositionUpdateTime else 0L
        val left = (length - state.position) / speed - since
        return (left / 1000).toLong().coerceIn(0, 86_400).toUInt()
    }
}
