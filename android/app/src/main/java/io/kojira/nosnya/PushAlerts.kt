package io.kojira.nosnya

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Shader
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.graphics.createBitmap
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** The notifications on the phone (iOS draws them itself; its NotificationService adds the pictures). */
object PushAlerts {
    private const val CHANNEL = "push"
    private const val PICTURE_PX = 1000
    private const val AVATAR_PX = 144
    private const val PICTURES_SECONDS = 5L
    /** the system drops new ones over 50 */
    private const val SHOWN_MAX = 40

    private const val EVENT = "pushEvent"
    private const val ROOM = "pushRoom"
    private const val TAP = "pushTap"
    private const val PROOF = "pushProof"

    private val loading = Executors.newFixedThreadPool(2) { r -> Thread(r, "push-image") }
    private val drawing = Executors.newSingleThreadExecutor { r -> Thread(r, "push-alert") }

    private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

    private fun words(context: Context) = MainActivity.localized(context, Settings(context).language)

    /** Also renames it after the language changed. */
    fun createChannel(context: Context) {
        val channel = NotificationChannel(CHANNEL, words(context).getString(R.string.push_channel), NotificationManager.IMPORTANCE_HIGH)
        channel.setShowBadge(false)
        manager(context).createNotificationChannel(channel)
    }

    /** Neither the app's notifications nor this kind of them were turned off in the system settings. */
    fun allowed(context: Context): Boolean = NotificationManagerCompat.from(context).areNotificationsEnabled() &&
        manager(context).getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE

    fun clear(context: Context) = manager(context).cancelAll()

    /** The text at once; the pictures are added without another sound when they come in time. */
    fun show(context: Context, data: JSONObject) {
        val alert = data.optJSONObject("aps") ?: return
        val parts = alert.optJSONObject("alert")
        val body = (if (parts != null) parts.text("body") else alert.text("alert")) ?: return
        val media = data.optJSONObject("media")
        val event = data.text("event")?.takeIf(PushRules::isId)
        createChannel(context)
        val title = media?.text("name") ?: parts?.text("title") ?: words(context).getString(R.string.app_name)
        // the same message twice is one; two reactions to a post are two
        val tag = event ?: "notice"
        val id = (title + body).hashCode()
        val intent = Intent(context, MainActivity::class.java)
            .setFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .setIdentifier("$tag:$id")
            .putExtra(EVENT, event).putExtra(ROOM, data.text("channel")).putExtra(PROOF, data.text("revision")).putExtra(TAP, UUID.randomUUID().toString())
        val builder = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setColor(context.getColor(R.color.notification))
            .setContentTitle(title).setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setCategory(if (event == null) NotificationCompat.CATEGORY_STATUS else NotificationCompat.CATEGORY_SOCIAL)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            // each its own: from the fourth on the system bundles those without a group, and a tap on that only starts the app
            .setGroup("$tag:$id")
            .setAutoCancel(true).setOnlyAlertOnce(true)
        val manager = manager(context)
        val shown = manager.activeNotifications
        if (shown.size >= SHOWN_MAX) shown.minByOrNull { it.postTime }?.let { manager.cancel(it.tag, it.id) }
        manager.notify(tag, id, builder.build())

        val avatar = media?.text("avatar")
        val picture = media?.text("image")
        if (avatar == null && picture == null) return
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(PICTURES_SECONDS)
        val loads = listOf(avatar to AVATAR_PX, picture to PICTURE_PX).map { (url, side) -> loading.submit<Bitmap?> { PushImages.load(url, side) } }
        drawing.execute {
            val (face, photo) = loads.map { load ->
                runCatching { load.get(maxOf(0, end - System.nanoTime()), TimeUnit.NANOSECONDS) }.onFailure { load.cancel(true) }.getOrNull()
            }
            if (face == null && photo == null) return@execute
            face?.let { builder.setLargeIcon(round(it)) }
            photo?.let { builder.setStyle(NotificationCompat.BigPictureStyle().bigPicture(it).setSummaryText(body)) }
            // opened or swiped away meanwhile: it does not come back
            if (manager.activeNotifications.any { it.tag == tag && it.id == id }) manager.notify(tag, id, builder.build())
        }
    }

    private fun round(source: Bitmap): Bitmap {
        val side = minOf(source.width, source.height)
        val out = createBitmap(side, side)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.shader = BitmapShader(source, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
        Canvas(out).apply {
            translate((side - source.width) / 2f, (side - source.height) / 2f)
            drawCircle(source.width / 2f, source.height / 2f, side / 2f, paint)
        }
        return out
    }

    /** A tap on a notification; any app can start the activity, so [PushNotifications.open] checks it. */
    fun opened(intent: Intent, push: PushNotifications) {
        val event = intent.getStringExtra(EVENT) ?: return
        push.open(event, intent.getStringExtra(ROOM), intent.getStringExtra(PROOF), intent.getStringExtra(TAP))
    }
}
