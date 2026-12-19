package io.kojira.nosnya

import java.text.Normalizer
import uniffi.nosnya_core.DrawingRow
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.StudioVersion

/** Kinds of work in the gallery filter (iOS WorkFilter). */
enum class WorkFilter {
    All, Art, Music, Mixed;

    fun includes(art: Boolean, song: Boolean): Boolean = when (this) {
        All -> true
        Art -> art
        Music -> song
        Mixed -> art && song
    }
}

/**
 * Title search plus tag chips shared by the gallery and the scene picker (iOS WorkQuery).
 * A work matches when its title contains every word and it has every selected tag.
 */
data class WorkQuery(val text: String = "", val tags: List<String> = emptyList()) {
    val isEmpty: Boolean get() = text.isBlank() && tags.isEmpty()

    fun matches(title: String, workTags: List<String>): Boolean {
        val folded = fold(title)
        return tags.all { it in workTags } && text.split(Regex("\\s+")).filter { it.isNotEmpty() }.all { folded.contains(fold(it)) }
    }

    companion object {
        /** case and width insensitive, like localizedCaseInsensitiveContains */
        private fun fold(s: String) = Normalizer.normalize(s, Normalizer.Form.NFKC).lowercase()

        /** most used tags first (ties alphabetical), at most 12 */
        fun frequent(lists: List<List<String>>): List<String> {
            val counts = HashMap<String, Int>()
            for (l in lists) for (t in l.toSet()) counts[t] = (counts[t] ?: 0) + 1
            return counts.entries.sortedWith(compareByDescending<Map.Entry<String, Int>> { it.value }.thenBy { it.key }).take(12).map { it.key }
        }
    }
}

/** One work of the creative gallery: a drawing, a song, or both (iOS GalleryWork). */
data class GalleryWork(
    val id: String,
    val created: ULong,
    val drawing: DrawingRow?,
    val music: StudioVersion?,
    /** avatar of the song's author */
    val musicPicture: String?,
    /** drawings shown as scenes of a song (0 for a drawing) */
    val scenes: Int,
    val open: Boolean,
    val mine: Boolean,
) {
    /** tags of the drawing and the song together */
    val tags: List<String> get() = ((drawing?.tags ?: emptyList()) + (music?.tags ?: emptyList())).distinct()
    val title: String get() = listOfNotNull(drawing?.title, music?.title).joinToString(" ")
    /** the card opens the drawing when the row is a drawing, else the song */
    val opensDrawing: Boolean get() = drawing?.id == id

    companion object {
        /** Reads every work; off the main thread. `request` also asks relays for the songs behind them. */
        fun load(engine: Engine, owner: String, request: Boolean): List<GalleryWork> {
            val rows = engine.drawings("new", 120u) + engine.drawings("mine", 120u)
            val ids = engine.scoreIds()
            if (request) engine.requestMixSources(ids + rows.map { it.id })
            val seen = HashSet<String>()
            val works = mutableListOf<GalleryWork>()
            for (row in rows) {
                if (!seen.add(row.address)) continue
                val song = engine.mixSource(row.id)?.let { engine.scoreHistory(it).lastOrNull() }
                val open = engine.canAddToDrawing(row.address) && row.pubkey != owner
                works.add(GalleryWork(row.id, row.createdAt, row, song, song?.let { engine.authorPicture(it.owner) }, 0, open, row.pubkey == owner))
            }
            for (id in ids) {
                val history = engine.scoreHistory(id)
                val first = history.firstOrNull() ?: continue
                val song = history.last()
                val scenes = engine.scoreScenes(id)
                val drawing = scenes.firstOrNull()?.let { if (it.available) engine.pinnedDrawing(it.art) else null }
                val open = first.allowed && engine.scoreOpen(first.owner, first.identifier)
                works.add(GalleryWork(id, song.createdAt, drawing, song, engine.authorPicture(song.owner), scenes.size, open, song.owner == owner))
            }
            return works.sortedWith(compareByDescending<GalleryWork> { it.created }.thenBy { it.id })
        }
    }
}
