package io.kojira.nosnya

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.FollowEdit
import uniffi.nosnya_core.FollowEditResult
import uniffi.nosnya_core.FollowList
import uniffi.nosnya_core.FollowUndo
import uniffi.nosnya_core.Followee
import uniffi.nosnya_core.PetnameChange
import java.text.Collator

/**
 * The people someone follows (iOS FollowListView). Our own list can be edited:
 * unfollows and petnames stay on screen until 保存, which sends one kind 3 built
 * on the newest list from the relays, after confirming the counts.
 */
@Composable
fun FollowListScreen(model: AppModel, pubkey: String, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val engine = model.engine
    var list by remember(pubkey) { mutableStateOf(FollowList(emptyList(), false, 0uL)) }
    var version by remember(pubkey) { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf("") }
    var byName by rememberSaveable { mutableStateOf(false) }
    val removing = remember { mutableStateMapOf<String, Boolean>() }
    val petnames = remember { mutableStateMapOf<String, String>() }
    var naming by remember { mutableStateOf<Followee?>(null) }
    var confirmSave by remember { mutableStateOf(false) }
    var confirmDrop by remember { mutableStateOf(false) }
    var confirmUndo by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var undo by remember { mutableStateOf<FollowUndo?>(null) }
    val mine = model.npub != null && engine.myPubkey() == pubkey
    val editable = mine && model.canPost
    val changed = removing.isNotEmpty() || petnames.isNotEmpty()
    val scope = rememberCoroutineScope()
    val asker = rememberProfileAsker(engine)
    val messages = followMessages()
    val savedFmt = stringResource(R.string.follow_saved)
    val undoneFmt = stringResource(R.string.follow_undone)

    LaunchedEffect(pubkey) {
        if (mine) model.read { it.refreshMyFollows() }
        if (editable) undo = model.read { it.followUndo() }
    }
    LaunchedEffect(pubkey, model.tick) {
        val r = model.read { e -> e.followListVersion(pubkey).let { v -> if (v == version) null else v to e.followList(pubkey) } }
        if (r != null) { version = r.first; list = r.second }
    }
    asker.Run()

    fun run(work: (Engine) -> FollowEditResult, done: (FollowEditResult) -> Unit) {
        busy = true; error = null; notice = null
        scope.launch {
            runCatching { model.read(work) }
                .onSuccess { r -> done(r); version = ""; undo = model.read { it.followUndo() } }
                .onFailure { e -> if (messages.isLargeDrop(e)) confirmDrop = true else error = messages.of(engine, e) }
            busy = false
        }
    }
    fun save(allowDrop: Boolean) {
        val edit = FollowEdit(removing.keys.toList(), emptyList(), petnames.map { PetnameChange(it.key, it.value) }, allowDrop)
        run({ it.editFollows(edit) }) { r -> removing.clear(); petnames.clear(); notice = savedFmt.format(r.before.toInt(), r.after.toInt()) }
    }
    fun petname(f: Followee): String? = petnames[f.pubkey]?.ifEmpty { null } ?: f.petname.takeIf { f.pubkey !in petnames }
    val collator = remember { Collator.getInstance() }
    val q = filter.trim().lowercase()
    val shown = remember(list, q, byName, petnames.toMap()) {
        val rows = list.items.filter { f -> matchesFilter(q, petname(f), f.profileName, f.username, f.npub, f.pubkey) }
        if (byName) rows.sortedWith { a, b ->
            val x = petname(a) ?: a.profileName
            val y = petname(b) ?: b.profileName
            // people without a name yet go last
            if (x.isEmpty() != y.isEmpty()) (if (x.isEmpty()) 1 else -1) else collator.compare(x, y)
        } else rows.asReversed()
    }

    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.following_title), onBack = { if (changed) { removing.clear(); petnames.clear() } else onBack() }) {
            if (editable && list.loaded && changed) {
                TextButton(onClick = { confirmSave = true }, enabled = !busy) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
            }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            if (busy && engine.signerKind() == "remote") Footnote(stringResource(R.string.awaiting_approval))
            error?.let { Text(it, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            notice?.let { Text(it, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = Theme.ok(androidx.compose.foundation.isSystemInDarkTheme())) }
            PeopleFilter(filter) { filter = it }
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                listOf(false to R.string.followed_order, true to R.string.by_name).forEachIndexed { i, (v, label) ->
                    SegmentedButton(byName == v, { byName = v }, SegmentedButtonDefaults.itemShape(i, 2)) { Text(stringResource(label)) }
                }
            }
            if (list.loaded) {
                androidx.compose.foundation.layout.Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Text(pluralStringResource(R.plurals.people_count, list.items.size, list.items.size), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                    if (editable && undo != null && !changed) TextButton(onClick = { confirmUndo = true }, enabled = !busy) { Text(stringResource(R.string.undo)) }
                    if (changed) TextButton(onClick = { removing.clear(); petnames.clear() }, enabled = !busy) { Text(stringResource(R.string.discard_changes)) }
                }
            }
            LazyColumn(Modifier.weight(1f)) {
                when {
                    !list.loaded -> item(key = "loading", contentType = "note") { LoadingNote(stringResource(R.string.loading)) }
                    shown.isEmpty() -> item(key = "empty", contentType = "note") {
                        Footnote(stringResource(if (q.isEmpty()) R.string.not_following_anyone else R.string.no_results))
                    }
                }
                items(shown, key = { it.pubkey }, contentType = { "person" }) { f ->
                    val pet = petname(f)
                    val name = displayName(f.profileName, f.npub)
                    val gone = f.pubkey in removing
                    LaunchedEffect(f.pubkey) { asker.appeared(f.pubkey, f.profileName.isNotEmpty()) }
                    PersonRow(
                        f.pubkey, pet ?: name, if (pet != null) name else null, f.picture, f.about.lineSequence().firstOrNull() ?: "", model.settings,
                        dimmed = gone, onLongClick = if (editable && !gone) ({ naming = f }) else null, onClick = { stack.push(PostRoute.Profile(f.pubkey)) },
                    ) {
                        if (editable) {
                            val toggle = { if (gone) removing.remove(f.pubkey) else removing[f.pubkey] = true }
                            if (gone) Button(onClick = { toggle() }, enabled = !busy) { Text(stringResource(R.string.follow)) }
                            else FilledTonalButton(onClick = { toggle() }, enabled = !busy) { Text(stringResource(R.string.following)) }
                        }
                    }
                }
            }
        }
    }
    naming?.let { f ->
        PetnameDialog(displayName(f.profileName, f.npub), petnames[f.pubkey] ?: f.petname ?: "", onDismiss = { naming = null }) { petnames[f.pubkey] = it; naming = null }
    }
    if (confirmSave) {
        val lines = buildList {
            if (removing.isNotEmpty()) add(pluralStringResource(R.plurals.unfollow_count, removing.size, removing.size))
            if (petnames.isNotEmpty()) add(pluralStringResource(R.plurals.petname_count, petnames.size, petnames.size))
        }
        Confirm(stringResource(R.string.save_follow_list), lines.joinToString("\n"), stringResource(R.string.save), { confirmSave = false }) { save(false) }
    }
    if (confirmDrop) {
        Confirm(stringResource(R.string.large_drop_title), stringResource(R.string.large_drop_body), stringResource(R.string.save_anyway), { confirmDrop = false }, destructive = true) { save(true) }
    }
    undo?.takeIf { confirmUndo }?.let { u ->
        val lines = buildList {
            if (u.refollow > 0u) add(pluralStringResource(R.plurals.refollow_count, u.refollow.toInt(), u.refollow.toInt()))
            if (u.unfollow > 0u) add(pluralStringResource(R.plurals.unfollow_count, u.unfollow.toInt(), u.unfollow.toInt()))
            if (u.petnames > 0u) add(pluralStringResource(R.plurals.petname_count, u.petnames.toInt(), u.petnames.toInt()))
        }
        Confirm(stringResource(R.string.undo_last_change), lines.joinToString("\n"), stringResource(R.string.undo), { confirmUndo = false }) {
            run({ it.undoFollowEdit() }) { r -> notice = undoneFmt.format(r.before.toInt(), r.after.toInt()) }
        }
    }
}

@Composable
private fun Confirm(title: String, body: String, confirm: String, dismiss: () -> Unit, destructive: Boolean = false, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss, title = { Text(title) }, text = { Text(body) },
        confirmButton = {
            TextButton(onClick = { dismiss(); onConfirm() }) {
                Text(confirm, color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
            }
        },
        dismissButton = { TextButton(onClick = dismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
