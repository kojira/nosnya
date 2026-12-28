package io.kojira.nosnya

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader

class NosnyaApplication : Application(), SingletonImageLoader.Factory {
    lateinit var model: AppModel
        private set

    override fun onCreate() {
        super.onCreate()
        NativeInit.initTls(this)
        DrawDrafts.init(this)
        StudioDraft.init(this)
        PaletteBook.init(this)
        AttachmentTray.deleteLeftovers(this)
        MediaSaver.deleteLeftovers(this)
        model = AppModel(this)
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader = imageLoader(context)
}
