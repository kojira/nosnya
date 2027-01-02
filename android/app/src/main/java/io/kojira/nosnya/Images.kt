package io.kojira.nosnya

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.Extras
import coil3.ImageLoader
import coil3.annotation.ExperimentalCoilApi
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.serviceLoaderEnabled
import coil3.decode.Decoder
import coil3.fetch.SourceFetchResult
import coil3.getExtra
import coil3.request.ImageRequest
import coil3.request.Options
import coil3.disk.DiskCache
import coil3.gif.AnimatedImageDecoder
import coil3.memory.MemoryCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import coil3.SingletonImageLoader
import coil3.toBitmap
import coil3.request.CachePolicy
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.size.Precision
import coil3.size.Scale
import java.util.concurrent.Executors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okio.Path.Companion.toOkioPath

/**
 * The app's Coil loader (iOS ImageLoader): memory and disk caches, and animated
 * GIF / WebP decoded by ImageDecoder (API 28+, our minSdk is 29), APNG by [ApngDecoder], SVG by the core,
 * data: URLs read from the string, first frames of videos by [VideoFrameFetcher].
 * Images decode at the size they are laid out at, into hardware bitmaps (Coil defaults).
 * Decoding runs on [DECODE_THREADS] threads of its own, not on Dispatchers.IO: every thread
 * that uploads a hardware bitmap keeps its own GL connection buffers (megabytes each, never
 * freed), so a scroll that decodes on dozens of IO threads grew the native heap by tens of MB.
 */
@OptIn(ExperimentalCoilApi::class)
fun imageLoader(context: Context): ImageLoader = ImageLoader.Builder(context)
    .decoderCoroutineContext(decodeDispatcher)
    // only the components below (coil-gif would add its animated decoder again, unwrapped)
    .serviceLoaderEnabled(false)
    .components {
        // with animations removed (Android's "reduce motion"), animated images show their first frame
        add(WhenAnimating(AnimatedImageDecoder.Factory()))
        add(WhenAnimating(ApngDecoder.Factory()))
        add(SvgDecoder.Factory())
        add(DataUrlMapper())
        add(DataUrlKeyer())
        add(DataUrlFetcher.Factory())
        add(VideoFrameKeyer())
        add(VideoFrameFetcher.Factory())
        // some image hosts (Wikimedia) refuse OkHttp's default User-Agent
        add(WaitForFile(OkHttpNetworkFetcherFactory(
            callFactory = { OkHttpClient.Builder().addInterceptor(userAgent).addInterceptor(refuseMissingFile).build() },
            cacheStrategy = { SkipKeptPlaceholders },
        )))
    }
    .memoryCache { MemoryCache.Builder().maxSizePercent(context, 0.15).build() }
    .diskCache { DiskCache.Builder().directory(context.cacheDir.resolve("images").toOkioPath()).maxSizeBytes(IMAGE_CACHE_MAX_BYTES).build() }
    .crossfade(false)
    .build()

/**
 * The picture cache's limit, the same as iOS (core disk_cache::IMAGE_CACHE_MAX, 300 MB).
 * Coil keeps it itself: its disk cache has its own journal, so it drops the least recently
 * used pictures when opened and after each write (the core's trim would delete files under it).
 */
private const val IMAGE_CACHE_MAX_BYTES = 300L * 1024 * 1024

/** Animated decoders only while the system animates (iOS stops AnimatedImage under Reduce Motion). */
private class WhenAnimating(private val animated: Decoder.Factory) : Decoder.Factory {
    override fun create(result: SourceFetchResult, options: Options, imageLoader: ImageLoader): Decoder? =
        if (ValueAnimator.areAnimatorsEnabled() && !options.getExtra(stillKey)) animated.create(result, options, imageLoader) else null
}

private val stillKey = Extras.Key(default = false)

/** Only the first frame of an animated picture (small pictures in rows and grids). */
fun ImageRequest.Builder.still(on: Boolean): ImageRequest.Builder = apply {
    if (on) {
        extras[stillKey] = true
        memoryCacheKeyExtra("still", "1")
    }
}

/**
 * The first frame of a picture as a bitmap that can be drawn on any Canvas (not a hardware one),
 * in its own shape, at most `maxPixel` on the long side; null when it cannot be read.
 */
suspend fun stillPicture(context: Context, url: String, maxPixel: Int): Bitmap? {
    val request = ImageRequest.Builder(context).data(url).size(maxPixel).scale(Scale.FIT).precision(Precision.INEXACT)
        .allowHardware(false).still(true).impatient()
        // kept by whoever asked, not also in the memory cache
        .memoryCachePolicy(CachePolicy.DISABLED).build()
    val read = (SingletonImageLoader.get(context).execute(request) as? SuccessResult)?.image?.toBitmap() ?: return null
    val k = maxPixel.toFloat() / maxOf(read.width, read.height)
    val picture = if (k >= 1) read else withContext(Dispatchers.Default) {
        Bitmap.createScaledBitmap(read, maxOf(1, (read.width * k).toInt()), maxOf(1, (read.height * k).toInt()), true)
    }
    // smooth also when drawn much smaller
    return picture.apply { setHasMipMap(true) }
}

private const val DECODE_THREADS = 2
val decodeDispatcher = Executors.newFixedThreadPool(DECODE_THREADS) { r -> Thread(r, "image-decode") }.asCoroutineDispatcher()

val userAgent = Interceptor { chain ->
    chain.proceed(chain.request().newBuilder().header("User-Agent", "nosnya/${BuildConfig.VERSION_NAME} (Android)").build())
}

/** Fixed-size square image cut to `shape`; the placeholder shows until (or unless) it loads (iOS RemoteImage). */
@Composable
fun RemoteImage(url: String?, size: Dp, shape: Shape, placeholder: @Composable () -> Unit) {
    Box(Modifier.size(size).clip(shape), contentAlignment = Alignment.Center) {
        if (url.isNullOrEmpty()) {
            placeholder()
        } else {
            // not SubcomposeAsyncImage: a subcomposition per icon is slow in a scrolling list
            var loaded by remember(url) { mutableStateOf(false) }
            if (!loaded) placeholder()
            AsyncImage(
                model = url,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.size(size),
                onState = { loaded = it is AsyncImagePainter.State.Success },
            )
        }
    }
}

/** Initial on a tinted square: the placeholder of channel icons. */
@Composable
fun InitialTile(name: String, tint: Color, size: Dp, alpha: Float = 0.22f) {
    Box(Modifier.size(size).background(tint.copy(alpha = alpha)), contentAlignment = Alignment.Center) {
        Text(name.take(1), color = tint, fontSize = (size.value * 0.42f).sp, fontWeight = FontWeight.Bold)
    }
}

/** A person's round icon; the initial on their colour while it loads. */
@Composable
fun Avatar(url: String?, key: String, name: String, size: Dp, dark: Boolean) {
    RemoteImage(url, size, CircleShape) {
        Box(Modifier.size(size).background(Theme.colorFor(key, dark)), contentAlignment = Alignment.Center) {
            Text(name.take(1), color = Color.White, fontSize = (size.value * 0.4f).sp, fontWeight = FontWeight.Bold)
        }
    }
}

/** Makes a person's icon open their profile, and says so to TalkBack. `onLongClick`: what a long press on the row around it does. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Modifier.opensProfile(name: String, onLongClick: (() -> Unit)? = null, open: () -> Unit): Modifier {
    val label = stringResource(R.string.profile_of, name)
    return clip(CircleShape).combinedClickable(role = Role.Button, onLongClick = onLongClick, onClick = open).semantics { contentDescription = label }
}

/** Channel icon (rounded square), initial and colour when it has none. */
@Composable
fun ChannelIcon(url: String?, id: String, name: String, size: Dp, dark: Boolean) {
    RemoteImage(url, size, RoundedCornerShape(size * 0.29f)) {
        InitialTile(name, Theme.colorFor(id, dark), size)
    }
}

val ThumbnailShape = RoundedCornerShape(10.dp)
