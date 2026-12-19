package io.kojira.nosnya

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.List
import androidx.compose.material.icons.outlined.AccountTree
import androidx.compose.material.icons.outlined.Group
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nosnya_core.DrawNode
import uniffi.nosnya_core.DrawingRow

/** who may add to the drawing; the author can change it (iOS DrawingView.collabRow) */
@Composable
fun CollabRow(model: AppModel, r: DrawingRow, identifier: String, done: (error: String?) -> Unit) {
    val scope = rememberCoroutineScope()
    val mine = r.pubkey == model.engine.myPubkey() && r.parent.isEmpty()
    var menu by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(if (r.collab == "none") Icons.Outlined.Lock else Icons.Outlined.Group, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(stringResource(when (r.collab) { "anyone" -> R.string.collab_anyone_can; "follows" -> R.string.collab_follows_can; else -> R.string.collab_disabled }),
            Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (mine) Box {
            TextButton({ menu = true }) { Text(stringResource(R.string.change)) }
            DropdownMenu(menu, { menu = false }) {
                listOf("follows" to R.string.collab_follows, "anyone" to R.string.collab_anyone, "none" to R.string.collab_none).forEach { (v, label) ->
                    DropdownMenuItem({ Text(stringResource(label), color = if (r.collab == v) MaterialTheme.colorScheme.primary else Color.Unspecified) }, {
                        menu = false
                        scope.launch {
                            val e = runCatching { model.read { it.setDrawingCollab(identifier, v) } }.exceptionOrNull()
                            if (e == null) delay(300)
                            done(e?.let(::coreMessage))
                        }
                    })
                }
            }
        }
    }
}

/** path from the first drawing to this one, branch counts, and the additions below (iOS DrawingView.lineage) */
@Composable
fun Lineage(address: String, path: List<DrawingRow>, family: List<DrawNode>, open: (DrawingRow) -> Unit, showList: (Pair<String, List<DrawNode>>) -> Unit) {
    val me = family.firstOrNull { it.row.address == address }
    val children = if (me == null) emptyList() else family.filter { it.row.parent == address && it.depth == me.depth + 1u && !it.hidden }
    val treeTitle = stringResource(R.string.family_tree)
    val branchTitle = stringResource(R.string.contributions_from_here)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(treeTitle, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            path.forEachIndexed { i, p ->
                if (i > 0) Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                val others = family.count { it.row.parent == p.address && !it.hidden }
                Column(Modifier.width(70.dp).clickable(enabled = p.address != address) { open(p) }, horizontalAlignment = Alignment.CenterHorizontally) {
                    DrawingThumb(p.content, side = 160f, modifier = Modifier.width(64.dp)
                        .border(2.dp, if (p.address == address) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(12.dp)))
                    Text(p.author, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                    if (others > 1) TextButton({ showList(branchTitle to family.filter { it.row.parent == p.address && !it.hidden }) }) {
                        Icon(Icons.Outlined.AccountTree, null, Modifier.size(12.dp)); Text("$others", style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
        if (children.isNotEmpty()) {
            Text(stringResource(R.string.contributions_n, children.size), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            children.chunked(3).forEach { line ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    line.forEach { c -> DrawingThumb(c.row.content, side = 240f, modifier = Modifier.weight(1f).clickable { open(c.row) }) }
                    repeat(3 - line.size) { Box(Modifier.weight(1f)) }
                }
            }
        }
        if (family.size > 1) TextButton({ showList(treeTitle to family) }) {
            Icon(Icons.AutoMirrored.Outlined.List, null, Modifier.size(16.dp))
            Text(stringResource(R.string.view_full_tree, family.count { !it.hidden }), style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** additions as a list (branches from one stage) or the whole tree, indented (iOS BranchList) */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BranchList(model: AppModel, title: String, nodes: List<DrawNode>, tree: Boolean, current: String, close: () -> Unit, open: (DrawingRow) -> Unit, openProfile: (String) -> Unit) {
    val minDepth = nodes.minOfOrNull { it.depth } ?: 0u
    val openLabel = stringResource(R.string.open)
    ModalBottomSheet(close) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            TextButton(close) { Text(stringResource(R.string.close)) }
        }
        LazyColumn(Modifier.fillMaxWidth()) {
            items(nodes, key = { it.row.address }, contentType = { if (it.hidden) "hidden" else "node" }) { n ->
                val indent = if (tree) ((n.depth - minDepth).toInt() * 18).dp else 0.dp
                if (n.hidden) {
                    Row(Modifier.padding(start = 16.dp + indent, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.VisibilityOff, null, Modifier.size(14.dp))
                        Text(stringResource(R.string.hidden_branch), Modifier.padding(start = 6.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                } else {
                    Row(
                        Modifier.fillMaxWidth().clickable { open(n.row) }.padding(start = 16.dp + indent, end = 16.dp, top = 6.dp, bottom = 6.dp)
                            .semantics { customActions = listOf(CustomAccessibilityAction(openLabel) { open(n.row); true }) },
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        DrawingThumb(n.row.content, side = 160f, modifier = Modifier.width(52.dp)
                            .border(2.dp, if (n.row.address == current) MaterialTheme.colorScheme.primary else Color.Transparent, RoundedCornerShape(12.dp)))
                        Column(Modifier.weight(1f)) {
                            Text(n.row.title.ifEmpty { n.row.author }, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                            Row {
                                Text(n.row.author, Modifier.widthIn(max = 140.dp).clickable { openProfile(n.row.pubkey) }, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                                Text(" · " + TimeFormat.absolute(n.row.createdAt, model.settings), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                            }
                        }
                        if (n.children > 0u) Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Outlined.AccountTree, null, Modifier.size(12.dp)); Text("${n.children}", style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
            }
        }
    }
}
