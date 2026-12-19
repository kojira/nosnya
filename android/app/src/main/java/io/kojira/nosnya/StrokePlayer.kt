package io.kojira.nosnya

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.delay
import uniffi.nosnya_core.Drawing

/** The drawing redrawn in stroke order, with a scrubber and speed (iOS StrokePlayer). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StrokePlayer(drawing: Drawing, close: () -> Unit) {
    val total = remember(drawing) { DrawRender.steps(drawing) }
    var pos by remember { mutableDoubleStateOf(0.0) }
    var playing by remember { mutableStateOf(false) }
    var seconds by remember { mutableDoubleStateOf(4.0) }
    // bumped to restart (or stop) the playing loop
    var run by remember { mutableIntStateOf(0) }
    fun toggle() {
        if (playing) { playing = false; run++; return }
        if (total <= 0) return
        if (pos >= total) pos = 0.0
        playing = true
        run++
    }
    LaunchedEffect(Unit) { toggle() }
    LaunchedEffect(run) {
        if (!playing) return@LaunchedEffect
        // 30 frames a second; "one stroke at a time" takes 0.6 s per stroke, else the whole drawing in `seconds`
        val start = pos
        val n = total - start
        val duration = if (seconds == 0.0) n * 0.6 else seconds * n / total
        val frames = max(1, (duration * 30).toInt())
        for (f in 1..frames) {
            delay(33)
            pos = start + n * f / frames
        }
        playing = false
    }
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.replay_strokes), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                TextButton(close) { Text(stringResource(R.string.close)) }
            }
            val step = pos.toInt()
            val partial = (pos - floor(pos)).toFloat()
            Canvas(
                Modifier.fillMaxWidth().aspectRatio(drawing.width.toFloat() / max(1u, drawing.height).toFloat())
                    .clip(RoundedCornerShape(14.dp)).background(Color.White).clickable { toggle() },
            ) {
                val s = min(size.width / drawing.width.toFloat(), size.height / drawing.height.toFloat())
                val c = drawContext.canvas.nativeCanvas
                c.save()
                c.translate((size.width - drawing.width.toFloat() * s) / 2, (size.height - drawing.height.toFloat() * s) / 2)
                c.scale(s, s)
                DrawRender.draw(drawing, c, step, partial, sharp = true)
                c.restore()
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                IconButton(::toggle) {
                    Icon(if (playing) Icons.Filled.Pause else Icons.Filled.PlayArrow, stringResource(if (playing) R.string.stop_playing else R.string.play))
                }
                Slider(pos.toFloat(), { playing = false; run++; pos = it.toDouble() }, Modifier.weight(1f), valueRange = 0f..max(1, total).toFloat())
                Text("$step/$total", Modifier.widthIn(min = 64.dp), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            val speeds = listOf(2.0 to R.string.sec_2, 4.0 to R.string.sec_4, 8.0 to R.string.sec_8, 0.0 to R.string.one_stroke_each)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                speeds.forEachIndexed { i, (v, label) ->
                    SegmentedButton(seconds == v, {
                        seconds = v
                        if (playing) { playing = false; run++; toggle() }
                    }, SegmentedButtonDefaults.itemShape(i, speeds.size), icon = {}) { Text(stringResource(label), maxLines = 1) }
                }
            }
            Text(stringResource(R.string.replay_note), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
