package io.kojira.nosnya

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Observer

/** Bridges Rust change notifications to Compose (as ChangeRelay on iOS). Rust batches them (100 ms). */
class ChangeRelay(private val onChange: () -> Unit) : Observer {
    override fun changed() = onChange()
}

/** The single app model: one engine for the process, read without a login. */
class AppModel(dataDir: String) {
    val engine = Engine(dataDir)

    /** bumped on every change notification; screens reload when it moves */
    var tick by mutableIntStateOf(0)
        private set

    init {
        val main = Handler(Looper.getMainLooper())
        engine.setObserver(ChangeRelay { main.post { tick += 1 } })
        engine.start()
    }
}
