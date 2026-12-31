package io.kojira.nosnya

import android.widget.Toast
import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.MadeBadge
import uniffi.nosnya_core.MadeBadges

/**
 * The badges we made: make one, change one, or give one to people (iOS MadeBadgesView).
 * With `route.person` it is the choice of a badge for them, opened from their profile.
 */
@Composable
fun MadeBadgesScreen(model: AppModel, route: PostRoute.MadeBadges, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val context = LocalContext.current
    val giving = route.giving
    var made by remember { mutableStateOf(MadeBadges(emptyList(), loading = true)) }
    var version by remember { mutableStateOf("") }
    var menu by remember { mutableStateOf<String?>(null) }
    var asking by rememberSaveable { mutableStateOf<String?>(null) }
    val px = with(LocalDensity.current) { BADGE_GRID_SIZE.roundToPx() }.toUInt()

    LaunchedEffect(Unit) { model.read { it.openMadeBadges() } }
    OnCoreChange(model) {
        val r = model.read { e -> e.madeBadgesVersion().let { v -> if (v == version) null else v to e.madeBadges(px) } }
        if (r != null) { version = r.first; made = r.second }
    }
    Given(giving, stringResource(R.string.badge_given_done), onBack)
    BackHandler(enabled = giving.busy) {}

    Scaffold(topBar = {
        BackTopBar(stringResource(if (route.person == null) R.string.badges_made else R.string.badge_give_title), { if (!giving.busy) onBack() }) {
            if (giving.busy) CircularProgressIndicator(Modifier.padding(horizontal = 16.dp).size(20.dp), strokeWidth = 2.dp)
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            BadgeWorkNotice(model, giving.busy, giving.error)
            LazyVerticalGrid(
                GridCells.Adaptive(84.dp), Modifier.weight(1f), contentPadding = PaddingValues(16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                items(made.items, key = { it.id }, contentType = { "badge" }) { b ->
                    val has = route.person != null && route.person in b.given
                    Box {
                        MadeBadgeCell(b, has, !has && !giving.busy) { if (route.person == null) menu = b.id else asking = b.id }
                        DropdownMenu(menu == b.id, { menu = null }) {
                            DropdownMenuItem({ Text(stringResource(R.string.badge_give)) }, { menu = null; stack.push(PostRoute.GiveBadge(b, BadgeGiving(model))) }, leadingIcon = { Icon(Ph.Gift, null) })
                            DropdownMenuItem({ Text(stringResource(R.string.badge_change)) }, { menu = null; stack.push(PostRoute.EditBadge(BadgeMaking(model, context, b))) }, leadingIcon = { Icon(Ph.PencilSimple, null) })
                        }
                    }
                }
                item(key = "make", contentType = "make") { MakeCell(!giving.busy) { stack.push(PostRoute.EditBadge(BadgeMaking(model, context, null))) } }
                if (made.loading) line("loading") { Waiting() }
            }
        }
    }
    made.items.find { it.id == asking }?.let { b ->
        val person = route.person ?: return@let
        ConfirmGive(stringResource(R.string.badge_give_one, b.name, route.personName), { asking = null }) { giving.give(b.id, listOf(person)) }
    }
}

@Composable
private fun MadeBadgeCell(b: MadeBadge, given: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val label = stringResource(R.string.badge_named, b.name)
    val state = if (given) stringResource(R.string.badge_given) else ""
    Column(
        Modifier.fillMaxWidth().clickable(enabled, role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = label; stateDescription = state }.padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        BadgePicture(listOf(b.thumb, b.image), BADGE_GRID_SIZE, Modifier.alpha(if (given) 0.4f else 1f))
        Column(Modifier.clearAndSetSemantics {}, horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                b.name, style = MaterialTheme.typography.labelSmall, color = if (given) scheme.onSurfaceVariant else scheme.onSurface,
                textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
            if (given) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                Icon(Ph.Check, null, Modifier.size(12.dp), tint = scheme.onSurfaceVariant)
                Text(state, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun MakeCell(enabled: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val label = stringResource(R.string.badge_make_title)
    Column(
        Modifier.fillMaxWidth().clickable(enabled, role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = label }.padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(Modifier.size(BADGE_GRID_SIZE).dashedOutline(scheme.outline, BADGE_GRID_SIZE / 5), contentAlignment = Alignment.Center) {
            Icon(Ph.Plus, null, tint = scheme.primary)
        }
        Text(stringResource(R.string.create), Modifier.clearAndSetSemantics {}, style = MaterialTheme.typography.labelSmall, color = scheme.primary)
    }
}

/** Says so and leaves once the badge was given. */
@Composable
private fun Given(giving: BadgeGiving, message: String, onBack: () -> Unit) {
    val context = LocalContext.current
    LaunchedEffect(giving.sent) {
        if (giving.sent > 0) {
            Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
            onBack()
        }
    }
}

/** Giving is public and cannot be undone: asked every time. */
@Composable
private fun ConfirmGive(message: String, onDismiss: () -> Unit, onGive: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.badge_give_ask)) },
        text = { Text(message) },
        confirmButton = { TextButton(onClick = { onDismiss(); onGive() }) { Text(stringResource(R.string.badge_give), fontWeight = FontWeight.Bold) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** Choose people for one badge, then give it to all of them at once (iOS GiveBadgeSheet). */
@Composable
fun GiveBadgeScreen(model: AppModel, route: PostRoute.GiveBadge, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val giving = route.giving
    val badge = route.badge
    var asking by rememberSaveable { mutableStateOf(false) }
    Given(giving, pluralStringResource(R.plurals.badge_given_count, giving.sent, giving.sent), onBack)
    BackHandler(enabled = giving.busy) {}

    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.badge_give_title), { if (!giving.busy) onBack() }) {
            if (giving.busy) CircularProgressIndicator(Modifier.padding(horizontal = 16.dp).size(20.dp), strokeWidth = 2.dp)
            else TextButton(onClick = { asking = true }, enabled = giving.people.isNotEmpty()) { Text(stringResource(R.string.badge_give), fontWeight = FontWeight.Bold) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            BadgeWorkNotice(model, giving.busy, giving.error)
            LazyColumn(Modifier.weight(1f)) {
                item(key = "badge", contentType = "badge") {
                    Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        BadgePicture(listOf(badge.thumb, badge.image), 48.dp)
                        Text(badge.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
                items(giving.people, key = { it.pubkey }, contentType = { "person" }) { p ->
                    PersonRow(p.pubkey, p.name, null, p.picture, "", model.settings, nip05 = p.nip05, nip05State = p.nip05State, onClick = {}) {
                        IconButton(onClick = { giving.people.remove(p) }, enabled = !giving.busy) {
                            Icon(Ph.XCircleFill, stringResource(R.string.remove_person, p.name), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
                item(key = "choose", contentType = "choose") {
                    TextButton(onClick = { stack.push(PostRoute.PickPeople(badge.id, giving, PeoplePicking())) }, Modifier.padding(horizontal = 8.dp), enabled = !giving.busy) {
                        Icon(Ph.UserPlus, null)
                        Text(stringResource(R.string.choose_people), Modifier.padding(start = 8.dp))
                    }
                }
            }
        }
    }
    if (asking) ConfirmGive(pluralStringResource(R.plurals.badge_give_many, giving.people.size, badge.name, giving.people.size), { asking = false }) { giving.give(badge.id, giving.people.map { it.pubkey }) }
}

/** The people for a badge: whoever has it, or is chosen, cannot be chosen again. */
@Composable
fun PickBadgePeopleScreen(model: AppModel, route: PostRoute.PickPeople, onBack: () -> Unit) {
    var given by remember { mutableStateOf(emptySet<String>()) }
    OnCoreChange(model) {
        val now = model.read { e -> e.madeBadges(1u).items.find { it.id == route.badge }?.given?.toSet() ?: emptySet() }
        if (now != given) given = now
    }
    PickPeopleScreen(
        model, route.picking, stringResource(R.string.choose_people),
        taken = { p ->
            when {
                p in given -> stringResource(R.string.badge_given)
                route.giving.people.any { it.pubkey == p } -> stringResource(R.string.person_chosen)
                else -> null
            }
        },
        onAdd = route.giving::add, onDone = onBack,
    )
}
