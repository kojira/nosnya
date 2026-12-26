package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay

// NIP-70 protected posts: relays take them from their author only, and some
// take none. Nothing about them is private (iOS ProtectedPost.swift).

/**
 * Whether the next post is protected: as the setting says, unless changed for this one
 * post. Marks and posts read the same value, so they always agree (iOS ProtectedChoice).
 */
class ProtectedChoice(private val settings: Settings, once: MutableState<Boolean?>) {
    private var once by once
    var on: Boolean
        get() = once ?: settings.alwaysProtect
        set(value) { once = value }

    /** after a post: the next one follows the setting again */
    fun reset() { once = null }
}

@Composable
fun rememberProtectedChoice(settings: Settings): ProtectedChoice {
    val once = rememberSaveable { mutableStateOf<Boolean?>(null) }
    return remember(settings, once) { ProtectedChoice(settings, once) }
}

/** The switch, for the long-press menu of a send button (iOS ProtectedToggle). */
@Composable
fun ProtectedMenuItem(isOn: Boolean, toggle: () -> Unit) {
    DropdownMenuItem(
        text = {
            Column(Modifier.widthIn(max = 230.dp).padding(vertical = 6.dp)) {
                Text(stringResource(R.string.protect_post))
                Text(stringResource(R.string.protect_post_about), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        leadingIcon = { Icon(Ph.Shield, null) },
        trailingIcon = if (isOn) ({ Icon(Ph.Check, null) }) else null,
        onClick = toggle,
        modifier = Modifier.semantics { toggleableState = ToggleableState(isOn) },
    )
}

/** Shown at the text field while the switch is on; a tap turns it off (iOS ProtectedChip). */
@Composable
fun ProtectedChip(isOn: Boolean, enabled: Boolean, modifier: Modifier = Modifier, turnOff: () -> Unit) {
    if (!isOn) return
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Row(
            Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
                .clickable(enabled = enabled, onClickLabel = stringResource(R.string.protect_post_off), role = Role.Button, onClick = turnOff)
                .padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Icon(Ph.Shield, null, Modifier.size(14.dp), tint = secondary)
            Text(stringResource(R.string.protect_post), style = MaterialTheme.typography.bodySmall, color = secondary)
            Icon(Ph.X, null, Modifier.size(11.dp), tint = secondary)
        }
    }
}

/** Next to the time of a protected post. Lower than the time, so rows keep their height (iOS ProtectedMark). */
@Composable
fun ProtectedMark(shown: Boolean, modifier: Modifier = Modifier) {
    if (shown) Icon(Ph.Shield, stringResource(R.string.protected_post), modifier.size(12.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
}

/**
 * "No relay accepted the post" at the top of the screen for a few seconds. Kept in the model,
 * so a rotation neither loses nor repeats it; in the background it waits for our return.
 */
@Composable
fun UndeliveredNotice(model: AppModel, modifier: Modifier = Modifier) {
    val count = model.undeliveredProtected
    if (count == 0) return
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(count, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            delay(4_000)
            model.undeliveredProtected = 0
        }
    }
    Surface(
        modifier.padding(horizontal = 16.dp, vertical = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
        shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerHighest, shadowElevation = 3.dp,
    ) {
        Text(stringResource(R.string.protected_undelivered), Modifier.padding(horizontal = 14.dp, vertical = 9.dp), style = MaterialTheme.typography.bodySmall)
    }
}
