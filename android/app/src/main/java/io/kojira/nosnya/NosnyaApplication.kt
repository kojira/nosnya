package io.kojira.nosnya

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader

class NosnyaApplication : Application(), SingletonImageLoader.Factory {
    /** Made by the first activity: a push message may start the process, and needs neither the core nor its database. */
    private val made = lazy {
        NativeInit.initTls(this)
        DrawDrafts.init(this)
        StudioDraft.init(this)
        PaletteBook.init(this)
        AttachmentTray.deleteLeftovers(this)
        MediaSaver.deleteLeftovers(this)
        AppModel(this)
    }
    val model: AppModel by made

    /** null while only a message runs in this process, not the app */
    val push: PushNotifications? get() = if (made.isInitialized()) model.push else null

    override fun newImageLoader(context: PlatformContext): ImageLoader = imageLoader(context)
}
