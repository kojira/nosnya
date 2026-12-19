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
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** The round ＋ of the creative screens (iOS NewWorkButton). */
@Composable
fun NewWorkButton(label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FloatingActionButton(onClick, modifier.padding(18.dp).semantics { contentDescription = label }, shape = CircleShape,
        containerColor = MaterialTheme.colorScheme.primary, contentColor = MaterialTheme.colorScheme.onPrimary) {
        Icon(Icons.Filled.Add, null, Modifier.size(28.dp))
    }
}

/** Title search and tag chips (iOS WorkQueryBar). */
@Composable
fun WorkQueryBar(query: WorkQuery, suggestions: List<String>, modifier: Modifier = Modifier, onChange: (WorkQuery) -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(secondary.copy(alpha = 0.14f)).padding(horizontal = 10.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(Icons.Outlined.Search, null, Modifier.size(18.dp), tint = secondary)
            Box(Modifier.weight(1f)) {
                if (query.text.isEmpty()) Text(stringResource(R.string.search_titles), color = secondary)
                BasicTextField(query.text, { onChange(query.copy(text = it)) }, Modifier.fillMaxWidth(), singleLine = true,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary))
            }
            if (!query.isEmpty) {
                val clear = stringResource(R.string.clear_filters)
                Icon(Icons.Filled.Cancel, clear, Modifier.size(18.dp).clickable { onChange(WorkQuery()) }, tint = secondary)
            }
        }
        val chips = query.tags + suggestions.filter { it !in query.tags }
        if (chips.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                items(chips, key = { it }) { tag ->
                    val on = tag in query.tags
                    val label = stringResource(R.string.tag_label, tag)
                    Text("#$tag",
                        Modifier.clip(CircleShape).background(if (on) MaterialTheme.colorScheme.primary else secondary.copy(alpha = 0.16f))
                            .clickable { onChange(query.copy(tags = if (on) query.tags - tag else query.tags + tag)) }
                            .semantics { contentDescription = label; selected = on }
                            .padding(horizontal = 10.dp, vertical = 5.dp),
                        style = MaterialTheme.typography.bodySmall, maxLines = 1,
                        color = if (on) Color.White else MaterialTheme.colorScheme.onSurface)
                }
            }
        }
    }
}

/** First choice for a new drawing: vector or pixel art, and the grid size (iOS NewDrawingSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewDrawingSheet(close: () -> Unit, start: (pixel: Boolean, grid: Int) -> Unit) {
    var pixel by remember { mutableStateOf(false) }
    var grid by remember { mutableIntStateOf(32) }
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(close) { Text(stringResource(R.string.give_up)) }
                Text(stringResource(R.string.new_drawing), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                TextButton({ start(pixel, grid) }) { Text(stringResource(R.string.draw_start), fontWeight = FontWeight.Bold) }
            }
            FormSection(stringResource(R.string.drawing_mode)) {
                ChoiceRows(listOf(false to stringResource(R.string.vector), true to stringResource(R.string.pixel_art)), pixel) { pixel = it }
            }
            if (pixel) {
                FormSection(stringResource(R.string.grid_size)) {
                    ChoiceRows(listOf(16, 24, 32, 48, 64).map { it to "$it × $it" }, grid) { grid = it }
                }
            }
        }
    }
}

/** "draft" label under a draft's thumbnail */
@Composable
fun DraftLabel(icon: androidx.compose.ui.graphics.vector.ImageVector) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
        Text(" " + stringResource(R.string.drafts), color = MaterialTheme.colorScheme.primary)
    }
}
