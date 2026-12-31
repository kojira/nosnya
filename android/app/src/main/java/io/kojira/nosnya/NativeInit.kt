package io.kojira.nosnya

import android.content.Context

/** JNI entry points of libnosnya_core that are not part of the UniFFI interface. */
object NativeInit {
    init {
        System.loadLibrary("nosnya_core")
    }

    /** Hands the app Context to rustls-platform-verifier; call once before the engine connects. */
    @JvmStatic
    external fun initTls(context: Context)
}
