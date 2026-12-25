package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import uniffi.nosnya_core.Nip05State
import uniffi.nosnya_core.PeoplePick
import uniffi.nosnya_core.Profile

/** What is typed and found while choosing people; kept with the route, so it outlives a rotation. */
class PeoplePicking {
    var query by mutableStateOf("")
    var everyone by mutableStateOf(false)
    var pick by mutableStateOf(PeoplePick(emptyList(), emptyList(), 0u, loaded = false, done = true))
        private set

    /** the text `pick` answers (null before the first answer) */
    var answered by mutableStateOf<String?>(null)
        private set

    /** the relay search for everyone, and its text */
    private var search by mutableStateOf<Pair<String, ULong>?>(null)

    /** the text whose people were last shown from the top */
    var scrolledFor: String? = null
    val text get() = query.trim()

    /** the search for this text has not ended, or not started yet */
    val searching get() = everyone && text.isNotEmpty() && (search?.first != text || answered != text || !pick.done)

    suspend fun read(model: AppModel) {
        val q = text
        val token = search?.takeIf { everyone && it.first == q }?.second
        // the same text: whoever is on screen stays in place
        val keep = if (answered == q && q.isNotEmpty()) pick.following.map { it.pubkey } + pick.others.map { it.pubkey } else emptyList()
        val r = model.read { it.pickPeople(q, token, keep) }
        if (r != pick) pick = r
        answered = q
    }

    /** Searches relays for the text (everyone only). */
    fun find(model: AppModel) {
        val q = text
        if (everyone && q.isNotEmpty() && search?.first != q) search = q to model.engine.search(q, "people", null)
    }

    /** what a new read depends on */
    fun wanted() = Triple(text, everyone, search)
}

/**
 * Choose people (iOS PickPeopleSheet): the ones we follow are there at once and narrow as we
 * type; すべて also searches for anyone else, below them. `taken` is what the button of someone
 * already chosen says (null: can be chosen).
 */
@Composable
fun PickPeopleScreen(model: AppModel, state: PeoplePicking, title: String, taken: @Composable (String) -> String?, onAdd: (Profile) -> Unit, onDone: () -> Unit) {
    val focus = LocalFocusManager.current
    val asker = rememberProfileAsker(model.engine)
    val list = rememberLazyListState()
    val pick = state.pick
    asker.Run()

    LaunchedEffect(Unit) { model.read { it.refreshMyFollows() } }
    // one read at a time, always for the newest text
    LaunchedEffect(state) {
        snapshotFlow { state.wanted() to model.tick }.conflate().collect {
            state.read(model)
            withFrameNanos {}
        }
    }
    // relays are asked once typing pauses, not for every letter
    LaunchedEffect(state.everyone, state.text) {
        delay(700)
        state.find(model)
    }
    LaunchedEffect(state.answered) {
        if (state.answered != state.scrolledFor) list.scrollToItem(0)
        state.scrolledFor = state.answered
    }

    @Composable
    fun Person(pubkey: String, name: String, original: String?, picture: String?, nip05: String, nip05State: Nip05State) {
        val says = taken(pubkey)
        val add = { onAdd(model.engine.profile(pubkey)) }
        PersonRow(pubkey, name, original, picture, "", model.settings, nip05 = nip05, nip05State = nip05State, onClick = { if (says == null) add() }) {
            val label = "$name, ${says ?: stringResource(R.string.pick_person)}"
            val described = Modifier.semantics { contentDescription = label }
            if (says != null) FilledTonalButton(onClick = {}, described, enabled = false) { Text(says) }
            else Button(onClick = add, described) { Text(stringResource(R.string.pick_person)) }
        }
    }

    Scaffold(topBar = {
        BackTopBar(title, onDone) { TextButton(onClick = onDone) { Text(stringResource(R.string.done_label), fontWeight = FontWeight.Bold) } }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding()) {
            OutlinedTextField(
                state.query, { state.query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), singleLine = true,
                placeholder = { Text(stringResource(R.string.pick_people_hint)) }, leadingIcon = { Icon(Ph.MagnifyingGlass, null) },
                // here it stays in view however long the list is
                trailingIcon = {
                    if (state.searching) Searching()
                    else if (state.query.isNotEmpty()) IconButton(onClick = { state.query = "" }) { Icon(Ph.X, stringResource(R.string.clear_text)) }
                },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { state.find(model); focus.clearFocus() }),
            )
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                listOf(false to R.string.following, true to R.string.filter_all).forEachIndexed { i, (v, label) ->
                    SegmentedButton(state.everyone == v, { state.everyone = v }, SegmentedButtonDefaults.itemShape(i, 2), icon = {}) { Text(stringResource(label)) }
                }
            }
            LazyColumn(Modifier.weight(1f).fillMaxWidth(), list) {
                items(pick.following, key = { it.pubkey }, contentType = { "person" }) { f ->
                    LaunchedEffect(f.pubkey) { asker.appeared(f.pubkey, f.profileName.isNotEmpty()) }
                    val own = displayName(f.profileName, f.npub)
                    Person(f.pubkey, f.petname ?: own, own.takeIf { f.petname != null }, f.picture, f.nip05, f.nip05State)
                }
                if (state.everyone && pick.others.isNotEmpty()) {
                    item(key = "others", contentType = "title") {
                        Text(
                            stringResource(R.string.other_people), Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { heading() },
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    items(pick.others, key = { it.pubkey }, contentType = { "person" }) { p -> Person(p.pubkey, p.name, null, p.picture, p.nip05, p.nip05State) }
                }
                item(key = "ending", contentType = "ending") { Ending(state) }
            }
        }
    }
}

@Composable
private fun Searching() {
    val label = stringResource(R.string.searching_people)
    CircularProgressIndicator(Modifier.size(22.dp).semantics { contentDescription = label }, strokeWidth = 2.dp)
}

/** Below the people: still looking, nobody found, or where else to look. */
@Composable
private fun Ending(state: PeoplePicking) {
    val pick = state.pick
    Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        when {
            !pick.loaded -> {
                Waiting()
                if (state.answered != null) Footnote(stringResource(R.string.follows_loading))
            }
            state.searching -> Waiting()
            pick.following.isEmpty() && pick.others.isEmpty() && state.answered == state.text -> {
                Footnote(stringResource(if (state.text.isNotEmpty()) R.string.people_not_found else if (state.everyone) R.string.add_people_hint else R.string.follows_none))
                if (!state.everyone) FilledTonalButton(onClick = { state.everyone = true }) {
                    Icon(Ph.MagnifyingGlass, null, Modifier.size(18.dp))
                    Text(stringResource(R.string.search_everyone), Modifier.padding(start = 8.dp))
                }
            }
        }
    }
}
