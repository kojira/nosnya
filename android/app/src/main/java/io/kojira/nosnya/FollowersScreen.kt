package io.kojira.nosnya

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.FollowEdit
import uniffi.nosnya_core.FollowerPage

/**
 * People whose newest follow list has `pubkey`, fetched from the relays while
 * this screen is open (iOS FollowersView). The count is only what was found (N 人以上).
 */
@Composable
fun FollowersScreen(model: AppModel, pubkey: String, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val engine = model.engine
    // the fetch runs while this screen is on top (a pushed profile closes it; back reopens it)
    val token = remember(pubkey) { engine.openFollowers(pubkey) }
    DisposableEffect(token) { onDispose { engine.closeFollowers(token) } }
    var page by remember(token) { mutableStateOf(FollowerPage(emptyList(), true, true)) }
    var version by remember(token) { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf("") }
    // people followed from here, waiting for the new list
    val following = remember { mutableStateListOf<String>() }
    var error by remember { mutableStateOf<String?>(null) }
    val canFollow = model.npub != null && engine.myPubkey() == pubkey && model.canPost
    val scope = rememberCoroutineScope()
    val asker = rememberProfileAsker(engine)
    val messages = followMessages()

    OnCoreChange(model, token, version) {
        val r = model.read { e -> e.followersVersion(token).let { v -> if (v == version) null else v to e.followers(token) } } ?: return@OnCoreChange
        version = r.first
        following.removeAll(r.second.items.filter { it.followedByMe }.map { it.pubkey }.toSet())
        if (r.second != page) page = r.second
    }
    asker.Run()
    fun more() {
        if (!page.more || page.loading) return
        scope.launch { model.read { it.moreFollowers(token) }; version = "" }
    }
    // adds one person to our newest follow list (the same safeguards as the follow list)
    fun follow(pk: String) {
        following.add(pk)
        error = null
        scope.launch {
            runCatching { model.read { it.editFollows(FollowEdit(emptyList(), listOf(pk), emptyList(), false)) } }
                .onSuccess { version = "" }
                .onFailure { following.remove(pk); error = messages.of(engine, it) }
        }
    }
    val q = filter.trim().lowercase()
    val shown = remember(page, q) { page.items.filter { matchesFilter(q, it.petname, it.profileName, it.username, it.npub, it.pubkey) } }

    Scaffold(topBar = { BackTopBar(stringResource(R.string.followers), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            if (following.isNotEmpty() && engine.signerKind() == "remote") Footnote(stringResource(R.string.awaiting_approval))
            error?.let { Text(it, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            PeopleFilter(filter) { filter = it }
            val n = page.items.size
            Text(
                if (page.loading) pluralStringResource(R.plurals.people_loading, n, n) else pluralStringResource(R.plurals.people_at_least, n, n),
                Modifier.padding(horizontal = 16.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
            )
            LazyColumn(Modifier.weight(1f)) {
                if (!page.loading && shown.isEmpty()) item(key = "empty", contentType = "note") {
                    Footnote(stringResource(if (q.isEmpty()) R.string.no_followers else R.string.no_results))
                }
                items(shown, key = { it.pubkey }, contentType = { "person" }) { f ->
                    val name = displayName(f.profileName, f.npub)
                    LaunchedEffect(f.pubkey) { asker.appeared(f.pubkey, f.profileName.isNotEmpty()) }
                    PersonRow(
                        f.pubkey, f.petname ?: name, if (f.petname != null) name else null, f.picture, f.about.lineSequence().firstOrNull() ?: "", model.settings,
                        nip05 = f.nip05, nip05State = f.nip05State, onClick = { stack.push(PostRoute.Profile(f.pubkey)) },
                    ) {
                        if (canFollow && !f.followedByMe) {
                            if (f.pubkey in following) FilledTonalButton(onClick = {}, enabled = false) { Text(stringResource(R.string.awaiting_approval)) }
                            else Button(onClick = { follow(f.pubkey) }) { Text(stringResource(R.string.follow)) }
                        }
                    }
                }
                when {
                    page.loading -> item(key = "loading", contentType = "note") { LoadingNote(stringResource(R.string.loading)) }
                    page.more -> item(key = "more", contentType = "note") {
                        // reaching the bottom asks for older lists
                        LaunchedEffect(n) { more() }
                        TextButton(onClick = { more() }, modifier = Modifier.fillMaxWidth()) { Text(stringResource(R.string.load_more)) }
                    }
                }
            }
        }
    }
}
