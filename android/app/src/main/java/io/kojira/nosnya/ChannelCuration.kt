package io.kojira.nosnya

import androidx.compose.foundation.layout.Box
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Flag
import androidx.compose.material.icons.automirrored.outlined.Label
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource

/**
 * Curator labels for a channel (iOS ChannelView / ChannelInfoSheet menus): "Set category" with a
 * submenu of the categories (✓ on mine, NIP-32) or removing mine, report as adult, report as
 * illegal (NIP-56). `onStatus` gets the line to show: done, or the core's error.
 */
@Composable
fun ChannelCurationItems(model: AppModel, channelId: String, myCategory: String?, onStatus: (String) -> Unit, onDone: () -> Unit) {
    val engine = model.engine
    val adultDone = stringResource(R.string.reported_adult)
    val illegalDone = stringResource(R.string.reported_illegal)
    var categories by remember { mutableStateOf(false) }
    val error = MaterialTheme.colorScheme.error
    fun finish(ok: String?, action: () -> Unit) {
        runCatching(action).onSuccess { ok?.let(onStatus) }.onFailure { onStatus(coreMessage(it)) }
        onDone()
    }
    Box {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.set_category) + (myCategory?.let { "（${categoryLabel(it)}）" } ?: "")) },
            leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Label, null) },
            onClick = { categories = true },
        )
        DropdownMenu(categories, { categories = false }) {
            model.engine.categoriesList().forEach { c ->
                DropdownMenuItem(
                    text = { Text(categoryLabel(c)) },
                    leadingIcon = { if (myCategory == c) Icon(Icons.Outlined.Check, null) },
                    onClick = { categories = false; finish(null) { engine.setChannelCategory(channelId, c) } },
                )
            }
            if (myCategory != null) {
                HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.remove_my_category), color = error) },
                    onClick = { categories = false; finish(null) { engine.setChannelCategory(channelId, null) } },
                )
            }
        }
    }
    DropdownMenuItem(
        text = { Text(stringResource(R.string.report_adult), color = error) },
        leadingIcon = { Icon(Icons.Outlined.Warning, null, tint = error) },
        onClick = { finish(adultDone) { engine.reportChannelAdult(channelId) } },
    )
    DropdownMenuItem(
        text = { Text(stringResource(R.string.report_channel_illegal), color = error) },
        leadingIcon = { Icon(Icons.Outlined.Flag, null, tint = error) },
        onClick = { finish(illegalDone) { engine.reportChannelIllegal(channelId) } },
    )
}
