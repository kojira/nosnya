package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.CustomEmoji

/** iOS EmojiPicker.frequent */
private val FREQUENT = listOf("❤️", "👍", "😂", "🤣", "😊", "🥰", "😭", "😮", "🤔", "🙏", "👏", "🎉", "🔥", "✨", "💯", "⭐", "👀", "🫡", "🍣", "🍺", "😺", "🐈", "⚡", "🫶")

/**
 * Reaction picker sheet: the frequent emoji and the user's custom emoji (NIP-51
 * kind 10030). The full picker (categories, search, recent) is a later step.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReactionPicker(onDismiss: () -> Unit, onPick: (content: String, url: String?) -> Unit) {
    val model = LocalAppModel.current
    var custom by remember { mutableStateOf(emptyList<CustomEmoji>()) }
    LaunchedEffect(model.tick) { custom = model.read { it.myEmojis() } }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        LazyVerticalGrid(
            GridCells.Adaptive(44.dp),
            Modifier.fillMaxWidth().padding(horizontal = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) { Header(stringResource(R.string.frequent)) }
            items(FREQUENT) { e -> PickerCell(e, null) { onPick(e, null) } }
            custom.groupBy { it.set }.forEach { (set, list) ->
                item(span = { GridItemSpan(maxLineSpan) }) { Header(set.ifEmpty { stringResource(R.string.custom_emoji) }) }
                items(list) { e -> PickerCell(":${e.shortcode}:", e.url) { onPick(":${e.shortcode}:", e.url) } }
            }
        }
    }
}

@Composable
private fun Header(text: String) {
    Text(text, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 10.dp, bottom = 4.dp))
}
