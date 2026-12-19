package io.kojira.nosnya

import android.content.Context
import java.io.File
import java.util.UUID
import org.json.JSONObject

/**
 * A song draft on this device (iOS StudioDraft): files/Scores/<owner>/<uuid>.
 * Only locally generated UUIDs are used as file names, never relay-supplied identifiers.
 */
data class StudioDraft(val id: UUID = UUID.randomUUID(), val score: StudioScore, val modified: Long = System.currentTimeMillis()) {
    fun save(owner: String) {
        val dir = folder(owner).apply { mkdirs() }
        val tmp = File(dir, "$id.tmp")
        tmp.writeText(JSONObject().put("id", id.toString()).put("score", score.toJson()).put("modified", modified).toString())
        tmp.renameTo(File(dir, id.toString()))
    }

    fun remove(owner: String) {
        if (!File(folder(owner), id.toString()).delete()) error("not deleted")
    }

    companion object {
        private lateinit var root: File
        private lateinit var prefs: android.content.SharedPreferences
        /** the draft open in the editor, "<owner>/<id>"; cleared when the editor closes */
        private const val OPEN_KEY = "studioOpenDraft"

        fun init(context: Context) {
            root = File(context.filesDir, "Scores")
            prefs = context.getSharedPreferences("studio", Context.MODE_PRIVATE)
        }

        private fun folder(owner: String) = File(root, owner)

        private fun read(f: File): StudioDraft? = runCatching {
            val o = JSONObject(f.readText())
            StudioDraft(UUID.fromString(o.getString("id")), StudioScore.fromJson(o.getJSONObject("score")), o.getLong("modified"))
        }.getOrNull()

        fun load(owner: String, id: UUID): StudioDraft? = read(File(folder(owner), id.toString()))

        /** newest first */
        fun load(owner: String): List<StudioDraft> =
            (folder(owner).listFiles() ?: emptyArray()).filter { !it.name.endsWith(".tmp") }.mapNotNull(::read).sortedByDescending { it.modified }

        /** Marks the draft open in the editor, so it opens again when the system ended the app (iOS markOpen). */
        fun markOpen(owner: String, id: UUID?) {
            if (id != null) prefs.edit().putString(OPEN_KEY, "$owner/$id").apply() else prefs.edit().remove(OPEN_KEY).apply()
        }

        /** the draft that was open when the app last ended, for this account */
        fun reopened(owner: String): StudioDraft? {
            if (owner.isEmpty()) return null
            val parts = prefs.getString(OPEN_KEY, null)?.split("/") ?: return null
            if (parts.size != 2 || parts[0] != owner) return null
            val id = runCatching { UUID.fromString(parts[1]) }.getOrNull() ?: return null
            return load(owner, id)
        }
    }
}
