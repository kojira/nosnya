package io.kojira.nosnya

import androidx.compose.ui.graphics.Color
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

/** Colours from the iOS Theme (light / dark pairs). */
object Theme {
    val accentLight = Color(0xFF4935BC)
    val accentDark = Color(0xFFAC9FFF)
    /** SwiftUI .orange */
    val warning = Color(0xFFFF9500)
    fun ok(dark: Boolean) = if (dark) Color(0xFF3DD68C) else Color(0xFF07683D)

    private val paletteLight = listOf(
        Color(0xFF9C410E), Color(0xFF07683D), Color(0xFF254DAD), Color(0xFF982C75),
        Color(0xFF795600), Color(0xFF00626A), Color(0xFF5646AC),
    )
    private val paletteDark = listOf(
        Color(0xFFFF9C6E), Color(0xFF3DD68C), Color(0xFF80A3FF), Color(0xFFDB73B8),
        Color(0xFFFFCC59), Color(0xFF61D1DB), Color(0xFFB3A8FF),
    )

    /** Stable colour per id for names and avatars (FNV-1a over the first 16 bytes, as on iOS). */
    fun colorFor(key: String, dark: Boolean): Color {
        var h = 2166136261u
        for (b in key.toByteArray().take(16)) h = (h xor b.toUByte().toUInt()) * 16777619u
        val palette = if (dark) paletteDark else paletteLight
        return palette[(h % palette.size.toUInt()).toInt()]
    }
}

/** Absolute time with seconds (the iOS default): today HH:mm:ss, this year MM/dd, else yyyy/MM/dd. */
object TimeFormat {
    fun string(ts: ULong, now: Date = Date()): String {
        val d = Date(ts.toLong() * 1000)
        val a = Calendar.getInstance().apply { time = d }
        val b = Calendar.getInstance().apply { time = now }
        val sameYear = a.get(Calendar.YEAR) == b.get(Calendar.YEAR)
        val pattern = when {
            sameYear && a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR) -> "HH:mm:ss"
            sameYear -> "MM/dd HH:mm:ss"
            else -> "yyyy/MM/dd HH:mm:ss"
        }
        return SimpleDateFormat(pattern, Locale.getDefault()).format(d)
    }
}
