package io.kojira.nosnya

import androidx.compose.material3.Typography
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.em
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

/** Dark colours in use: the appearance setting, or the system's when it follows the system. */
val LocalDarkTheme = staticCompositionLocalOf { false }

/** Colours from the iOS Theme (light / dark pairs). */
object Theme {
    val accentLight = Color(0xFF4935BC)
    val accentDark = Color(0xFFAC9FFF)
    /** SwiftUI .orange */
    val warning = Color(0xFFFF9500)
    fun ok(dark: Boolean) = if (dark) Color(0xFF3DD68C) else Color(0xFF07683D)
    /** zap amber */
    fun zap(dark: Boolean) = if (dark) Color(0xFFFFB648) else Color(0xFF884700)
    fun accentBg(dark: Boolean) = if (dark) Color(0xFF2A2550) else Color(0xFFEBE8FF)
    /** my chat bubbles */
    val mine = Color(0xFF5B4BE0)
    /** SwiftUI .pink */
    val pink = Color(0xFFFF2D55)

    /**
     * Material type with each line as tall as its text (1.2× the size, as the system
     * font on iOS) instead of a fixed sp: rows shrink and grow with the text size setting.
     */
    val typography: Typography = Typography().run {
        fun TextStyle.fit() = copy(lineHeight = 1.2.em)
        Typography(
            displayLarge.fit(), displayMedium.fit(), displaySmall.fit(),
            headlineLarge.fit(), headlineMedium.fit(), headlineSmall.fit(),
            titleLarge.fit(), titleMedium.fit(), titleSmall.fit(),
            bodyLarge.fit(), bodyMedium.fit(), bodySmall.fit(),
            labelLarge.fit(), labelMedium.fit(), labelSmall.fit(),
        )
    }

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

/** Absolute time with seconds by default; relative is optional (iOS TimeFormat). */
object TimeFormat {
    fun string(ts: ULong, settings: Settings, now: Date = Date()): String =
        if (settings.relativeTime) relative(Date(ts.toLong() * 1000), now) else absolute(ts, settings, now)

    /** Always the clock time (time travel shows where it is). */
    fun absolute(ts: ULong, settings: Settings, now: Date = Date()): String {
        val d = Date(ts.toLong() * 1000)
        val a = Calendar.getInstance().apply { time = d }
        val b = Calendar.getInstance().apply { time = now }
        val sameYear = a.get(Calendar.YEAR) == b.get(Calendar.YEAR)
        val time = if (settings.use24h) {
            if (settings.showSeconds) "HH:mm:ss" else "HH:mm"
        } else {
            if (settings.showSeconds) "h:mm:ss a" else "h:mm a"
        }
        val pattern = when {
            sameYear && a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR) -> time
            sameYear -> "MM/dd $time"
            else -> "yyyy/MM/dd $time"
        }
        return SimpleDateFormat(pattern, Locale.getDefault()).format(d)
    }

    /** Full date and time (a channel may be years old). */
    fun dateTime(ts: ULong): String =
        java.text.DateFormat.getDateTimeInstance(java.text.DateFormat.MEDIUM, java.text.DateFormat.SHORT).format(Date(ts.toLong() * 1000))

    private fun relative(d: Date, now: Date): String {
        val s = ((now.time - d.time) / 1000).coerceAtLeast(0)
        val ja = Locale.getDefault().language == "ja"
        return when {
            s < 60 -> if (ja) "${s}秒前" else "${s}s ago"
            s < 3600 -> if (ja) "${s / 60}分前" else "${s / 60}m ago"
            s < 86400 -> if (ja) "${s / 3600}時間前" else "${s / 3600}h ago"
            else -> if (ja) "${s / 86400}日前" else "${s / 86400}d ago"
        }
    }
}
