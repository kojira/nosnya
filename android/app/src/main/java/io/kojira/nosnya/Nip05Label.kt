package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.Nip05State

/**
 * The mark beside a NIP-05 address (iOS Nip05Mark). It only says whether the domain lists
 * this public key; nothing is shown while that is not known, but its place is kept.
 */
@Composable
fun Nip05Mark(state: Nip05State, size: Dp) {
    val dark = LocalDarkTheme.current
    val mismatch = state == Nip05State.MISMATCH
    val known = mismatch || state == Nip05State.MATCH
    Icon(
        if (mismatch) Ph.Warning else Ph.CheckCircleFill,
        stringResource(if (mismatch) R.string.nip05_mismatch else R.string.nip05_match),
        Modifier.size(size).then(if (known) Modifier else Modifier.alpha(0f).clearAndSetSemantics {}),
        tint = if (mismatch) Theme.zap(dark) else Theme.ok(dark),
    )
}

/**
 * A NIP-05 address with its mark; `_@domain` is shown as the domain (iOS Nip05Label).
 * `prominent`: the profile screen, where a matching address stands out from the grey lines around it.
 */
@Composable
fun Nip05Label(address: String, state: Nip05State, modifier: Modifier = Modifier, prominent: Boolean = false) {
    val scheme = MaterialTheme.colorScheme
    val color = when (state) {
        Nip05State.MATCH -> if (prominent) scheme.onSurface else scheme.onSurfaceVariant
        Nip05State.MISMATCH -> scheme.onSurfaceVariant.copy(alpha = 0.6f)
        else -> scheme.onSurfaceVariant
    }
    Row(modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        MiddleEllipsisText(address.removePrefix("_@"), color, Modifier.weight(1f, fill = false))
        Nip05Mark(state, 13.dp)
    }
}

/** One line cut in the middle when it does not fit: both the name and the end of the domain stay readable. */
@Composable
private fun MiddleEllipsisText(text: String, color: Color, modifier: Modifier = Modifier) {
    val style = MaterialTheme.typography.bodySmall
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(modifier) {
        val room = constraints.maxWidth
        val shown = remember(text, room, style, measurer) {
            fun fits(t: String) = measurer.measure(t, style, softWrap = false, maxLines = 1).size.width <= room
            fun cut(keep: Int) = text.take((keep + 1) / 2) + "…" + text.takeLast(keep / 2)
            if (fits(text)) {
                text
            } else {
                // the most characters that fit
                var low = 0
                var high = text.length - 1
                while (low < high) {
                    val mid = (low + high + 1) / 2
                    if (fits(cut(mid))) low = mid else high = mid - 1
                }
                cut(low)
            }
        }
        Text(shown, Modifier.semantics { contentDescription = text }, style = style, color = color, maxLines = 1, softWrap = false)
    }
}

/**
 * The NIP-05 field of the profile editor: checked once typing stops (iOS Nip05Field). The
 * mark is always looked up for the text in the field, so a late answer to an earlier text
 * never shows on a newer one.
 */
@Composable
fun Nip05Field(model: AppModel, address: String, onChange: (String) -> Unit) {
    var state by remember(address) { mutableStateOf(Nip05State.UNCHECKED) }
    OnCoreChange(model, address) { state = model.read { it.myNip05State(address) } }
    LaunchedEffect(address) {
        delay(800)
        model.read { it.checkMyNip05(address) }
    }
    OutlinedTextField(
        address, onChange, Modifier.fillMaxWidth(), singleLine = true, label = { Text(stringResource(R.string.nip05_hint)) },
        trailingIcon = { Nip05Mark(state, 20.dp) },
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
    )
}
