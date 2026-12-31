package io.kojira.nosnya

import java.net.URLDecoder

/** What a saved picture or video is, for the photo library. */
data class SavedType(val mime: String, val extension: String, val video: Boolean)

/** Name and type of a file saved to the photo library, as text and bytes only (android/SavedFileTests). */
object SavedFile {
    /** how much of the start of a file [type] looks at */
    const val HEAD_BYTES = 1024

    private const val AVIF = "image/avif"

    private const val MAX_NAME = 64
    private const val NO_NAME = "nosnya"

    /** File name without extension, from the end of the URL: letters, digits, "-" and "_" only. */
    fun name(url: String): String {
        if (url.startsWith("data:")) return NO_NAME
        val path = url.substringAfter("://").substringBefore('#').substringBefore('?')
        val last = path.substringAfter('/', "").trimEnd('/').substringAfterLast('/')
        val decoded = runCatching { URLDecoder.decode(last.replace("+", "%2B"), "UTF-8") }.getOrDefault(last)
        val stem = decoded.replace(Regex("\\.[A-Za-z0-9]{1,5}$"), "")
        return stem.map { if (it.isLetterOrDigit() || it == '-') it else '_' }.joinToString("")
            .replace(Regex("_+"), "_").trim('_').take(MAX_NAME).ifEmpty { NO_NAME }
    }

    /**
     * The type by the first bytes of the file, never by its name; `contentType` only settles what
     * they leave open. Null: not a type the photo library is known to take as it is.
     */
    fun type(head: ByteArray, contentType: String?): SavedType? {
        val said = contentType.orEmpty().substringBefore(';').trim().lowercase()
        // one character per byte
        val s = String(head, Charsets.ISO_8859_1)
        return when {
            s.startsWith("\u00FF\u00D8\u00FF") -> picture("image/jpeg", "jpg")
            s.startsWith("\u0089PNG\r\n\u001A\n") -> picture("image/png", "png")
            s.startsWith("GIF87a") || s.startsWith("GIF89a") -> picture("image/gif", "gif")
            s.startsWith("RIFF") && s.startsWith("WEBP", 8) -> picture("image/webp", "webp")
            s.startsWith("BM") && s.startsWith("\u0000\u0000\u0000\u0000", 6) -> picture("image/bmp", "bmp")
            s.startsWith("\u001A\u0045\u00DF\u00A3") ->
                if ("webm" in s || said == "video/webm") video("video/webm", "webm") else video("video/x-matroska", "mkv")
            s.startsWith("ftyp", 4) -> withBrands(s, said)
            // QuickTime files from before brands
            listOf("moov", "mdat", "wide", "free", "skip").any { s.startsWith(it, 4) } -> video("video/quicktime", "mov")
            else -> null
        }
    }

    /** MP4 and its relatives name what they are in a list of four-letter brands, the main one first. */
    private fun withBrands(s: String, said: String): SavedType {
        val size = s.take(4).fold(0L) { n, c -> n * 256 + c.code }.coerceIn(0, s.length.toLong()).toInt()
        val main = s.drop(8).take(4)
        val brands = listOf(main) + s.take(size).drop(16).chunked(4)
        return when {
            main in AVIF_BRANDS || main in HEIC_BRANDS || main in ANY_PICTURE_BRANDS -> when {
                brands.any { it in AVIF_BRANDS } -> picture(AVIF, "avif")
                brands.any { it in HEIC_BRANDS } -> picture("image/heic", "heic")
                said == AVIF -> picture(AVIF, "avif")
                else -> picture("image/heif", "heif")
            }
            main == "qt  " -> video("video/quicktime", "mov")
            main.startsWith("3g") -> video("video/3gpp", "3gp")
            else -> video("video/mp4", "mp4")
        }
    }

    private val AVIF_BRANDS = setOf("avif", "avis")
    private val HEIC_BRANDS = setOf("heic", "heix", "heim", "heis", "hevc", "hevx")
    private val ANY_PICTURE_BRANDS = setOf("mif1", "msf1")

    private fun picture(mime: String, extension: String) = SavedType(mime, extension, video = false)
    private fun video(mime: String, extension: String) = SavedType(mime, extension, video = true)
}
