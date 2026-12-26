package io.kojira.nosnya

import java.io.InputStream
import java.io.OutputStream

/**
 * What a paste into a post's text field means: the text on the clipboard, or its images as
 * attachments (iOS PastedImages). No Android here: scripts/paste-image-test-android.sh runs it on the host.
 */
object PastedImages {
    /** a larger picture is not attached: it is copied to the cache, and a GIF is sent whole */
    const val MAX_BYTES = 64L * 1024 * 1024

    /**
     * Images are taken only when the clipboard has no text of its own: copies from web pages
     * and spreadsheets carry a picture next to the text that is wanted. Text that only says
     * where the picture is (its address) does not count.
     */
    fun winOver(texts: List<String>): Boolean = texts.all { s ->
        // U+FFFC stands for a picture inside copied rich text
        val t = s.replace("\uFFFC", "").trim()
        t.isEmpty() || ADDRESS.matches(t)
    }

    private val ADDRESS = Regex("""(https?://[^\s/?#]\S*|(file|content):\S+)""", RegexOption.IGNORE_CASE)

    /**
     * Which clipboard items to attach, in their order, at most `room`. `types`: what each
     * item's provider says it is (null: it does not say); `declared`: the types the clipboard
     * lists for all items together. Videos and other files are left out.
     */
    fun choose(types: List<String?>, declared: List<String>, room: Int): List<Int> {
        val allImages = declared.isNotEmpty() && declared.all(::isImage)
        return types.indices.filter { i -> types[i]?.let(::isImage) ?: allImages }.take(maxOf(0, room))
    }

    fun isImage(type: String): Boolean = type.startsWith("image/", ignoreCase = true)

    /** Told from the file itself: a GIF must keep moving whatever its provider calls it. */
    fun isGif(head: ByteArray): Boolean = head.size >= 6 && String(head, 0, 6, Charsets.US_ASCII).let { it == "GIF87a" || it == "GIF89a" }

    /** Copies until the end; false when there is more than `max` or `stop` says so. */
    fun copy(from: InputStream, to: OutputStream, max: Long, stop: () -> Boolean = { false }): Boolean {
        val buffer = ByteArray(64 * 1024)
        var total = 0L
        while (true) {
            if (stop()) return false
            val n = from.read(buffer)
            if (n < 0) return true
            total += n
            if (total > max) return false
            to.write(buffer, 0, n)
        }
    }
}
