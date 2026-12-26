package io.kojira.nosnya

import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

// NIP-70 protected posts: relays take them from their author only, and some
// take none. Nothing about them is private (iOS ProtectedPost.swift).

/** Next to the time of a protected post. Lower than the time, so rows keep their height (iOS ProtectedMark). */
@Composable
fun ProtectedMark(shown: Boolean, modifier: Modifier = Modifier) {
    if (shown) Icon(Ph.Shield, stringResource(R.string.protected_post), modifier.size(12.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
}
