package io.kojira.nosnya

import androidx.compose.ui.geometry.Offset
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Pen shapes of the photo editor (iOS InkBrush): speed and grain are baked into
 * plain lines, so nothing random happens when they are painted again.
 */
enum class InkBrush(val label: Int) {
    Round(R.string.brush_round), Pencil(R.string.brush_pencil), Marker(R.string.brush_marker),
    Ink(R.string.brush_ink), Air(R.string.brush_air), Crayon(R.string.brush_crayon);

    /** `times`: milliseconds of each point (the ink brush thins when fast) */
    fun lines(points: List<Offset>, times: List<Long>, color: Int, width: Float): List<InkLine> {
        val first = points.firstOrNull() ?: return emptyList()
        val out = mutableListOf<InkLine>()
        fun line(path: List<Offset>, size: Float, alpha: Float) {
            out.add(InkLine(color, maxOf(0.5f, (size * 2).roundToInt() / 2f), alpha, path, first = out.isEmpty()))
        }
        when (this) {
            Round -> line(points, width, 1f)
            Marker -> line(points, width * 2.5f, 0.38f)
            Air -> for (i in 12 downTo 1) {
                val radius = i / 12f
                line(points, width * 5 * radius, 0.08f * (1 - radius * radius) + 0.009f)
            }
            Ink -> {
                if (points.size == 1) line(points, width, 1f)
                var weight = 1f
                for (i in 1 until points.size) {
                    val a = points[i - 1]
                    val b = points[i]
                    val dt = if (times.size == points.size) maxOf(0.001f, (times[i] - times[i - 1]) / 1000f) else 1f / 60
                    val speed = hypot(b.x - a.x, b.y - a.y) / dt
                    weight = weight * 0.65f + 0.35f * (0.25f + 1.65f / (1 + speed / 420))
                    val taper = minOf(1f, (points.size - i) / minOf(7f, points.size * 0.35f))
                    line(listOf(a, b), width * weight * taper, 1f)
                }
            }
            Pencil, Crayon -> {
                val wax = this == Crayon
                val size = maxOf(1f, width * if (wax) 3f else 0.65f)
                line(points, size, if (wax) 0.32f else 0.45f)
                // pigment dashes by distance, leaving paper between them
                var seed = first.x.toRawBits() xor first.y.toRawBits() xor 0x61309d
                fun random(): Float {
                    seed = seed * 1664525 + 1013904223
                    return (seed ushr 8) / 16777216f
                }
                val spacing = maxOf(1.4f, size * 0.23f)
                var next = 0f
                var a = first
                for (b in points) {
                    val dx = b.x - a.x
                    val dy = b.y - a.y
                    val length = hypot(dx, dy)
                    while (next <= length && out.size < 8192) {
                        val t = next / maxOf(0.001f, length)
                        repeat(if (wax) 6 else 3) {
                            val angle = random() * 2 * PI.toFloat()
                            val r = sqrt(random()) * size * 0.5f
                            val x = a.x + dx * t + cos(angle) * r
                            val y = a.y + dy * t + sin(angle) * r
                            val grain = maxOf(0.5f, size * (0.07f + random() * 0.12f))
                            line(listOf(Offset(x, y), Offset(x + grain, y - grain * 0.65f)), grain, if (wax) 0.68f else 0.52f)
                        }
                        next += spacing
                    }
                    next -= length
                    a = b
                }
            }
        }
        return out
    }
}
