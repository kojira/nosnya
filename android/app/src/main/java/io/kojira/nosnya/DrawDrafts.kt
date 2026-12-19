package io.kojira.nosnya

import android.content.Context
import java.io.File
import org.json.JSONObject
import uniffi.nosnya_core.Drawing
import uniffi.nosnya_core.drawDecode
import uniffi.nosnya_core.drawSvg

/** What a drawing draft adds onto, and the song it is drawn for (iOS DrawDrafts.meta). */
data class DrawDraftMeta(val parent: String, val baseLayers: Int, val song: String?)

/** Drawing drafts, on this device only, never sent to relays (iOS DrawDrafts): files/drafts/<id>.svg (+ .json). */
object DrawDrafts {
    private lateinit var dir: File
    private lateinit var posted: android.content.SharedPreferences

    fun init(context: Context) {
        dir = File(context.filesDir, "drafts").apply { mkdirs() }
        posted = context.getSharedPreferences("drawPosted", Context.MODE_PRIVATE)
    }

    fun save(id: String, drawing: Drawing) {
        File(dir, "$id.svg").writeText(drawSvg(drawing))
    }

    fun saveMeta(id: String, meta: DrawDraftMeta) {
        val o = JSONObject().put("parent", meta.parent).put("base", meta.baseLayers)
        meta.song?.let { o.put("song", it) }
        File(dir, "$id.json").writeText(o.toString())
    }

    fun meta(id: String): DrawDraftMeta? = runCatching {
        val o = JSONObject(File(dir, "$id.json").readText())
        DrawDraftMeta(o.getString("parent"), o.getInt("base"), o.optString("song").takeIf { o.has("song") })
    }.getOrNull()

    /** drafts, newest first: id and modification time (ms) */
    fun list(): List<Pair<String, Long>> =
        (dir.listFiles() ?: emptyArray()).filter { it.extension == "svg" }
            .map { it.nameWithoutExtension to it.lastModified() }
            .sortedByDescending { it.second }

    fun load(id: String): Drawing? = runCatching { drawDecode(File(dir, "$id.svg").readText()) }.getOrNull()

    fun delete(id: String) {
        File(dir, "$id.svg").delete()
        File(dir, "$id.json").delete()
    }

    /** drafts that have been posted (the gallery marks them) (iOS DrawPosted) */
    fun markPosted(id: String) = posted.edit().putBoolean(id, true).apply()
    fun isPosted(id: String): Boolean = posted.getBoolean(id, false)
}
