package io.kojira.nosnya

import android.util.Base64
import coil3.ImageLoader
import coil3.decode.DataSource
import coil3.decode.ImageSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.key.Keyer
import coil3.map.Mapper
import coil3.request.Options
import java.net.URLDecoder
import java.security.MessageDigest
import okio.Buffer

/** A `data:` picture (e.g. base64 written into a profile): read from the string, never downloaded. */
class DataUrl(val url: String)

/** "data:..." strings go to [DataUrlFetcher] instead of the network. */
class DataUrlMapper : Mapper<String, DataUrl> {
    override fun map(data: String, options: Options): DataUrl? = if (data.startsWith("data:")) DataUrl(data) else null
}

/** data: URLs can be very long: they are cached under a hash (iOS ImageLoader.cacheID). */
class DataUrlKeyer : Keyer<DataUrl> {
    override fun key(data: DataUrl, options: Options): String = dataUrlCacheId(data.url)
}

class DataUrlFetcher(private val data: DataUrl, private val options: Options) : Fetcher {
    override suspend fun fetch(): FetchResult? {
        val bytes = dataUrlBytes(data.url) ?: return null
        return SourceFetchResult(ImageSource(Buffer().write(bytes), options.fileSystem), null, DataSource.MEMORY)
    }

    class Factory : Fetcher.Factory<DataUrl> {
        override fun create(data: DataUrl, options: Options, imageLoader: ImageLoader): Fetcher = DataUrlFetcher(data, options)
    }
}

fun dataUrlCacheId(url: String): String =
    "data:" + MessageDigest.getInstance("SHA-256").digest(url.toByteArray()).take(16).joinToString("") { "%02x".format(it) }

/** Bytes of a `data:[<mime>][;base64],<data>` URL, as iOS ImageLoader.dataURL. */
fun dataUrlBytes(url: String): ByteArray? {
    if (url.length >= MAX_DATA_URL_CHARS) return null
    val comma = url.indexOf(',')
    if (!url.startsWith("data:") || comma < 0) return null
    val head = url.substring(5, comma)
    val body = url.substring(comma + 1)
    return if (head.endsWith(";base64")) {
        // some writers wrap or space the base64
        val clean = body.filterNot { it.isWhitespace() }
        runCatching { Base64.decode(clean, Base64.DEFAULT) }.getOrNull()
    } else {
        runCatching { URLDecoder.decode(body.replace("+", "%2B"), "UTF-8").toByteArray() }.getOrNull()
    }
}

/** longer strings are not read (about 8 MB of base64, the iOS limit) */
private const val MAX_DATA_URL_CHARS = 12_000_000
