package io.kojira.nosnya

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import coil3.Extras
import coil3.SingletonImageLoader
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import java.util.concurrent.Executors
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okio.Buffer
import uniffi.nosnya_core.OpenedSvg

/** On requests of [OpenedImage]: an SVG is drawn at most [FIRST_PX] wide or high; [openedSvg] draws the sharp one. */
val OPENED_FULL_SCREEN = Extras.Key(default = false)
const val FIRST_PX = 1024
private const val SHARP_PX = 2048

/**
 * One picture full screen (iOS ZoomPage), fitted into `modifier`. An SVG shows a smaller
 * drawing first, then a sharp one in the same place. `shown`: this is the page being
 * looked at; only that one is drawn sharp and keeps the large bitmap.
 */
@Composable
fun OpenedImage(url: String, shown: Boolean, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    // null: the first picture is still loading
    var first by remember(url) { mutableStateOf<Boolean?>(null) }
    var sharp by remember(url) { mutableStateOf<ImageBitmap?>(null) }
    var gaveUp by remember(url) { mutableStateOf(false) }
    val loaded = first != null
    LaunchedEffect(url, shown, loaded) {
        sharp = null
        if (!shown || !loaded) return@LaunchedEffect
        sharp = openedSvg(context, url)?.asImageBitmap()
        gaveUp = sharp == null
    }
    // its own place in the memory cache: lists keep their small picture
    val request = remember(url) {
        ImageRequest.Builder(context).data(url).memoryCacheKeyExtra("opened", "1").apply { extras[OPENED_FULL_SCREEN] = true }.build()
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        AsyncImage(
            request, null, Modifier.fillMaxSize().drawWithContent { if (sharp == null) drawContent() }, contentScale = ContentScale.Fit,
            onState = {
                if (it is AsyncImagePainter.State.Success) first = true
                // even when it cannot be drawn quickly: `openedSvg` has more time
                if (it is AsyncImagePainter.State.Error) first = false
            },
        )
        sharp?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
        if (first != true && sharp == null && !gaveUp) CircularProgressIndicator(color = Color.White)
    }
}

/** one opened picture is drawn at a time, away from the threads lists load on */
private val drawingThread = Executors.newSingleThreadExecutor { r -> Thread(r, "opened-svg") }

/**
 * The sharp picture of an SVG the user opened full screen, once Coil has its file (iOS
 * ImageLoader.openedSVG). May take seconds; stops when the caller is cancelled. Null when
 * it is not an SVG. Not cached: the bitmap is large and goes when the viewer closes.
 */
private suspend fun openedSvg(context: Context, url: String): Bitmap? {
    val drawn = suspendCancellableCoroutine<Bitmap?> { c ->
        val drawing = Drawing()
        c.invokeOnCancellation { drawing.cancel() }
        drawingThread.execute {
            c.resume(drawing.use { if (c.isActive) runCatching { svgFile(context, url)?.let(it::render) }.getOrNull() else null })
        }
    } ?: return null
    // ready for the screen, so that showing it does not hold up a gesture
    return withContext(decodeDispatcher) { drawn.copy(Bitmap.Config.HARDWARE, false)?.also { drawn.recycle() } ?: drawn }
}

/** The core's drawing, closed once it has ended; cancelling may come at any time, also after that. */
private class Drawing : AutoCloseable {
    private val core = OpenedSvg()
    private var closed = false

    fun render(svg: ByteArray): Bitmap? = core.render(svg, SHARP_PX.toUInt())?.toBitmap()

    @Synchronized fun cancel() { if (!closed) core.cancel() }

    @Synchronized override fun close() { closed = true; core.close() }
}

/** The file of an SVG picture: from the `data:` URL, else from Coil's disk cache. */
private fun svgFile(context: Context, url: String): ByteArray? {
    if (url.startsWith("data:")) return dataUrlBytes(url)?.takeIf { isSvg(Buffer().write(it)) }
    val cache = SingletonImageLoader.get(context).diskCache ?: return null
    return cache.openSnapshot(url)?.use { file ->
        cache.fileSystem.read(file.data) { if (isSvg(this)) readByteArray() else null }
    }
}
