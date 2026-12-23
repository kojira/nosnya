package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.Segment

private val STRIP_CARD_HEIGHT = 260.dp

/** Embedded quoted note (nostr:note / nevent), like other clients (iOS QuoteCard). */
@Composable
fun QuoteCard(id: String, relays: List<String>, depth: Int, settings: Settings, height: Dp? = null, modifier: Modifier = Modifier) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    var note by remember(id) { mutableStateOf<FeedRow?>(null) }
    var waited by remember(id) { mutableStateOf(false) }
    val names = remember(id) { NamesSeen() }
    OnCoreChange(model, id) {
        // once shown, read again when names or pictures may have changed (people named in the text too);
        // the version also moves with channel messages, not with other posts or reactions
        model.read { e ->
            val version = e.channelsVersion()
            if (note == null || note?.muted == true || version != names.version) e.quotedNote(id, relays)?.also { names.version = version } else null
        }?.let { note = it }
    }
    LaunchedEffect(id) { delay(10_000); if (note == null) waited = true }
    Box(modifier.fillMaxWidth().card().clickable { actions.openNote(id) }.padding(10.dp)) {
        val n = note
        val inner = if (height != null) Modifier.height(height - 20.dp).clipToBounds().fadeBottom() else Modifier
        Column(inner, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            when {
                n != null && n.muted -> Text(stringResource(R.string.muted), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                n != null -> Quoted(n, depth, settings)
                waited -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Icon(Ph.Question, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(stringResource(R.string.quote_missing), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                else -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
                    Text(stringResource(R.string.quote_loading), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** `channelsVersion` when a card was last read (not state: changing it redraws nothing). */
private class NamesSeen { @Volatile var version: ULong? = null }

@Composable
private fun Quoted(n: FeedRow, depth: Int, settings: Settings) {
    val dark = LocalDarkTheme.current
    val actions = LocalRichTextActions.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.clickable { actions.openProfile(n.pubkey) }) { Avatar(n.picture, n.pubkey, n.author, 22.dp, dark) }
        Spacer(Modifier.width(8.dp))
        Text(n.author, fontSize = (settings.bodySize - 2).sp, fontWeight = FontWeight.Bold, maxLines = 1, modifier = Modifier.weight(1f))
        Text(TimeFormat.string(n.createdAt, settings), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val target = n.targetContent
    if (target != null && n.target != null && n.kind == 1u) {
        Text(stringResource(R.string.reply_to_preview, target), fontSize = (settings.bodySize - 3).sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
    }
    ContentWarningCover(n.id, n.contentWarning, settings) {
        RichContent(n.segments, settings.bodySize - 1, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, depth + 1, settings, shorten = true)
    }
}

/** Several quoted notes side by side: swipe sideways to see every one (iOS QuoteStrip). */
@Composable
fun QuoteStrip(quotes: List<Segment.Quote>, depth: Int, settings: Settings) {
    val label = pluralStringResource(R.plurals.quotes_count, quotes.size, quotes.size)
    BoxWithConstraints(Modifier.fillMaxWidth().semantics { contentDescription = label }) {
        val cardWidth = maxWidth * 0.86f
        val state = rememberLazyListState()
        LazyRow(
            state = state,
            flingBehavior = rememberSnapFlingBehavior(state),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.height(STRIP_CARD_HEIGHT + 8.dp),
        ) {
            itemsIndexed(quotes) { i, q ->
                Box(Modifier.width(cardWidth).padding(top = 8.dp)) {
                    QuoteCard(q.id, q.relays, depth, settings, height = STRIP_CARD_HEIGHT)
                    Text(
                        "${i + 1}/${quotes.size}",
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.align(Alignment.TopEnd).padding(end = 6.dp).offset(y = (-8).dp)
                            .background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape).padding(horizontal = 6.dp, vertical = 2.dp),
                    )
                }
            }
        }
    }
}

/** Fades the last 28 dp to transparent (a cut card: tap opens the whole note). */
private fun Modifier.fadeBottom(): Modifier = this
    .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
    .drawWithContent {
        drawContent()
        val fade = 28.dp.toPx()
        drawRect(
            Brush.verticalGradient(listOf(Color.Black, Color.Transparent), startY = size.height - fade, endY = size.height),
            topLeft = androidx.compose.ui.geometry.Offset(0f, size.height - fade),
            size = androidx.compose.ui.geometry.Size(size.width, fade),
            blendMode = BlendMode.DstIn,
        )
    }
