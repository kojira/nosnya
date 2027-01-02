package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.CustomEmoji
import uniffi.nosnya_core.EmojiSetInfo

private fun rowKey(e: CustomEmoji) = "emoji ${e.key}"

private fun rowKey(s: EmojiSetInfo) = "set ${s.address}"

/** Our custom emoji: those added one by one, and the sets we use (iOS EmojiListView). */
@Composable
fun OwnEmojiPage(model: AppModel, page: EmojiScreen.Own) {
    val context = LocalContext.current
    LaunchedEffect(page) { page.refresh() }
    OnCoreChange(model, page) { page.read() }
    val list = page.list
    val busy = page.work.busy
    val canEdit = list?.canEdit == true
    val state = rememberLazyListState()
    val drag = rememberRowDrag(state) { from, to ->
        val keys = page.emojis.map(::rowKey)
        if (from in keys) page.emojis = page.emojis.moved(keys.indexOf(from), keys.indexOf(to))
        else page.sets = page.sets.map(::rowKey).let { page.sets.moved(it.indexOf(from), it.indexOf(to)) }
    }
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.custom_emoji), model.emojiScreens::back) {
            when {
                page.changed -> SaveAction(busy, true, page::save)
                canEdit && page.emojis.size + page.sets.size > 0 -> IconButton(onClick = { page.editing = !page.editing }, enabled = !busy) {
                    Icon(if (page.editing) Ph.Check else Ph.PencilSimple, stringResource(if (page.editing) R.string.done else R.string.edit))
                }
            }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            EmojiWorkNotice(model, page.work)
            if (list == null) return@Column Waiting()
            val editing = page.editing && canEdit
            LazyColumn(Modifier.fillMaxSize(), state, contentPadding = PaddingValues(bottom = 24.dp)) {
                title("emoji") { stringResource(R.string.emoji) }
                items(page.emojis, key = ::rowKey, contentType = { "emoji" }) { e ->
                    EditableRow(
                        drag, rowKey(e), editing, !busy, { page.emojis -= e }, { d -> page.emojis = page.emojis.indexOf(e).let { page.emojis.moved(it, it + d) } },
                        { model.emojiScreens.showLarge(listOf(e)) },
                    ) { EmojiName(e) }
                }
                if (canEdit) {
                    item("make") { AddRow(stringResource(R.string.emoji_make), !busy && !page.changed) { model.emojiScreens.show(EmojiScreen.Make(model, context, list.pubkey, null)) } }
                    item("public") { Box(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { IconLine(Ph.Globe, stringResource(R.string.emoji_public)) } }
                }
                title("sets") { stringResource(R.string.emoji_sets) }
                items(page.sets, key = ::rowKey, contentType = { "set" }) { s ->
                    EditableRow(
                        drag, rowKey(s), editing, !busy, { page.sets -= s }, { d -> page.sets = page.sets.indexOf(s).let { page.sets.moved(it, it + d) } },
                        // the changes here would be lost from sight
                        if (page.changed) null else ({ model.emojiScreens.openSet(s.address) }),
                    ) { SetSummary(s) }
                }
                if (canEdit) item("make set") { AddRow(stringResource(R.string.emoji_set_make), !busy && !page.changed) { model.emojiScreens.show(EmojiScreen.MakeSet(model, list.pubkey)) } }
                if (list.unused.isNotEmpty()) {
                    title("unused") { stringResource(R.string.emoji_sets_unused) }
                    items(list.unused, key = ::rowKey, contentType = { "unused" }) { s ->
                        PlainRow(if (page.changed || busy) null else ({ model.emojiScreens.openSet(s.address) })) { SetSummary(s) }
                    }
                }
            }
        }
    }
}

/** Name, contents and order of a set we made (iOS EmojiSetEditor). */
@Composable
fun EmojiSetEditorPage(model: AppModel, page: EmojiScreen.EditSet) {
    if (page.choosing) return EmojiChooser(page)
    val busy = page.work.busy
    val state = rememberLazyListState()
    val drag = rememberRowDrag(state) { from, to -> page.emojis = page.emojis.map(::rowKey).let { page.emojis.moved(it.indexOf(from), it.indexOf(to)) } }
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.emoji_set_edit), model.emojiScreens::back) { SaveAction(busy, page.changed && page.title.isNotBlank(), page::save) }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding()) {
            EmojiWorkNotice(model, page.work)
            LazyColumn(Modifier.fillMaxSize(), state, contentPadding = PaddingValues(bottom = 24.dp)) {
                item("title") {
                    OutlinedTextField(page.title, { page.title = it }, Modifier.fillMaxWidth().padding(16.dp), enabled = !busy, singleLine = true, label = { Text(stringResource(R.string.emoji_set_name)) })
                }
                item("add") { AddRow(stringResource(R.string.emoji_set_add_mine), !busy) { page.choosing = true } }
                items(page.emojis, key = ::rowKey, contentType = { "emoji" }) { e ->
                    EditableRow(drag, rowKey(e), true, !busy, { page.emojis -= e }, { d -> page.emojis = page.emojis.indexOf(e).let { page.emojis.moved(it, it + d) } }, null) { EmojiName(e) }
                }
            }
        }
    }
}

/** Adds emoji we have already to a set. */
@Composable
private fun EmojiChooser(page: EmojiScreen.EditSet) {
    val mine by produceState<List<CustomEmoji>?>(null) { value = page.mine() }
    // a name is used once in a set
    val names = page.emojis.map { it.shortcode }.toSet()
    val left = mine?.filter { it.shortcode !in names }
    val done = { page.choosing = false }
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.emoji_set_add_mine), done) { TextButton(onClick = done) { Text(stringResource(R.string.done), fontWeight = FontWeight.Bold) } }
    }) { inner ->
        EmojiGrid(Modifier.padding(inner)) {
            if (left?.isEmpty() == true) line("none") { Footnote(stringResource(R.string.emoji_set_none_left)) }
            emojiCells(left.orEmpty()) { page.emojis += it }
        }
    }
}

@Composable
fun SaveAction(busy: Boolean, enabled: Boolean, save: () -> Unit) {
    if (busy) CircularProgressIndicator(Modifier.padding(horizontal = 16.dp).size(20.dp), strokeWidth = 2.dp)
    else TextButton(onClick = save, enabled = enabled) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
}

private fun LazyListScope.title(key: String, text: @Composable () -> String) = item("title $key") {
    Text(text(), Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** A row that, while editing, can be removed and dragged to another place. */
@Composable
private fun LazyItemScope.EditableRow(
    drag: RowDrag, key: String, editing: Boolean, enabled: Boolean, remove: () -> Unit, move: (Int) -> Unit, open: (() -> Unit)?, content: @Composable () -> Unit,
) {
    Row(
        // the others make room; the dragged one follows the finger
        (if (drag.key == key) Modifier else Modifier.animateItem()).draggedBy(drag, key).background(MaterialTheme.colorScheme.background).fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (editing) IconButton(onClick = remove, enabled = enabled) { Icon(Ph.MinusCircle, stringResource(R.string.emoji_set_unuse), tint = MaterialTheme.colorScheme.error) }
        Box(Modifier.weight(1f)) { PlainRow(if (editing || !enabled) null else open, content) }
        if (editing) DragHandle(drag, key, enabled, move)
    }
}

@Composable
private fun PlainRow(open: (() -> Unit)?, content: @Composable () -> Unit) {
    Box(
        Modifier.fillMaxWidth().then(if (open == null) Modifier else Modifier.clickable(role = Role.Button, onClick = open)).heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 6.dp),
        contentAlignment = Alignment.CenterStart,
    ) { content() }
}

@Composable
private fun AddRow(label: String, enabled: Boolean, onClick: () -> Unit) {
    TextButton(onClick, Modifier.padding(horizontal = 4.dp), enabled = enabled) { ButtonLabel(Ph.Plus, label) }
}

@Composable
private fun EmojiName(e: CustomEmoji) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        EmojiImage(e, 32.dp)
        Text(":${e.shortcode}:", maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun SetSummary(s: EmojiSetInfo) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(s.title, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (s.mine) Icon(Ph.PencilSimple, stringResource(R.string.emoji_set_mine), Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            if (s.found && !s.deleted) Text("${s.count}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        when {
            s.deleted -> Text(stringResource(R.string.emoji_set_deleted), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            !s.found -> Text(stringResource(R.string.emoji_set_missing), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            s.preview.isNotEmpty() -> Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) { s.preview.take(6).forEach { EmojiImage(it, 24.dp) } }
        }
    }
}
