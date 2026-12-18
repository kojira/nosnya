package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.MentionCandidate

/** `@word` completion (iOS MentionSuggestions). */
object Mention {
    /** The `@word` being typed at the end of the text: "@" at the start or after whitespace, no space after it, at most 30 characters. */
    fun query(text: String): String? {
        val at = text.lastIndexOf('@')
        if (at < 0) return null
        if (at > 0 && !text[at - 1].isWhitespace()) return null
        val word = text.substring(at + 1)
        if (word.any { it.isWhitespace() } || word.codePointCount(0, word.length) > 30) return null
        return word
    }

    /** Replaces the trailing `@word` with `nostr:npub… ` (NIP-27; the core adds the p tag). */
    fun pick(text: String, c: MentionCandidate): String {
        val at = text.lastIndexOf('@')
        return if (at < 0) text else text.substring(0, at) + "nostr:${c.npub} "
    }
}

/**
 * People matching the `@word` at the end of `text` (followed / in this
 * conversation first, `context`), looked up off the main thread when the word
 * changes. Tapping one calls `onPick` with the new text.
 */
@Composable
fun MentionSuggestions(model: AppModel, text: String, context: () -> List<String>, onPick: (String) -> Unit) {
    val q = Mention.query(text)
    val currentContext by rememberUpdatedState(context)
    var items by remember { mutableStateOf(emptyList<MentionCandidate>()) }
    LaunchedEffect(q) {
        val found = if (q == null) emptyList() else {
            val ctx = currentContext()
            model.read { it.mentionCandidates(q, ctx, 8u) }
        }
        if (found != items) items = found
    }
    if (q == null || items.isEmpty()) return
    LazyRow(Modifier.height(40.dp), contentPadding = PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(items, key = { it.pubkey }) { c ->
            Row(
                Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest)
                    .clickable { onPick(Mention.pick(text, c)) }.padding(horizontal = 10.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Avatar(c.picture, c.pubkey, c.name, 24.dp, isSystemInDarkTheme())
                Column {
                    Text(c.name, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, maxLines = 1)
                    if (c.username.isNotEmpty() && c.username != c.name) {
                        Text("@${c.username}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            }
        }
    }
}
