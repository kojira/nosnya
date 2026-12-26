package io.kojira.nosnya

import android.content.Context
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Presentation
import androidx.media3.transformer.Composition
import androidx.media3.transformer.DefaultEncoderFactory
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.Effects
import androidx.media3.transformer.ExportException
import androidx.media3.transformer.ExportResult
import androidx.media3.transformer.Transformer
import androidx.media3.transformer.VideoEncoderSettings
import java.io.File
import java.util.UUID
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/**
 * Makes a picked video light enough to post (iOS VideoCompressor): H.264 MP4
 * with AAC sound, long side 720 (540 over 3 minutes), the bitrate lowered so
 * the file stays under 50 MB. Videos over 10 minutes are refused.
 */
object VideoCompressor {
    const val MAX_BYTES = 50L * 1024 * 1024
    const val MAX_SECONDS = 10 * 60.0

    class Result(val file: File, val poster: Bitmap?, val seconds: Double)
    class VideoException(message: String) : Exception(message)

    @OptIn(UnstableApi::class)
    suspend fun compress(context: Context, source: Uri): Result {
        val (seconds, poster, size) = withContext(Dispatchers.IO) { probe(context, source) }
        if (seconds <= 0) throw VideoException(context.getString(R.string.video_unreadable))
        if (seconds > MAX_SECONDS) throw VideoException(context.getString(R.string.video_too_long))
        val longSide = if (seconds > 180) 540 else 720
        val fitBits = MAX_BYTES * 8 * 0.9 / seconds - 128_000
        val videoBits = minOf(if (seconds > 180) 1_500_000.0 else 2_500_000.0, maxOf(400_000.0, fitBits)).toInt()
        // long side as above, even numbers for the encoder; the rotation is applied, so portrait stays upright
        val k = minOf(1.0, longSide.toDouble() / maxOf(size.first, size.second, 1))
        val w = (size.first * k / 2).toInt() * 2
        val h = (size.second * k / 2).toInt() * 2
        val out = File(context.cacheDir, "video-${UUID.randomUUID()}.mp4")
        val item = EditedMediaItem.Builder(MediaItem.fromUri(source))
            .setEffects(Effects(listOf(), listOf(Presentation.createForWidthAndHeight(w, h, Presentation.LAYOUT_SCALE_TO_FIT))))
            .build()
        val failure = withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                val transformer = Transformer.Builder(context)
                    .setVideoMimeType(MimeTypes.VIDEO_H264)
                    .setAudioMimeType(MimeTypes.AUDIO_AAC)
                    .setEncoderFactory(
                        DefaultEncoderFactory.Builder(context)
                            .setRequestedVideoEncoderSettings(VideoEncoderSettings.Builder().setBitrate(videoBits).build())
                            .build(),
                    )
                    .addListener(object : Transformer.Listener {
                        override fun onCompleted(composition: Composition, exportResult: ExportResult) { cont.resume(null) }
                        override fun onError(composition: Composition, exportResult: ExportResult, exportException: ExportException) {
                            cont.resume(exportException.message ?: exportException.errorCodeName)
                        }
                    })
                    .build()
                transformer.start(item, out.path)
                cont.invokeOnCancellation { transformer.cancel(); out.delete() }
            }
        }
        if (failure != null) {
            out.delete()
            throw VideoException(context.getString(R.string.video_conversion_failed, failure))
        }
        val bytes = out.length()
        if (bytes > MAX_BYTES) {
            out.delete()
            throw VideoException(context.getString(R.string.video_too_big, (bytes / 1024 / 1024).toString()))
        }
        return Result(out, poster, seconds)
    }

    private val NONE = Triple(0.0, null as Bitmap?, 0 to 0)

    /** Length in seconds (0 when unreadable or without a picture), the first frame and the upright size. */
    private fun probe(context: Context, source: Uri): Triple<Double, Bitmap?, Pair<Int, Int>> {
        val r = MediaMetadataRetriever()
        return try {
            r.setDataSource(context, source)
            if (r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_VIDEO) != "yes") return NONE
            fun int(key: Int) = r.extractMetadata(key)?.toIntOrNull() ?: 0
            val ms = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
            val w = int(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
            val h = int(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
            val turned = int(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION) % 180 != 0
            val frame = r.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 480, 480)
            Triple(ms / 1000.0, frame, if (turned) h to w else w to h)
        } catch (_: Exception) {
            NONE
        } finally {
            r.release()
        }
    }
}
