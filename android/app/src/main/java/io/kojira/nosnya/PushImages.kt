package io.kojira.nosnya

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import okhttp3.Dns
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.IOException
import java.net.InetAddress
import java.net.Proxy
import java.net.UnknownHostException
import java.nio.ByteBuffer
import java.util.concurrent.TimeUnit

/**
 * Pictures of a notification (iOS PublicImage): https from public addresses only, no redirects,
 * cookies, cache or proxy, and little time and size. Not Coil, whose loader and caches belong to the app.
 */
object PushImages {
    private const val BYTES_MAX = 2L * 1024 * 1024
    private const val PIXELS_MAX = 12_000_000L
    private const val SECONDS_MAX = 4L

    private val client by lazy {
        OkHttpClient.Builder().followRedirects(false).followSslRedirects(false).proxy(Proxy.NO_PROXY)
            .callTimeout(SECONDS_MAX, TimeUnit.SECONDS)
            // it connects to exactly these addresses
            .dns(object : Dns {
                override fun lookup(hostname: String): List<InetAddress> =
                    Dns.SYSTEM.lookup(hostname).filter(PushRules::isPublic).ifEmpty { throw UnknownHostException(hostname) }
            })
            .build()
    }

    /** At most `side` pixels on the long side; null when it may not or cannot be loaded. Blocks. */
    fun load(value: String?, side: Int): Bitmap? {
        val url = PushRules.imageUrl(value) ?: return null
        val request = Request.Builder().url(url).header("Accept", "image/*").header("User-Agent", "nosnya/${BuildConfig.VERSION_NAME} (Android)").build()
        return try {
            client.newCall(request).execute().use { response ->
                val body = response.body
                if (response.code != 200 || body?.contentType()?.type != "image") return null
                val source = body.source()
                // more than allowed is there: not read further
                if (source.request(BYTES_MAX + 1)) return null
                decode(source.readByteArray(), side)
            }
        } catch (_: IOException) {
            null
        }
    }

    private fun decode(data: ByteArray, side: Int): Bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
        val (w, h) = info.size.width to info.size.height
        if (w.toLong() * h > PIXELS_MAX) throw IOException("too large")
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val k = side.toFloat() / maxOf(w, h)
        if (k < 1) decoder.setTargetSize(maxOf(1, (w * k).toInt()), maxOf(1, (h * k).toInt()))
    }
}
