package io.kojira.nosnya

import android.content.res.Resources
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.NumberFormat
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.temporal.WeekFields
import kotlin.math.sqrt
import uniffi.nosnya_core.StatsBar
import uniffi.nosnya_core.StatsPeriod

/** The axes have no room to grow further; every bar is read aloud with its date. */
private const val AXIS_TEXT_MAX = 1.3f
private const val DAYS = 7
private const val HOURS = 24

@Composable
private fun WithAxisText(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(AXIS_TEXT_MAX)), content = content)
}

/** The distance of the lines: 1, 2 or 5 and zeros, so that two of them reach `most`. */
private fun lineStep(most: Int): Int {
    var ten = 1
    while (true) {
        for (n in intArrayOf(1, 2, 5)) if (2L * n * ten >= most) return n * ten
        ten *= 10
    }
}

/** Bars next to each other where posts may be missing, in one piece. */
private fun missingRuns(bars: List<StatsBar>): List<IntRange> {
    val runs = mutableListOf<IntRange>()
    bars.forEachIndexed { i, b ->
        if (!b.missing) return@forEachIndexed
        val last = runs.lastOrNull()
        if (last != null && last.last == i - 1) runs[runs.lastIndex] = last.first..i else runs += i..i
    }
    return runs
}

/** A date of the calendar, not a moment: no time zone here. */
private fun dateOf(b: StatsBar): LocalDate = LocalDate.of(b.year, b.month.toInt(), b.day.toInt())

/** Posts per day, week or month. */
@Composable
fun StatsBars(bars: List<StatsBar>, period: StatsPeriod) = WithAxisText {
    val measurer = rememberTextMeasurer()
    val style = TextStyle(fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant).tabular()
    val accent = MaterialTheme.colorScheme.primary
    val line = MaterialTheme.colorScheme.outlineVariant
    val grey = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.14f)
    val runs = remember(bars) { missingRuns(bars) }
    val most = remember(bars) { bars.maxOf { it.count }.toInt().coerceAtLeast(1) }
    val step = lineStep(most)
    val top = (most + step - 1) / step * step
    val lines = remember(top, step, style, measurer) {
        val format = NumberFormat.getIntegerInstance(appLocale)
        (0..top step step).map { it to measurer.measure(format.format(it), style) }
    }
    val dates = remember(bars, period, style, measurer) {
        val format = statsFormat(if (period == StatsPeriod.ALL) "yM" else "Md")
        val n = minOf(4, bars.size)
        List(n) { i -> (2 * i + 1) * bars.size / (2 * n) }.map { it to measurer.measure(format.format(dateOf(bars[it])), style) }
    }
    val density = LocalDensity.current
    val numbersWidth = with(density) { lines.maxOf { it.second.size.width }.toDp() } + 6.dp
    val textHeight = with(density) { lines.first().second.size.height.toDp() }
    Box(Modifier.fillMaxWidth().height(150.dp)) {
        Canvas(Modifier.fillMaxSize()) {
            val half = textHeight.toPx() / 2
            val width = size.width - numbersWidth.toPx()
            val floor = size.height - textHeight.toPx() - 4.dp.toPx()
            val height = floor - half
            val slot = width / bars.size
            // grey where posts may be missing: not the same as none
            for (r in runs) drawRect(grey, Offset(r.first * slot, half), Size((r.last - r.first + 1) * slot, height))
            for ((n, text) in lines) {
                val y = floor - height * n / top
                drawLine(line, Offset(0f, y), Offset(width, y), 0.5.dp.toPx())
                drawText(text, topLeft = Offset(width + 6.dp.toPx(), y - half))
            }
            bars.forEachIndexed { i, b ->
                if (b.count == 0u) return@forEachIndexed
                val h = height * b.count.toInt() / top
                drawRoundRect(accent, Offset((i + 0.1f) * slot, floor - h), Size(slot * 0.8f, h), CornerRadius(minOf(2.dp.toPx(), slot * 0.2f)))
            }
            for ((i, text) in dates) {
                val x = ((i + 0.5f) * slot - text.size.width / 2f).coerceIn(0f, maxOf(0f, size.width - text.size.width))
                drawText(text, topLeft = Offset(x, floor + 4.dp.toPx()))
            }
        }
        SpokenBars(bars, period, Modifier.fillMaxSize().padding(end = numbersWidth, bottom = textHeight + 4.dp))
    }
}

/** One element per bar for TalkBack, over the drawing. */
@Composable
private fun SpokenBars(bars: List<StatsBar>, period: StatsPeriod, modifier: Modifier) {
    val missing = stringResource(R.string.stats_missing)
    val spoken = remember(bars, period, missing) {
        val format = statsFormat(when (period) { StatsPeriod.MONTH -> "MMMMd"; StatsPeriod.YEAR -> "yMMMMd"; StatsPeriod.ALL -> "yMMMM" })
        bars.map { b -> format.format(dateOf(b)) + ", " + b.count + if (b.missing) ", $missing" else "" }
    }
    Row(modifier) {
        for (s in spoken) Box(Modifier.weight(1f).fillMaxHeight().semantics { contentDescription = s })
    }
}

/** Weekday × hour, Sunday 0:00 first. The size of a square tells the number as well as its colour. */
@Composable
fun StatsHours(hours: List<UInt>) {
    // the week begins as it does in the region of the device
    val first = remember { WeekFields.of(Resources.getSystem().configuration.locales[0]).firstDayOfWeek }
    val days = remember(first) { List(DAYS) { first.plus(it.toLong()) } }
    val top = remember(hours) { hours.indices.maxBy { hours[it] } }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        HoursGrid(hours, days)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            val secondary = MaterialTheme.colorScheme.onSurfaceVariant
            Icon(Ph.CrownFill, null, Modifier.size(16.dp), tint = secondary)
            val day = fullName(DayOfWeek.SUNDAY.plus((top / HOURS).toLong()))
            Text(stringResource(R.string.stats_busiest, day, (top % HOURS).toString()), style = MaterialTheme.typography.bodySmall, color = secondary)
        }
    }
}

private fun fullName(day: DayOfWeek): String = day.getDisplayName(java.time.format.TextStyle.FULL, appLocale)

@Composable
private fun HoursGrid(hours: List<UInt>, days: List<DayOfWeek>) = WithAxisText {
    val measurer = rememberTextMeasurer()
    val style = TextStyle(fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant).tabular()
    val names = remember(days, style, measurer) { days.map { measurer.measure(it.getDisplayName(java.time.format.TextStyle.NARROW, appLocale), style) } }
    val clock = remember(style, measurer) { (0 until HOURS step 6).map { it to measurer.measure(it.toString(), style) } }
    val accent = MaterialTheme.colorScheme.primary
    val empty = MaterialTheme.colorScheme.surfaceContainerHighest
    val most = remember(hours) { hours.max().toInt().coerceAtLeast(1) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val density = LocalDensity.current
        val left = with(density) { names.maxOf { it.size.width }.toDp() } + 6.dp
        val step = (maxWidth - left) / HOURS
        val below = with(density) { clock.first().second.size.height.toDp() } + 2.dp
        // one drawing: 168 elements would take megabytes
        Canvas(Modifier.fillMaxWidth().height(step * DAYS + below)) {
            val cell = step.toPx()
            val x0 = left.toPx()
            val side = cell - 2.dp.toPx()
            val corner = CornerRadius(2.dp.toPx())
            days.forEachIndexed { row, day ->
                val y = row * cell
                val name = names[row]
                drawText(name, topLeft = Offset((x0 - 6.dp.toPx() - name.size.width) / 2, y + (side - name.size.height) / 2))
                for (h in 0 until HOURS) {
                    val x = x0 + h * cell
                    drawRoundRect(empty, Offset(x, y), Size(side, side), corner)
                    val share = hours[day.value % DAYS * HOURS + h].toFloat() / most
                    if (share <= 0f) continue
                    val inset = side * (0.55f - 0.55f * sqrt(share)) / 2
                    drawRoundRect(accent, Offset(x + inset, y + inset), Size(side - 2 * inset, side - 2 * inset), corner, alpha = 0.35f + 0.65f * share)
                }
            }
            for ((h, text) in clock) drawText(text, topLeft = Offset(x0 + h * cell, DAYS * cell + 2.dp.toPx()))
        }
        Column { for (day in days) SpokenDay(day, hours, Modifier.fillMaxWidth().height(step)) }
    }
}

/** One weekday for TalkBack, over its row of the drawing. */
@Composable
private fun SpokenDay(day: DayOfWeek, hours: List<UInt>, modifier: Modifier) {
    val from = day.value % DAYS * HOURS
    val row = hours.subList(from, from + HOURS)
    val total = row.sum()
    val spoken = if (total == 0u) fullName(day) + " 0"
    else stringResource(R.string.stats_weekday, fullName(day), total.toString(), row.indices.maxBy { row[it] }.toString())
    Box(modifier.semantics { contentDescription = spoken })
}
