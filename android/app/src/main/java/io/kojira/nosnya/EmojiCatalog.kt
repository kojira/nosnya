package io.kojira.nosnya

import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.DirectionsCar
import androidx.compose.material.icons.outlined.EmojiEmotions
import androidx.compose.material.icons.outlined.EmojiFoodBeverage
import androidx.compose.material.icons.outlined.EmojiNature
import androidx.compose.material.icons.outlined.EmojiObjects
import androidx.compose.material.icons.outlined.EmojiPeople
import androidx.compose.material.icons.outlined.Flag
import androidx.compose.material.icons.outlined.SportsSoccer
import androidx.compose.material.icons.outlined.Tag
import org.json.JSONArray
import org.json.JSONObject

/** A reaction choice: a unicode emoji / "+" or a custom emoji (":code:" + url) (iOS ReactionChoice). */
data class ReactionChoice(val content: String, val url: String? = null) {
    val isCustom: Boolean get() = url != null
    /** text for showing it ("+" reads as ❤️) */
    val label: String get() = if (content == "+") "❤️" else content
}

/** One standard emoji category with its jump icon. */
class EmojiCategory(val key: String, @StringRes val title: Int, val icon: ImageVector, val emoji: List<String>, val keywords: List<String>)

/**
 * The standard emoji by category with Japanese and English search words
 * (iOS EmojiCatalog). Read once from assets/emoji_catalog.tsv, which
 * scripts/gen-android-emoji.py writes from the iOS catalog.
 */
object EmojiCatalog {
    /** iOS EmojiPicker.frequent */
    val FREQUENT = listOf("❤️", "👍", "😂", "🤣", "😊", "🥰", "😭", "😮", "🤔", "🙏", "👏", "🎉", "🔥", "✨", "💯", "⭐", "👀", "🫡", "🍣", "🍺", "😺", "🐈", "⚡", "🫶")

    private val META = mapOf(
        "顔" to (R.string.emoji_faces to Icons.Outlined.EmojiEmotions),
        "人・手" to (R.string.emoji_people to Icons.Outlined.EmojiPeople),
        "動物・自然" to (R.string.emoji_nature to Icons.Outlined.EmojiNature),
        "食べ物" to (R.string.emoji_food to Icons.Outlined.EmojiFoodBeverage),
        "旅行・場所" to (R.string.emoji_travel to Icons.Outlined.DirectionsCar),
        "活動" to (R.string.emoji_activities to Icons.Outlined.SportsSoccer),
        "もの" to (R.string.emoji_objects to Icons.Outlined.EmojiObjects),
        "記号" to (R.string.emoji_symbols to Icons.Outlined.Tag),
        "旗" to (R.string.emoji_flags to Icons.Outlined.Flag),
    )

    @Volatile private var loaded: List<EmojiCategory>? = null

    /** The categories (reads the asset on first use; call off the main thread). */
    fun groups(context: Context): List<EmojiCategory> = loaded ?: synchronized(this) {
        loaded ?: read(context).also { loaded = it }
    }

    private fun read(context: Context): List<EmojiCategory> {
        val out = mutableListOf<EmojiCategory>()
        var key: String? = null
        val emoji = mutableListOf<String>()
        val words = mutableListOf<String>()
        fun flush() {
            val k = key ?: return
            val (title, icon) = META[k] ?: (R.string.emoji_symbols to Icons.Outlined.Tag)
            out += EmojiCategory(k, title, icon, emoji.toList(), words.map(::toHiragana))
            emoji.clear()
            words.clear()
        }
        context.assets.open("emoji_catalog.tsv").bufferedReader().useLines { lines ->
            for (line in lines) {
                if (line.isEmpty()) continue
                if (line[0] == '\t') {
                    flush()
                    key = line.substring(1)
                } else {
                    val tab = line.indexOf('\t')
                    emoji += line.substring(0, tab)
                    words += line.substring(tab + 1).lowercase()
                }
            }
        }
        flush()
        return out
    }

    /** Emoji whose keywords contain every word of the query (Japanese or English). */
    fun search(groups: List<EmojiCategory>, query: String): List<String> {
        val q = query.lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }.map(::toHiragana)
        if (q.isEmpty()) return emptyList()
        return groups.flatMap { g -> g.emoji.filterIndexed { i, _ -> q.all { g.keywords[i].contains(it) } } }
    }

    /** カタカナ → ひらがな, so "ねこ" finds "ネコ" and the other way round. */
    fun toHiragana(s: String): String = buildString(s.length) {
        for (c in s) append(if (c in 'ァ'..'ヶ') c - 0x60 else c)
    }
}

/** Recently used reactions (16, most recent first), stored as iOS does: JSON [{content, url}]. */
object RecentReactions {
    fun read(json: String): List<ReactionChoice> = runCatching {
        val a = JSONArray(json)
        List(a.length()) { i ->
            val o = a.getJSONObject(i)
            ReactionChoice(o.getString("content"), o.optString("url").ifEmpty { null })
        }
    }.getOrDefault(emptyList())

    fun noteUsed(settings: Settings, c: ReactionChoice) {
        val list = (listOf(c) + read(settings.recentReactions).filter { it != c }).take(16)
        val a = JSONArray()
        list.forEach { r -> a.put(JSONObject().put("content", r.content).apply { r.url?.let { put("url", it) } }) }
        settings.recentReactions = a.toString()
    }
}
