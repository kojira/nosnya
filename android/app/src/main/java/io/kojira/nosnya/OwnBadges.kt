package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import uniffi.nosnya_core.BadgeEdit
import uniffi.nosnya_core.OwnBadge
import uniffi.nosnya_core.OwnBadges

/** side of a badge in the grids */
val BADGE_GRID_SIZE = 64.dp

/**
 * Changes to the badges we wear that are not saved yet, and the save going on. Held by the
 * AppModel, so they outlive a rotation; they stay until everything is saved.
 */
class BadgeChanges(private val model: AppModel) {
    private val scope = MainScope()
    private var owner: String? = null
    val removing = mutableStateListOf<String>()

    /** in the order tapped, which is the order they are put on */
    val adding = mutableStateListOf<String>()
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    val changed get() = removing.isNotEmpty() || adding.isNotEmpty()

    /** another account's changes are not ours */
    fun open() {
        if (owner != model.npub && !busy) discard()
        owner = model.npub
    }

    fun discard() {
        removing.clear()
        adding.clear()
        error = null
    }

    fun isOn(key: String, worn: Boolean) = if (worn) key !in removing else key in adding

    fun toggle(key: String, worn: Boolean) {
        if (isOn(key, worn)) {
            adding.remove(key)
            if (worn) removing.add(key)
        } else {
            removing.remove(key)
            if (!worn) adding.add(key)
        }
    }

    /** Off the main thread: a remote signer is waited for. */
    fun save() {
        if (busy) return
        busy = true
        error = null
        val edit = BadgeEdit(removing.toList(), adding.toList())
        scope.launch {
            runCatching { model.read { it.editBadges(edit) } }.onSuccess { discard() }.onFailure { error = coreMessage(it) }
            busy = false
            model.bump()
        }
    }
}

/**
 * Our badges: the ones worn on the profile, then the ones received but not worn (iOS
 * OwnBadgesView). A tap puts one on or takes it off; 保存 sends all changes at once.
 */
@Composable
fun OwnBadgesScreen(model: AppModel, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val changes = model.badgeChanges
    var own by remember { mutableStateOf(OwnBadges(emptyList(), emptyList(), loading = true, more = false)) }
    var version by remember { mutableStateOf("") }
    var opened by rememberSaveable { mutableStateOf<String?>(null) }
    val px = with(LocalDensity.current) { BADGE_GRID_SIZE.roundToPx() }.toUInt()

    LaunchedEffect(model.npub) {
        changes.open()
        model.read { it.openOwnBadges() }
    }
    OnCoreChange(model) {
        val r = model.read { e -> e.ownBadgesVersion().let { v -> if (v == version) null else v to e.ownBadges(px) } }
        if (r != null) { version = r.first; own = r.second }
    }
    // with changes, back drops them first, as in the follow list; while saving it waits
    val back = { if (!changes.busy) { if (changes.changed) changes.discard() else onBack() } }
    BackHandler(enabled = changes.changed || changes.busy) { back() }

    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.badges), back) {
            when {
                changes.busy -> CircularProgressIndicator(Modifier.padding(horizontal = 16.dp).size(20.dp), strokeWidth = 2.dp)
                changes.changed -> TextButton(onClick = changes::save) { Text(stringResource(R.string.save), fontWeight = FontWeight.Bold) }
                else -> IconButton(onClick = { stack.push(PostRoute.MadeBadges(BadgeGiving(model))) }) { Icon(Ph.Gift, stringResource(R.string.badges_make_give)) }
            }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            BadgeWorkNotice(model, changes.busy, changes.error)
            LazyVerticalGrid(
                GridCells.Adaptive(84.dp), Modifier.weight(1f), contentPadding = PaddingValues(16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                fun section(title: Int, none: Int, list: List<OwnBadge>, worn: Boolean) {
                    line("title:$worn") {
                        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(stringResource(title), Modifier.weight(1f).padding(vertical = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                            if (worn && changes.changed) TextButton(onClick = changes::discard, enabled = !changes.busy) { Text(stringResource(R.string.discard_changes)) }
                        }
                    }
                    if (list.isEmpty()) line("empty:$worn") {
                        if (own.loading) Waiting() else Text(stringResource(none), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    items(list, key = { "$worn:${it.key}" }, contentType = { "badge" }) { b ->
                        OwnBadgeCell(b, changes.isOn(b.key, worn), !b.shown && !own.loading, !changes.busy, onDetails = { opened = b.key }) { changes.toggle(b.key, worn) }
                    }
                }
                section(R.string.badges_worn, R.string.badges_worn_none, own.worn, worn = true)
                if (!own.loading && own.worn.any { !it.shown }) line("hidden") {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(Ph.Question, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(stringResource(R.string.badges_not_shown), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                section(R.string.badges_received, R.string.none, own.received, worn = false)
                if (own.more) line("more") {
                    TextButton(onClick = { model.engine.moreReceivedBadges(); model.bump() }, enabled = !own.loading) { Text(stringResource(R.string.load_more)) }
                }
            }
        }
    }
    (own.worn + own.received).find { it.key == opened && it.shown }?.let { b ->
        BadgeSheet(b.badge, { stack.push(PostRoute.Profile(it)) }) { opened = null }
    }
}

/** One full-width row of a badge grid. */
fun LazyGridScope.line(key: String, content: @Composable () -> Unit) {
    item(key = key, span = { GridItemSpan(maxLineSpan) }, contentType = key) { content() }
}

@Composable
fun Waiting() {
    Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) }
}

/** Above a badge screen: the signer app is waited for, or why it did not work. */
@Composable
fun BadgeWorkNotice(model: AppModel, busy: Boolean, error: String?) {
    if (busy && model.engine.signerKind() == "remote") LoadingNote(stringResource(R.string.awaiting_approval))
    error?.let {
        Text(badgeMessage(it), Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
}

/** The core's messages about badges, in the app's language. */
@Composable
fun badgeMessage(raw: String): String = when (raw) {
    "今付けているバッジをリレーで確かめられませんでした。変更は保存していません。もう一度試してください" -> stringResource(R.string.badge_err_not_read)
    "保存している間に、別の端末でバッジが変わりました。もう一度保存してください" -> stringResource(R.string.badge_err_changed)
    "バッジの一覧が大きすぎて保存できません" -> stringResource(R.string.badge_err_too_big)
    "このバッジは付けられません" -> stringResource(R.string.badge_err_unwearable)
    "前の記録をリレーで確かめられませんでした。まだ送っていません。もう一度試してください" -> stringResource(R.string.badge_err_issue_not_read)
    "署名している間に、別の端末でこのバッジが変わりました。もう一度保存してください" -> stringResource(R.string.badge_err_issue_changed)
    "一度に贈れるのは 300 人までです" -> stringResource(R.string.badge_err_too_many)
    "もう贈ってあります" -> stringResource(R.string.badge_err_given)
    "バッジが見つかりません" -> stringResource(R.string.badge_err_missing)
    PICTURE_UNREADABLE -> stringResource(R.string.badge_err_picture)
    PICTURE_NOT_CONVERTED -> stringResource(R.string.badge_err_convert)
    else -> raw
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun OwnBadgeCell(b: OwnBadge, on: Boolean, unverified: Boolean, enabled: Boolean, onDetails: () -> Unit, onToggle: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val label = stringResource(R.string.badge_named, b.badge.name)
    val state = stringResource(if (on) R.string.badges_worn else R.string.badge_not_worn)
    val note = if (unverified) stringResource(R.string.badges_not_shown) else null
    Column(
        Modifier.fillMaxWidth()
            .combinedClickable(
                enabled = enabled, role = Role.Checkbox, onClick = onToggle,
                onLongClickLabel = stringResource(R.string.badge_details), onLongClick = if (b.shown) onDetails else null,
            )
            .semantics(mergeDescendants = true) {
                contentDescription = listOfNotNull(label, note).joinToString(", ")
                stateDescription = state
                role = Role.Checkbox
            }
            .padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box {
            BadgePicture(listOf(b.badge.thumb, b.badge.image), BADGE_GRID_SIZE, Modifier.alpha(if (on) 1f else 0.4f))
            Icon(
                if (on) Ph.CheckCircleFill else Ph.Circle, null,
                Modifier.align(Alignment.BottomEnd).offset(6.dp, 6.dp).background(scheme.surface, CircleShape).size(22.dp),
                tint = if (on) scheme.primary else scheme.onSurfaceVariant,
            )
        }
        Row(Modifier.clearAndSetSemantics {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            if (unverified) Icon(Ph.Question, null, Modifier.size(12.dp), tint = scheme.onSurfaceVariant)
            Text(
                b.badge.name, style = MaterialTheme.typography.labelSmall, color = if (on) scheme.onSurface else scheme.onSurfaceVariant,
                textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
