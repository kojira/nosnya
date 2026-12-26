package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AddPhotoAlternate
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.DrawingRow

/** One cell per bar. A scene starts at a bar with a thumbnail and lasts until the next one (iOS SceneStrip). */
@Composable
fun SceneStrip(model: AppModel, scenes: List<StudioScene>, bars: Int, bar: Int, select: (Int) -> Unit, choose: (Int) -> Unit, move: (Int, Int) -> Unit, remove: (Int) -> Unit) {
    val list = rememberLazyListState()
    LaunchedEffect(bar) { list.animateScrollToItem(maxOf(0, bar - 3)) }
    LazyRow(state = list, horizontalArrangement = Arrangement.spacedBy(3.dp), contentPadding = PaddingValues(horizontal = 2.dp)) {
        items(bars, key = { it }) { i ->
            val start = scenes.firstOrNull { it.bar == i }
            val index = scenes.indexOfLast { it.bar <= i }.takeIf { it >= 0 }
            var menu by remember { mutableStateOf(false) }
            val label = when {
                start != null -> stringResource(R.string.scene_bar_start, i + 1, (index ?: 0) + 1)
                index != null -> stringResource(R.string.scene_bar_continues, i + 1, index + 1)
                else -> stringResource(R.string.scene_bar_none, i + 1)
            }
            val accent = MaterialTheme.colorScheme.primary
            Box {
                Box(
                    Modifier.size(40.dp).clip(RoundedCornerShape(6.dp))
                        .border(if (i == bar) 2.dp else 1.dp, if (i == bar) accent else MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(6.dp))
                        .clickable { if (i == bar) menu = true else select(i) }
                        .semantics { contentDescription = label },
                    contentAlignment = Alignment.Center,
                ) {
                    when {
                        start != null -> SceneThumb(model, start.art, Modifier.fillMaxSize())
                        index != null -> Box(Modifier.fillMaxSize().background(accent.copy(alpha = 0.12f)), contentAlignment = Alignment.Center) {
                            Text("${index + 1}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        else -> Icon(Icons.Outlined.AddPhotoAlternate, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                DropdownMenu(menu, { menu = false }) {
                    if (start != null) {
                        DropdownMenuItem({ Text(stringResource(R.string.scene_replace)) }, { menu = false; choose(i) })
                        DropdownMenuItem({ Text(stringResource(R.string.scene_earlier)) }, { menu = false; move(i, -1) }, enabled = i > 0 && scenes.none { it.bar == i - 1 })
                        DropdownMenuItem({ Text(stringResource(R.string.scene_later)) }, { menu = false; move(i, 1) }, enabled = i + 1 < bars && scenes.none { it.bar == i + 1 })
                        DropdownMenuItem({ Text(stringResource(R.string.scene_delete), color = MaterialTheme.colorScheme.error) }, { menu = false; remove(i) })
                    } else {
                        DropdownMenuItem({ Text(stringResource(R.string.scene_from_here)) }, { menu = false; choose(i) }, enabled = scenes.size < StudioScore.MAX_SCENES)
                    }
                }
            }
        }
    }
}

/** Every drawing of mine, and other people's drawings that allow me to add to them (iOS ScenePicker). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScenePicker(model: AppModel, owner: String, close: () -> Unit, pick: (String) -> Unit) {
    var rows by remember { mutableStateOf(listOf<DrawingRow>()) }
    var loaded by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf(WorkQuery()) }
    LaunchedEffect(Unit) {
        rows = model.read { e ->
            e.openDrawings()
            val seen = HashSet<String>()
            (e.drawings("mine", 200u) + e.drawings("new", 200u)).filter { r ->
                seen.add(r.address) && (r.pubkey == owner || e.canAddToDrawing(r.address)) && e.pinnedDrawing(r.id) != null
            }
        }
        loaded = true
    }
    val shown = rows.filter { query.matches(it.title, it.tags) }
    ModalBottomSheet(close) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(close) { Text(stringResource(R.string.give_up)) }
            Text(stringResource(R.string.scene_picture), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        }
        LazyVerticalGrid(GridCells.Fixed(3), Modifier.fillMaxWidth(), contentPadding = PaddingValues(12.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            item(key = "query", span = { GridItemSpan(3) }) { WorkQueryBar(query, WorkQuery.frequent(rows.map { it.tags })) { query = it } }
            items(shown, key = { it.id }, contentType = { "cell" }) { r ->
                Column(Modifier.clickable { pick(r.id) }) {
                    DrawingThumb(r.content, side = 240f)
                    Text(r.title.ifEmpty { r.author }, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (loaded && shown.isEmpty()) item(key = "empty", span = { GridItemSpan(3) }) {
                Text(stringResource(R.string.no_usable_drawings), Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}
