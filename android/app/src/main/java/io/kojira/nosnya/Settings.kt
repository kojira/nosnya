package io.kojira.nosnya

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit

/**
 * The user settings the screens read, with the iOS defaults (iOS Settings).
 * The settings screens come later; until then these keep their defaults.
 */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    /** 0...4: 小 やや小 標準 大 特大 */
    var fontStep by pref("fontStep", 2)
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
    /** hide replies / mentions with links from people we do not follow (spam) */
    var hideStrangerLinks by pref("hideStrangerLinks", true)
    /** timelines: newest posts at the top instead of the bottom */
    var feedNewestFirst by pref("feedNewestFirst", false)
    /** tapping the timeline tab again: 0 = jump to latest, 1 = go back in time */
    var tabReselect by pref("tabReselect", 0)
    /** how far one "go back" step goes, in minutes */
    var timeTravelMinutes by pref("timeTravelMinutes", 60)
    /** where photos are uploaded (Blossom) */
    var blossomServer by pref("blossomServer", "https://share.yabu.me")
    /** photo compression preset: 0 low, 1 medium, 2 high, 3 original size (Compression) */
    var imageCompression by pref("imageCompression", 1)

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
