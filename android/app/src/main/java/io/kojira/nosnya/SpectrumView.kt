package io.kojira.nosnya

import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/**
 * The levels of what plays, in one of six looks (iOS SpectrumView): 30 fps while playing,
 * 8 fps while idle. A tap plays / stops; a sideways swipe or the menu changes the look.
 */
@Composable
fun SpectrumView(active: Boolean, modifier: Modifier = Modifier, toggle: () -> Unit) {
    val prefs = LocalContext.current.getSharedPreferences("song", Context.MODE_PRIVATE)
    var effect by remember { mutableStateOf(SpectrumEffect.of(prefs.getString(KEY, null))) }
    val scene = remember { SpectrumScene() }
    val palette = SpectrumPalette(LocalDarkTheme.current)
    var redraw by remember { mutableIntStateOf(0) }
    var menu by remember { mutableStateOf(false) }
    LaunchedEffect(active) { while (true) { redraw++; delay(if (active) 33 else 125) } }
    fun choose(e: SpectrumEffect) { effect = e; prefs.edit().putString(KEY, e.key).apply() }
    Box(modifier.clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh)) {
        var dragged = 0f
        Canvas(Modifier.fillMaxSize().clickable(onClick = toggle).pointerInput(Unit) {
            detectHorizontalDragGestures(onDragStart = { dragged = 0f }, onDragEnd = {
                if (kotlin.math.abs(dragged) > 24 * density) {
                    val all = SpectrumEffect.entries
                    choose(all[(effect.ordinal + (if (dragged < 0) 1 else -1) + all.size) % all.size])
                }
            }) { _, dx -> dragged += dx }
        }) {
            if (redraw < 0) return@Canvas
            val now = SongSpectrum.uptime()
            val levels = if (active) SongPlayer.spectrum.levels(now) else FloatArray(0)
            val frame = scene.step(levels, active, effect, now)
            // the iOS sizes are points: draw in dp
            drawIntoCanvas {
                val c = it.nativeCanvas
                c.save(); c.scale(density, density)
                SpectrumDraw.draw(effect, frame, c, size.width / density, size.height / density, palette)
                c.restore()
            }
        }
        Box(Modifier.align(Alignment.TopEnd)) {
            IconButton({ menu = true }) { Icon(Icons.Outlined.AutoAwesome, stringResource(R.string.effect), tint = MaterialTheme.colorScheme.onSurfaceVariant) }
            DropdownMenu(menu, { menu = false }) {
                SpectrumEffect.entries.forEach { e ->
                    DropdownMenuItem({ Text((if (e == effect) "✓ " else "") + stringResource(e.label)) }, { menu = false; choose(e) })
                }
            }
        }
    }
}

private const val KEY = "songSpectrumEffect"
