package io.kojira.nosnya

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONObject
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.PublicPalette

/** A working copy of a palette, independent of the published revision (iOS SavedPalette). */
data class SavedPalette(
    val id: String = "palette-" + java.util.UUID.randomUUID().toString().lowercase(),
    val name: String = "",
    val colors: List<String> = emptyList(),
    val source: String? = null,
    val author: String? = null,
) {
    constructor(p: PublicPalette) : this(p.identifier, p.name, p.colors, p.pubkey, p.author)

    val key: String get() = (source ?: "local") + ":" + id
    fun visible(engine: Engine): Boolean = source?.let { !engine.paletteHidden(it, name) } ?: true
    fun copy(): SavedPalette = SavedPalette(name = name, colors = colors)

    fun json(): JSONObject = JSONObject().put("id", id).put("name", name).put("colors", JSONArray(colors)).apply {
        source?.let { put("source", it) }
        author?.let { put("author", it) }
    }

    companion object {
        fun of(o: JSONObject) = SavedPalette(
            o.getString("id"), o.optString("name"),
            o.getJSONArray("colors").let { a -> List(a.length()) { a.getString(it) } },
            o.optString("source").takeIf { o.has("source") }, o.optString("author").takeIf { o.has("author") },
        )
    }
}

/** My palettes, favorites and the one in use, on this device per account (iOS PaletteBook "drawing.palettes.<owner>"). */
class PaletteBook(val owner: String) {
    private data class Library(val mine: List<SavedPalette> = emptyList(), val favorites: List<SavedPalette> = emptyList(), val active: SavedPalette? = null)

    private var data by mutableStateOf(Library())
    private val key = "drawing.palettes.$owner"

    init { refresh() }

    fun refresh() {
        val raw = prefs.getString(key, null) ?: return
        data = runCatching {
            val o = JSONObject(raw)
            fun list(name: String) = o.optJSONArray(name)?.let { a -> List(a.length()) { SavedPalette.of(a.getJSONObject(it)) } } ?: emptyList()
            Library(list("mine"), list("favorites"), o.optJSONObject("active")?.let(SavedPalette::of))
        }.getOrDefault(Library())
    }

    private fun store(next: Library) {
        data = next
        val o = JSONObject().put("mine", JSONArray(next.mine.map { it.json() })).put("favorites", JSONArray(next.favorites.map { it.json() }))
        next.active?.let { o.put("active", it.json()) }
        prefs.edit { putString(key, o.toString()) }
    }

    val mine: List<SavedPalette> get() = data.mine
    val favorites: List<SavedPalette> get() = data.favorites
    val active: SavedPalette? get() = data.active

    fun select(p: SavedPalette) = store(data.copy(active = p))

    fun save(p: SavedPalette) {
        val edit = p.copy(author = null, source = null)
        val d = data
        store(Library(
            listOf(edit) + d.mine.filter { it.id != edit.id },
            d.favorites.map { if (it.key == edit.key) edit else it },
            if (d.active?.key == edit.key) edit else d.active,
        ))
    }

    fun toggle(p: SavedPalette) {
        val d = data
        store(d.copy(favorites = if (d.favorites.any { it.key == p.key }) d.favorites.filter { it.key != p.key } else listOf(p) + d.favorites))
    }

    fun remove(p: SavedPalette) {
        val d = data
        store(Library(d.mine.filter { it.key != p.key }, d.favorites.filter { it.key != p.key }, d.active?.takeIf { it.key != p.key }))
    }

    companion object {
        private lateinit var prefs: android.content.SharedPreferences
        fun init(context: Context) { prefs = context.getSharedPreferences("palettes", Context.MODE_PRIVATE) }
    }
}
