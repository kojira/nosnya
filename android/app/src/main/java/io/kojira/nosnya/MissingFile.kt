package io.kojira.nosnya

import coil3.Extras
import coil3.ImageLoader
import coil3.Uri
import coil3.annotation.ExperimentalCoilApi
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.getExtra
import coil3.network.CacheStrategy
import coil3.network.NetworkRequest
import coil3.network.NetworkResponse
import coil3.request.ImageRequest
import coil3.request.Options
import java.io.IOException
import kotlinx.coroutines.delay
import okhttp3.Interceptor

/**
 * The server says the file is not there (yet): 404, or a placeholder picture sent with
 * status 200 and an `X-Reason` such as "File not found" (nostrcheck). iOS ImageLoader.isMissing.
 */
fun isMissingFile(status: Int, reason: String?): Boolean {
    if (status == 404 || status == 410) return true
    val r = reason.orEmpty().lowercase()
    return "not found" in r || "not exist" in r || "missing" in r
}

private class MissingFileException : IOException("the server does not have the file")

/** Fails such an answer before Coil can show or keep its placeholder picture. */
val refuseMissingFile = Interceptor { chain ->
    val r = chain.proceed(chain.request())
    if (isMissingFile(r.code, r.header("X-Reason"))) {
        r.close()
        throw MissingFileException()
    }
    r
}

/** Placeholder pictures that earlier versions kept on disk are fetched again; the real file then replaces them. */
@OptIn(ExperimentalCoilApi::class)
object SkipKeptPlaceholders : CacheStrategy {
    override suspend fun read(cacheResponse: NetworkResponse, networkRequest: NetworkRequest, options: Options): CacheStrategy.ReadResult =
        if (isMissingFile(cacheResponse.code, cacheResponse.headers["X-Reason"])) CacheStrategy.ReadResult(networkRequest)
        else CacheStrategy.DEFAULT.read(cacheResponse, networkRequest, options)

    override suspend fun write(
        cacheResponse: NetworkResponse?, networkRequest: NetworkRequest, networkResponse: NetworkResponse, options: Options,
    ): CacheStrategy.WriteResult = CacheStrategy.DEFAULT.write(cacheResponse, networkRequest, networkResponse, options)
}

private val impatientKey = Extras.Key(default = false)

/** Gives up at once on a file the server says is not there, to try another address (iOS `patient: false`). */
fun ImageRequest.Builder.impatient(): ImageRequest.Builder = apply { extras[impatientKey] = true }

/**
 * A just-uploaded file may not be served yet: ask again after 1, 2, 4 and 8 seconds, as iOS.
 * No thread or connection is held meanwhile, and it ends when the picture leaves the screen
 * (Coil cancels the request).
 */
class WaitForFile(private val network: Fetcher.Factory<Uri>) : Fetcher.Factory<Uri> {
    override fun create(data: Uri, options: Options, imageLoader: ImageLoader): Fetcher? {
        val fetcher = network.create(data, options, imageLoader) ?: return null
        return if (options.getExtra(impatientKey)) fetcher else Fetcher { fetchWaiting(fetcher) }
    }

    private suspend fun fetchWaiting(fetcher: Fetcher): FetchResult? {
        for (seconds in WAITS) {
            try { return fetcher.fetch() } catch (_: MissingFileException) { delay(seconds * 1000L) }
        }
        return fetcher.fetch()
    }

    private companion object { val WAITS = listOf(1, 2, 4, 8) }
}
