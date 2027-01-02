package io.kojira.nosnya

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit

/**
 * The user settings, with the iOS keys and defaults (iOS Settings).
 */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    /** "system" / "light" / "dark" (iOS AppAppearance) */
    var appearance by pref("appearance", "system")
    /** "system" / "ja" / "en" (iOS AppLanguage); applied by recreating the activity */
    var language by pref("appLanguage", "system")
    /** 0...4: 小 やや小 標準 大 特大 */
    var fontStep by pref("fontStep", 2)
    /** follow the system font scale (off: the app's own 5 steps only, scale 1) */
    var followSystemFont by pref("followSystemFont", false)
    /** timelines as speech bubbles instead of posts */
    var timelineBubbles by pref("timelineBubbles", false)
    /** chat: speech bubbles (LINE-like) instead of the timeline look */
    var chatBubbles by pref("chatBubbles", false)
    /** relay cluster on/off (kept across launches) */
    var useCluster by pref("useCluster", true)
    /** zap invoices without NWC: "ask" (choose each time) or "system" (the default app) */
    var zapWallet by pref("zapWallet", "ask")
    var zapDefaultSats by pref("zapDefaultSats", 100)
    /** report sheet: "mute too" saves on this device by default */
    var muteLocalByDefault by pref("muteLocalByDefault", false)
    /** the terms version agreed to (Terms.VERSION) */
    var termsAccepted by pref("termsAccepted", 0)
    /** show "via <client>" on posts (NIP-89 client tag) */
    var showVia by pref("showVia", true)
    /** add ["client","nosnya"] to our posts */
    var sendVia by pref("sendVia", true)
    /** Open Graph cards for links */
    var linkPreviews by pref("linkPreviews", true)
    /** NIP-36: show posts with a content warning without the cover */
    var showContentWarnings by pref("showContentWarnings", false)
    /** quote: tag the original author (p) so it reaches them; remembered */
    var quoteNotify by pref("quoteNotify", true)
    /** our new posts are protected (NIP-70) unless that is turned off for one of them */
    var alwaysProtect by pref("alwaysProtect", false)
    /** has been told once that bookmarks are public */
    var toldBookmarksArePublic by pref("toldBookmarksArePublic", false)
    /** show adult (nsfw-labelled) channels in lists and categories */
    var showAdultChannels by pref("showAdultChannels", false)
    var relativeTime by pref("relativeTime", false)
    var showSeconds by pref("showSeconds", true)
    var use24h by pref("use24h", true)
    /** default reaction: content ("+" = ♥) and the custom emoji URL ("" = none) */
    var defaultReaction by pref("defaultReaction", "+")
    var defaultReactionUrl by pref("defaultReactionUrl", "")
    /** recently used reactions, JSON [{content, url}] (RecentReactions) */
    var recentReactions by pref("recentReactions", "[]")
    /** timeline: the input bar under the list (false = a floating + opens a compose sheet) */
    var chatComposer by pref("chatComposer", true)
    /** show reaction counts under posts in timelines */
    var feedReactions by pref("feedReactions", true)
    /** show the status (song or general) of who wrote a post in timelines */
    var feedStatuses by pref("feedStatuses", false)
    /** hide replies / mentions with links from people we do not follow (spam) */
    var hideStrangerLinks by pref("hideStrangerLinks", true)
    /** timelines: newest posts at the top instead of the bottom */
    var feedNewestFirst by pref("feedNewestFirst", false)
    /** photos and videos only, for each timeline */
    var mediaOnlyHome by pref("mediaOnlyHome", false)
    var mediaOnlyGlobal by pref("mediaOnlyGlobal", false)
    /** tapping the timeline tab again: 0 = jump to latest, 1 = go back in time */
    var tabReselect by pref("tabReselect", 0)
    /** how far one "go back" step goes, in minutes */
    var timeTravelMinutes by pref("timeTravelMinutes", 60)
    /** where photos are uploaded (Blossom) */
    var blossomServer by pref("blossomServer", "https://share.yabu.me")
    /** where videos (and moving drawings) are uploaded: a host that keeps them as they are */
    var animServer by pref("animServer", "https://blossom.primal.net")
    /** drawing post sheet: who may add ("follows" / "anyone" / "none"), timeline post, animated image */
    var drawCollab by pref("drawCollab", "follows")
    var drawTimeline by pref("drawTimeline", true)
    var drawAnimated by pref("drawAnimated", true)
    /** photo compression preset: 0 low, 1 medium, 2 high, 3 original size (Compression) */
    var imageCompression by pref("imageCompression", 1)
    /** the ♪ button of the composers */
    var nowPlayingButton by pref("nowPlayingButton", true)
    /** its text with {title}, {artist} and {album}; "" = the first one, in the display language */
    var nowPlayingFormat by pref("nowPlayingFormat", "")
    /** it also attaches the cover */
    var nowPlayingCover by pref("nowPlayingCover", false)

    /** body text size in sp, as Settings.sizes on iOS */
    val bodySize: Float get() = SIZES[fontStep.coerceIn(0, 4)]

    /** "+" reads as ❤️ */
    val defaultReactionLabel: String get() = if (defaultReaction == "+") "❤️" else defaultReaction

    private fun pref(key: String, default: Boolean) = Pref(key, default, { k, d -> prefs.getBoolean(k, d) }) { k, v -> prefs.edit { putBoolean(k, v) } }
    private fun pref(key: String, default: Int) = Pref(key, default, { k, d -> prefs.getInt(k, d) }) { k, v -> prefs.edit { putInt(k, v) } }
    private fun pref(key: String, default: String) = Pref(key, default, { k, d -> prefs.getString(k, d) ?: d }) { k, v -> prefs.edit { putString(k, v) } }

    /** A Compose state stored in SharedPreferences. */
    class Pref<T>(private val key: String, default: T, read: (String, T) -> T, private val write: (String, T) -> Unit) {
        private var state by mutableStateOf(read(key, default))
        operator fun getValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>): T = state
        operator fun setValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>, value: T) {
            state = value
            write(key, value)
        }
    }

    private companion object {
        val SIZES = floatArrayOf(13f, 14f, 15f, 17f, 20f)
    }
}
