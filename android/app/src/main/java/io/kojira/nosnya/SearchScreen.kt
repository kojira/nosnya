package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.Profile

/**
 * Search (NIP-50 on search relays + the local cache; iOS SearchView): posts or
 * users. With `author`, that person's posts only; `initial` runs at once (a hashtag).
 */
@Composable
fun SearchScreen(model: AppModel, stack: NavStack<PostRoute>, author: String?, authorName: String?, initial: String?, onBack: () -> Unit) {
    var query by rememberSaveable { mutableStateOf(initial ?: "") }
    var mode by rememberSaveable { mutableStateOf("notes") }
    var token by rememberSaveable { mutableStateOf<Long?>(null) }
    var notes by remember { mutableStateOf(emptyList<FeedRow>()) }
    var people by remember { mutableStateOf(emptyList<Profile>()) }
    var done by rememberSaveable { mutableStateOf(true) }
    var exhausted by rememberSaveable { mutableStateOf(false) }
    val list = rememberLazyListState()
    val focus = LocalFocusManager.current
    val focusRequester = remember { FocusRequester() }
    val showNotes = mode == "notes" || author != null
    val count = if (showNotes) notes.size else people.size

    fun run() {
        val q = query.trim()
        if (q.isEmpty()) return
        notes = emptyList(); people = emptyList()
        done = false; exhausted = false
        token = model.engine.search(q, if (author == null) mode else "notes", author).toLong()
        focus.clearFocus()
    }
    OnCoreChange(model, token, mode) {
        val t = token?.toULong() ?: return@OnCoreChange
        if (showNotes) {
            val r = model.read { it.searchNotes(t) }
            if (r.items != notes) notes = r.items
            done = r.done; exhausted = r.exhausted
        } else {
            val r = model.read { it.searchPeople(t) }
            if (r.items != people) people = r.items
            done = r.done; exhausted = r.exhausted
        }
    }
    LaunchedEffect(Unit) {
        if (initial != null && token == null) run() else if (token == null) focusRequester.requestFocus()
    }

    ShowsPosts { if (showNotes) list.layoutInfo.visibleItemsInfo.mapNotNull { shown -> notes.find { it.id == shown.key }?.id } else emptyList() }

    val title = stringResource(if (author == null) R.string.search else R.string.search_posts_title)
    Scaffold(topBar = { BackTopBar(title, onBack) }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner), list) {
            item {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp).focusRequester(focusRequester)
                        // a hardware Enter searches (instead of moving focus to a button behind)
                        .onPreviewKeyEvent { e -> (e.key == Key.Enter && e.type == KeyEventType.KeyUp).also { if (it) run() } || e.key == Key.Enter },
                    placeholder = { Text(if (author == null) stringResource(R.string.search) else stringResource(R.string.search_author_prompt, authorName ?: "")) },
                    leadingIcon = { Icon(Ph.MagnifyingGlass, null) }, singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { run() }),
                )
                if (author == null) {
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)) {
                        listOf("notes" to R.string.search_notes, "people" to R.string.search_people).forEachIndexed { i, (m, label) ->
                            SegmentedButton(mode == m, { if (mode != m) { mode = m; if (query.isNotBlank()) run() } }, SegmentedButtonDefaults.itemShape(i, 2)) { Text(stringResource(label)) }
                        }
                    }
                }
            }
            if (token == null) {
                item {
                    val hint = if (author == null) stringResource(R.string.search_hint)
                    else stringResource(R.string.search_author_hint, authorName ?: stringResource(R.string.this_user))
                    Text(hint, Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            } else {
                if (showNotes) {
                    items(notes, key = { it.id }) { r ->
                        SearchNoteRow(r, query, model.settings, openProfile = { stack.push(PostRoute.Profile(r.pubkey)) }) { stack.push(PostRoute.Note(r.id)) }
                        HorizontalDivider()
                    }
                } else {
                    items(people, key = { it.pubkey }) { p ->
                        SearchPersonRow(p, model.settings) { stack.push(PostRoute.Profile(p.pubkey)) }
                        HorizontalDivider()
                    }
                }
                item {
                    // infinite scroll: reaching the bottom asks the relays for older matches
                    LaunchedEffect(done, exhausted, count) {
                        val t = token?.toULong()
                        if (t != null && done && !exhausted && count > 0) {
                            if (model.engine.searchMore(t)) done = false else exhausted = true
                        }
                    }
                    SearchFooter(done, exhausted, count)
                }
            }
        }
    }
}

@Composable
private fun SearchFooter(done: Boolean, exhausted: Boolean, count: Int) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
        when {
            !done -> {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.searching_relays), style = MaterialTheme.typography.bodySmall, color = secondary)
            }
            count == 0 -> Text(stringResource(R.string.search_not_found), style = MaterialTheme.typography.bodySmall, color = secondary)
            exhausted -> Text(stringResource(R.string.search_end, count), style = MaterialTheme.typography.bodySmall, color = secondary)
            else -> CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        }
    }
}

@Composable
private fun SearchNoteRow(r: FeedRow, query: String, settings: Settings, openProfile: () -> Unit, onClick: () -> Unit) {
    val accent = MaterialTheme.colorScheme.primary
    val words = query.split(Regex("\\s+")).filter { it.isNotEmpty() }
    // the search words marked (iOS highlighted)
    val text = buildAnnotatedString {
        append(r.content)
        for (w in words) {
            var i = r.content.indexOf(w, ignoreCase = true)
            while (i >= 0) {
                addStyle(SpanStyle(color = accent, fontWeight = FontWeight.Bold), i, i + w.length)
                i = r.content.indexOf(w, i + w.length, ignoreCase = true)
            }
        }
    }
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 12.dp, vertical = 8.dp)) {
        Column(Modifier.clickable(onClick = openProfile)) { Avatar(r.picture, r.pubkey, r.author, 36.dp, LocalDarkTheme.current) }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Row {
                Text(r.author, Modifier.weight(1f), fontSize = (settings.bodySize - 1).sp, fontWeight = FontWeight.Bold, maxLines = 1)
                Text(TimeFormat.absolute(r.createdAt, settings), fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(text, fontSize = (settings.bodySize - 1).sp, maxLines = 6)
        }
    }
}

@Composable
private fun SearchPersonRow(p: Profile, settings: Settings, onClick: () -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Avatar(p.picture, p.pubkey, p.name, 44.dp, LocalDarkTheme.current)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(p.name, fontSize = settings.bodySize.sp, fontWeight = FontWeight.Bold, maxLines = 1, modifier = Modifier.weight(1f, fill = false))
                if (p.followedByMe) Text(stringResource(R.string.following_label), Modifier.padding(start = 6.dp), fontSize = 11.sp, color = secondary)
            }
            if (p.nip05.isNotEmpty()) Nip05Label(p.nip05, p.nip05State)
            if (p.about.isNotEmpty()) Text(p.about, fontSize = 12.sp, color = secondary, maxLines = 2)
        }
    }
}
