package io.kojira.nosnya

import android.app.Application

class NosnyaApplication : Application() {
    lateinit var model: AppModel
        private set

    override fun onCreate() {
        super.onCreate()
        NativeInit.initTls(this)
        model = AppModel(filesDir.absolutePath)
    }
}
