package io.kojira.nosnya

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotateRad
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.random.Random

private const val DURATION = 5.5f

private val PALETTE = listOf(
    Color(1.00f, 0.62f, 0.70f), Color(1.00f, 0.80f, 0.40f), Color(0.55f, 0.80f, 1.00f), Color(0.70f, 0.62f, 1.00f),
    Color(0.50f, 0.88f, 0.70f), Color(1.00f, 0.70f, 0.45f), Color(0.95f, 0.95f, 0.95f),
)
private val INK = Color(0.18f, 0.16f, 0.24f)
private val NOSE = Color(1f, 0.5f, 0.6f)

/** One balloon: x across (0…1), seconds before it starts, screens per second, size (dp), sway phase, expression. */
private class BalloonCat(val x: Float, val delay: Float, val speed: Float, val size: Float, val color: Color, val sway: Float, val face: Int)

/**
 * Birthday celebration: cat-face balloons float up the screen, drawn on a Canvas,
 * about 5.5 seconds, taking no touches (iOS BirthdayCats).
 */
@Composable
fun BirthdayCats(modifier: Modifier = Modifier) {
    val cats = remember {
        List(24) { i ->
            BalloonCat(
                x = Random.nextFloat() * 0.88f + 0.06f, delay = i * 0.12f + Random.nextFloat() * 0.3f,
                speed = Random.nextFloat() * 0.14f + 0.28f, size = Random.nextFloat() * 24f + 38f,
                color = PALETTE[i % PALETTE.size], sway = Random.nextFloat() * 6.28f, face = Random.nextInt(3),
            )
        }
    }
    val time = remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) {
        val start = withFrameNanos { it }
        while (time.floatValue < DURATION) withFrameNanos { time.floatValue = (it - start) / 1e9f }
    }
    val density = LocalDensity.current.density
    Canvas(modifier.fillMaxSize()) {
        val t = time.floatValue
        val fade = min(1f, max(0f, (DURATION - t) / 0.8f))
        for (c in cats) {
            val lt = t - c.delay
            if (lt <= 0f) continue
            val s = c.size * density
            val y = size.height + s * 1.6f - lt * c.speed * size.height
            if (y <= -s * 3) continue
            val x = c.x * size.width + sin(lt * 2.1f + c.sway) * 18 * density
            drawCat(Offset(x, y), s, c.color, c.face, sin(lt * 1.7f + c.sway) * 0.12f, fade)
        }
    }
}

/** A cat-face balloon: round head with ears, face, and a string. */
private fun DrawScope.drawCat(p: Offset, s: Float, color: Color, face: Int, tilt: Float, alpha: Float) {
    val string = Path().apply {
        moveTo(p.x, p.y + s * 0.5f)
        cubicTo(p.x - 8, p.y + s * 0.85f, p.x + 10, p.y + s * 1.15f, p.x + 4, p.y + s * 1.5f)
    }
    drawPath(string, Color.White.copy(alpha = 0.55f), alpha = alpha, style = Stroke(1.2f * density))
    translate(p.x, p.y) {
        rotateRad(tilt, pivot = Offset.Zero) {
            for (side in listOf(-1f, 1f)) {
                val ear = Path().apply {
                    moveTo(side * s * 0.42f, -s * 0.15f); lineTo(side * s * 0.36f, -s * 0.62f); lineTo(side * s * 0.08f, -s * 0.40f); close()
                }
                drawPath(ear, color, alpha = alpha)
            }
            drawOval(color, Offset(-s / 2, -s * 0.46f), Size(s, s * 0.92f), alpha = alpha)
            drawOval(Color.White.copy(alpha = 0.5f), Offset(-s * 0.30f, -s * 0.32f), Size(s * 0.16f, s * 0.10f), alpha = alpha)
            for (side in listOf(-1f, 1f)) {
                val cx = side * s * 0.19f
                val cy = -s * 0.02f
                if (face == 1) {
                    drawOval(INK, Offset(cx - s * 0.05f, cy - s * 0.06f), Size(s * 0.10f, s * 0.12f), alpha = alpha)
                } else {
                    // happy closed eyes ^ ^
                    val eye = Path().apply { moveTo(cx - s * 0.08f, cy + s * 0.03f); quadraticTo(cx, cy - s * 0.08f, cx + s * 0.08f, cy + s * 0.03f) }
                    drawPath(eye, INK, alpha = alpha, style = Stroke(max(1.5f * density, s * 0.05f), cap = StrokeCap.Round))
                }
            }
            // nose + ω mouth
            val mouth = Path().apply {
                moveTo(-s * 0.12f, s * 0.16f)
                quadraticTo(-s * 0.06f, s * 0.25f, 0f, s * 0.15f)
                quadraticTo(s * 0.06f, s * 0.25f, s * 0.12f, s * 0.16f)
            }
            drawPath(mouth, INK, alpha = alpha, style = Stroke(max(1.3f * density, s * 0.04f), cap = StrokeCap.Round))
            drawOval(NOSE, Offset(-s * 0.035f, s * 0.09f), Size(s * 0.07f, s * 0.05f), alpha = alpha)
            for (side in listOf(-1f, 1f)) {
                for (k in listOf(-1f, 1f)) {
                    drawLine(INK.copy(alpha = 0.5f), Offset(side * s * 0.28f, s * 0.12f + k * s * 0.03f), Offset(side * s * 0.50f, s * 0.10f + k * s * 0.07f), strokeWidth = density, alpha = alpha)
                }
            }
        }
    }
}
