package io.kojira.nosnya

import android.content.Intent

/**
 * Launch options for checks on an emulator, as the iOS UI test hooks
 * (-testRelays, -resetLogin). Read from the launch intent of debug builds only:
 *   adb shell am start -n io.kojira.nosnya/.MainActivity --es testRelays ws://10.0.2.2:10547 --ez resetLogin true
 *     --es testBlossom http://10.0.2.2:3999
 */
class TestHooks(
    /** use these relays only (cluster off) */
    val relays: List<String>?,
    /** forget the stored account before restoring it */
    val resetLogin: Boolean,
    /** upload photos here (a local Blossom server) */
    val blossom: String? = null,
) {
    companion object {
        fun from(intent: Intent?): TestHooks {
            if (!BuildConfig.DEBUG || intent == null) return TestHooks(null, false)
            val relays = intent.getStringExtra("testRelays")?.split(",")?.map { it.trim() }?.filter { it.isNotEmpty() }
            return TestHooks(relays?.takeIf { it.isNotEmpty() }, intent.getBooleanExtra("resetLogin", false), intent.getStringExtra("testBlossom"))
        }
    }
}
