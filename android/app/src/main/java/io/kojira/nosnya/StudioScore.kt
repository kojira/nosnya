package io.kojira.nosnya

import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject
import uniffi.nosnya_core.StudioVersion
import uniffi.nosnya_core.studioPitchName

/** Integer ticks are the common subdivision for straight and triplet input (iOS StudioTime). */
object StudioTime {
    const val BEAT = 12
    const val BAR = BEAT * 4
    const val MAX_STEP = BEAT * 32
}

/** A track has one voice, as in sfx-song v1. */
data class StudioNote(val start: Int, val length: Int, val pitch: String) {
    val end: Int get() = start + length
}

data class StudioTrack(
    val wave: String = "square",
    val volume: Double = 0.15,
    val notes: List<StudioNote> = emptyList(),
    /** the exact steps, rests included, of a signed ancestor track (not editable) */
    val lockedJson: String? = null,
) {
    fun replace(from: Int, until: Int, inserted: List<StudioNote>): StudioTrack {
        if (lockedJson != null) return this
        val kept = notes.filter { it.end <= from || it.start >= until }
        return copy(notes = (kept + inserted).sortedBy { it.start })
    }

    fun wire(from: Int, until: Int, preview: Boolean): JSONObject {
        val locked = lockedJson
        if (!preview && locked != null) runCatching { return JSONObject(locked) }
        val steps = JSONArray()
        var cursor = from
        fun rest(to: Int) {
            while (cursor < to) {
                val n = min(StudioTime.MAX_STEP, to - cursor)
                steps.put(JSONArray().put(0).put(n.toDouble() / StudioTime.BEAT))
                cursor += n
            }
        }
        for (note in notes) {
            if (note.end <= from || note.start >= until) continue
            rest(note.start)
            val end = min(until, note.end)
            steps.put(JSONArray().put(note.pitch).put((end - cursor).toDouble() / StudioTime.BEAT))
            cursor = end
        }
        rest(until)
        return JSONObject().put("wave", wave).put("volume", volume).put("steps", steps)
    }
}

/** A pinned drawing version shown from the start of `bar` until the next scene. */
data class StudioScene(val art: String, val bar: Int)

/** One timed lyrics line (JP-08): shown from `beat` until the next line; empty text clears. */
data class StudioLyric(val beat: Double, val text: String)

/** The editable song (iOS StudioScore); saved as JSON in drafts. */
data class StudioScore(
    val id: String = "sfx-song/" + java.util.UUID.randomUUID().toString().lowercase(),
    val previous: String? = null,
    val parent: String? = null,
    val title: String = "",
    /** the root's value as written; a fork cannot change it */
    val bpm: Double = 120.0,
    val collab: Boolean = true,
    val looping: Boolean = false,
    val tracks: List<StudioTrack> = listOf(StudioTrack()),
    val bars: Int = 1,
    /** ordered by bar, at most one scene per bar */
    val scenes: List<StudioScene> = emptyList(),
    /** space-separated tag input; normalized to `t` tags when publishing */
    val tagText: String = "",
    val lyrics: List<StudioLyric> = emptyList(),
) {
    val locked: Int get() = tracks.takeWhile { it.lockedJson != null }.size

    /** a fork may publish lyrics alone, without a track of its own (JP-08) */
    val hasNewContent: Boolean get() = tracks.drop(locked).any { it.notes.isNotEmpty() } || (parent != null && lyrics.isNotEmpty())

    val lyricsPublishable: Boolean get() = lyrics.size <= MAX_LYRICS &&
        lyrics.zipWithNext().all { (a, b) -> a.beat < b.beat } &&
        lyrics.all { it.beat >= 0 && it.beat <= bars * 4.0 && it.text.codePointCount(0, it.text.length) <= MAX_LYRIC_CHARS && it.text.none(Char::isISOControl) }

    /** The score as sfx-song JSON; `preview` plays only those ticks (muted tracks left out). */
    fun wire(preview: IntRange? = null, muted: Set<Int> = emptySet(), repeatSelection: Boolean = false): String? {
        val rows = JSONArray()
        tracks.forEachIndexed { i, t ->
            if (preview != null && i in muted) return@forEachIndexed
            // a fork does not publish an added track left empty (lyrics only)
            if (preview == null && parent != null && t.lockedJson == null && t.notes.isEmpty()) return@forEachIndexed
            val from = preview?.first ?: 0
            val until = preview?.let { it.last + 1 } ?: (bars * StudioTime.BAR)
            rows.put(t.wire(from, until, preview != null))
        }
        if (rows.length() == 0) return null
        val body = JSONObject().put("version", 1).put("title", title).put("bpm", bpm)
            .put("loop", if (preview == null) looping else repeatSelection).put("collab", collab).put("tracks", rows)
        if (lyrics.isNotEmpty()) body.put("lyrics", JSONArray(lyrics.map { JSONArray().put(it.beat).put(it.text) }))
        return body.toString()
    }

    fun toJson(): JSONObject = JSONObject().put("id", id).put("previous", previous).put("parent", parent).put("title", title)
        .put("bpm", bpm).put("collab", collab).put("looping", looping).put("bars", bars).put("tagText", tagText)
        .put("tracks", JSONArray(tracks.map { t ->
            JSONObject().put("wave", t.wave).put("volume", t.volume).put("lockedJSON", t.lockedJson)
                .put("notes", JSONArray(t.notes.map { JSONObject().put("startTick", it.start).put("lengthTicks", it.length).put("pitch", it.pitch) }))
        }))
        .put("scenes", JSONArray(scenes.map { JSONObject().put("art", it.art).put("bar", it.bar) }))
        .put("lyrics", JSONArray(lyrics.map { JSONObject().put("beat", it.beat).put("text", it.text) }))

    companion object {
        const val MAX_SCENES = 8
        const val MAX_LYRICS = 500
        const val MAX_LYRIC_CHARS = 200

        fun fromJson(o: JSONObject): StudioScore {
            fun <T> list(key: String, f: (JSONObject) -> T): List<T> {
                val a = o.optJSONArray(key) ?: return emptyList()
                return (0 until a.length()).map { f(a.getJSONObject(it)) }
            }
            return StudioScore(
                id = o.getString("id"), previous = o.optString("previous").takeIf { o.has("previous") && !o.isNull("previous") },
                parent = o.optString("parent").takeIf { o.has("parent") && !o.isNull("parent") },
                title = o.getString("title"), bpm = o.getDouble("bpm"), collab = o.getBoolean("collab"), looping = o.getBoolean("looping"),
                tracks = list("tracks") { t ->
                    val notes = t.getJSONArray("notes")
                    StudioTrack(t.getString("wave"), t.getDouble("volume"),
                        (0 until notes.length()).map { notes.getJSONObject(it).let { n -> StudioNote(n.getInt("startTick"), n.getInt("lengthTicks"), n.getString("pitch")) } },
                        t.optString("lockedJSON").takeIf { t.has("lockedJSON") && !t.isNull("lockedJSON") })
                },
                bars = o.getInt("bars"), scenes = list("scenes") { StudioScene(it.getString("art"), it.getInt("bar")) },
                tagText = o.optString("tagText"), lyrics = list("lyrics") { StudioLyric(it.getDouble("beat"), it.getString("text")) },
            )
        }

        /**
         * The studio can show and edit a song only when every note is a studio pitch
         * (C1...B8, equal temperament) on the 1/12-beat grid. Other songs still play.
         */
        fun open(history: List<StudioVersion>, fork: Boolean): StudioScore? {
            val last = history.lastOrNull() ?: return null
            if (last.detached && fork) return null
            val body = runCatching { JSONObject(last.score) }.getOrNull() ?: return null
            val source = body.optJSONArray("tracks") ?: return null
            val bpm = body.optDouble("bpm").takeIf { !it.isNaN() } ?: return null
            if (source.length() == 0) return null
            val base = if (fork) last else history.dropLast(1).lastOrNull()
            val baseCount = base?.count?.toInt() ?: 0
            if (source.length() - baseCount > (if (fork) 0 else 4)) return null
            var score = StudioScore(parent = base?.signed, title = last.title, bpm = bpm, collab = !fork && last.allowed,
                looping = body.optBoolean("loop", false), tracks = emptyList())
            if (!fork) {
                score = score.copy(id = last.identifier, previous = last.id, tagText = last.tags.joinToString(" "))
                // only this version's own lyrics; lyrics shown from a version below stay there
                val lines = body.optJSONArray("lyrics")
                if (last.lyricist == last.owner && lines != null) {
                    score = score.copy(lyrics = (0 until lines.length()).mapNotNull { i ->
                        val l = lines.optJSONArray(i) ?: return@mapNotNull null
                        if (l.length() != 2) return@mapNotNull null
                        val beat = l.opt(0) as? Number ?: return@mapNotNull null
                        val text = l.opt(1) as? String ?: return@mapNotNull null
                        StudioLyric(beat.toDouble(), text)
                    })
                }
            }
            val tracks = mutableListOf<StudioTrack>()
            var bars = 1
            for (index in 0 until source.length()) {
                val row = source.optJSONObject(index) ?: return null
                val wave = row.opt("wave") as? String ?: return null
                val volume = (row.opt("volume") as? Number)?.toDouble() ?: return null
                val steps = row.optJSONArray("steps") ?: return null
                val notes = mutableListOf<StudioNote>()
                var tick = 0
                for (s in 0 until steps.length()) {
                    val step = steps.optJSONArray(s) ?: return null
                    if (step.length() != 2) return null
                    val beats = (step.opt(1) as? Number)?.toDouble() ?: return null
                    if (!beats.isFinite() || beats <= 0 || beats > 32) return null
                    val scaled = beats * StudioTime.BEAT
                    val n = scaled.roundToInt()
                    if (n <= 0 || abs(scaled - n) > 1e-9) return null
                    when (val p = step.opt(0)) {
                        is String -> notes.add(StudioNote(tick, n, p))
                        is Number -> if (p.toDouble() != 0.0) {
                            val hz = p.toDouble()
                            // noise hits are `1`; they sit on the C4 row
                            val name = if (wave == "noise") "C4" else studioPitchName(hz)
                            if (hz <= 0 || name == null || !inRange(name)) return null
                            notes.add(StudioNote(tick, n, name))
                        }
                        else -> return null
                    }
                    tick += n
                }
                if (tick > 64 * StudioTime.BAR) return null
                bars = maxOf(bars, (tick + StudioTime.BAR - 1) / StudioTime.BAR)
                tracks.add(StudioTrack(wave, volume, notes, if (index < baseCount) row.toString() else null))
            }
            score = score.copy(tracks = tracks, bars = bars)
            // a fork, or a lyrics-only fork being edited, gets a track to write into
            if (fork || score.locked == score.tracks.size) score = score.copy(tracks = score.tracks + StudioTrack())
            return score
        }

        /** rows of the piano roll: octaves 1 to 8 */
        private fun inRange(name: String): Boolean = name.dropWhile { !it.isDigit() && it != '-' }.toIntOrNull()?.let { it in 1..8 } ?: false
    }
}
