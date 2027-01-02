package io.kojira.nosnya

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.Segment

/**
 * Emoji palette for composers (iOS EmojiPaletteButton): the picker stays open and
 * each tap appends the emoji to the text. Custom emoji go in as `:shortcode:` (the
 * core adds the NIP-30 emoji tag when posting). The text so far is shown on top.
 */
@Composable
fun EmojiPaletteButton(model: AppModel, text: String, enabled: Boolean, onText: (String) -> Unit) =
    EmojiPaletteButton(model, text, enabled, emptyList(), onDelete = { onText(EmojiPalette.deleteLast(text)) }) { onText(text + it) }

/** The same for a text with a cursor. `known`: emoji of the text itself, whose picture wins over ours. */
@Composable
fun EmojiPaletteButton(model: AppModel, text: String, enabled: Boolean, known: List<CustomEmoji>, onDelete: () -> Unit, onInsert: (String) -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    val label = stringResource(R.string.emoji)
    IconButton(onClick = { open = true }, enabled = enabled, modifier = Modifier.size(34.dp, 38.dp)) {
        Icon(Ph.Smiley, label, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (!open) return
    var custom by remember { mutableStateOf(emptyList<CustomEmoji>()) }
    LaunchedEffect(Unit) { custom = model.read { it.myEmojis() } }
    EmojiPicker(onDismiss = { open = false }, keepOpen = true, header = {
        Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f)) {
                    RichContent(EmojiPalette.preview(text, known + custom), 17f, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, settings = model.settings)
                }
                IconButton(onClick = onDelete, enabled = text.isNotEmpty()) {
                    Icon(Ph.Backspace, stringResource(R.string.delete_one_char))
                }
            }
        }
    }) { c -> onInsert(if (c.isCustom) c.content else c.label) }
}

object EmojiPalette {
    /** `insert` in the place of the selection, with the cursor after it. */
    fun insert(field: TextFieldValue, insert: String): TextFieldValue {
        val at = field.selection
        return TextFieldValue(field.text.replaceRange(at.min, at.max, insert), TextRange(at.min + insert.length))
    }

    /** Deletes the selection, else the last emoji before the cursor. */
    fun delete(field: TextFieldValue): TextFieldValue {
        val at = field.selection
        if (!at.collapsed) return insert(field, "")
        val kept = deleteLast(field.text.take(at.min))
        return TextFieldValue(kept + field.text.drop(at.min), TextRange(kept.length))
    }

    /** Deletes the last emoji: a whole `:shortcode:` or one character (grapheme). */
    fun deleteLast(text: String): String {
        if (text.endsWith(":")) {
            val r = text.dropLast(1).lastIndexOf(':')
            if (r >= 0) {
                val code = text.substring(r + 1, text.length - 1)
                if (code.isNotEmpty() && code.all { it.isLetterOrDigit() || it == '_' || it == '-' }) return text.substring(0, r)
            }
        }
        if (text.isEmpty()) return text
        val it = java.text.BreakIterator.getCharacterInstance()
        it.setText(text)
        return text.substring(0, it.preceding(text.length).coerceAtLeast(0))
    }

    /** The text with `:shortcode:` of our custom emoji shown as images. */
    fun preview(text: String, mine: List<CustomEmoji>): List<Segment> {
        val out = mutableListOf<Segment>()
        var rest = text
        while (true) {
            val i = rest.indexOf(':')
            if (i < 0) break
            val j = rest.indexOf(':', i + 1)
            val e = if (j > i) mine.firstOrNull { it.shortcode == rest.substring(i + 1, j) } else null
            if (e != null) {
                if (i > 0) out += Segment.Text(rest.substring(0, i))
                out += Segment.Emoji(e.shortcode, e.url)
                rest = rest.substring(j + 1)
            } else {
                out += Segment.Text(rest.substring(0, i + 1))
                rest = rest.substring(i + 1)
            }
        }
        if (rest.isNotEmpty()) out += Segment.Text(rest)
        return out
    }
}
