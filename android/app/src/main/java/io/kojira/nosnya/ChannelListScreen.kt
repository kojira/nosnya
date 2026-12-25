package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AddComment
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.CategoryCount
import uniffi.nosnya_core.ChannelRow

private const val MODE_JOINED = 0
private const val MODE_DISCOVER = 1
private const val MODE_NEW = 2

/** Chat tab: the channel list and the screens pushed from it. Reselecting the tab goes back to the list top. */
@Composable
fun ChatTab(model: AppModel) {
    val stack = model.chatStack
    val listState = rememberLazyListState()
    LaunchedEffect(model.tabReselect) {
        if (model.tabReselect.first != 0) return@LaunchedEffect
        if (stack.routes.isNotEmpty()) { model.chatPostStack.routes.clear(); stack.routes.clear() } else listState.animateScrollToItem(0)
    }
    if (stack.top != null) BackHandler { stack.pop() }
    when (val r = stack.top) {
        is ChatRoute.Channel -> PostStackHost(model, model.chatPostStack) { ChannelScreen(model, r) { stack.pop() } }
        is ChatRoute.Category -> CategoryChannelsScreen(model, r.name, onOpen = { stack.push(it) }) { stack.pop() }
        null -> ChannelListScreen(model, listState) { stack.push(it) }
    }
}

/**
 * The channels you joined (NIP-51 kind 10005); new users and "見つける" get
 * categories (NIP-32). Adult channels only when allowed in settings (iOS ChannelListView).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChannelListScreen(model: AppModel, listState: LazyListState, open: (ChatRoute) -> Unit) {
    var mode by rememberSaveable { mutableIntStateOf(MODE_JOINED) }
    var query by rememberSaveable { mutableStateOf("") }
    var creating by rememberSaveable { mutableStateOf(false) }
    var joined by remember { mutableStateOf(emptyList<ChannelRow>()) }
    var newOnes by remember { mutableStateOf(emptyList<ChannelRow>()) }
    var found by remember { mutableStateOf(emptyList<ChannelRow>()) }
    var categories by remember { mutableStateOf(emptyList<CategoryCount>()) }
    val settings = model.settings
    val searching = query.isNotBlank()
    val visible = { c: ChannelRow -> settings.showAdultChannels || !c.nsfw }
    OnCoreChange(model, mode, model.npub) {
        joined = model.read { it.joinedChannels() }
        if (mode == MODE_NEW) newOnes = model.read { it.newChannels(30u, 200u, settings.showAdultChannels) }
        categories = model.read { it.channelCategories() }
    }
    OnCoreChange(model, query) { found = if (searching) model.read { it.searchChannels(query, 200u) } else emptyList() }
    val openChannel = { c: ChannelRow -> open(ChatRoute.Channel(c.id, c.name, c.picture.ifEmpty { null })) }
    Scaffold(topBar = {
        CenterAlignedTopAppBar(
            title = { Text(stringResource(R.string.chat)) },
            actions = {
                if (model.canPost) {
                    IconButton(onClick = { creating = true }) { Icon(Icons.Outlined.AddComment, stringResource(R.string.create_channel)) }
                }
                SignalButton(model)
            },
        )
    }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner), state = listState) {
            item {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                    placeholder = { Text(stringResource(R.string.search_channels)) },
                    leadingIcon = { Icon(Ph.MagnifyingGlass, null) },
                    singleLine = true,
                    shape = CircleShape,
                )
            }
            if (searching) {
                val hits = found.filter(visible)
                items(hits, key = { "s" + it.id }) { c -> ChannelRowView(c, settings, Modifier.clickable { openChannel(c) }) }
                item { Footnote(if (found.isEmpty()) stringResource(R.string.searching_for, query) else stringResource(R.string.results_count, hits.size)) }
                return@LazyColumn
            }
            item {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    val modes = listOf(MODE_JOINED to R.string.mode_joined, MODE_NEW to R.string.mode_new, MODE_DISCOVER to R.string.mode_discover)
                    modes.forEachIndexed { i, (m, label) ->
                        SegmentedButton(selected = mode == m, onClick = { mode = m }, shape = SegmentedButtonDefaults.itemShape(i, modes.size)) { Text(stringResource(label)) }
                    }
                }
            }
            when (mode) {
                MODE_JOINED -> if (joined.isEmpty()) {
                    item {
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(stringResource(R.string.no_joined_title), style = MaterialTheme.typography.titleSmall)
                            Text(stringResource(R.string.no_joined_hint), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    categoryItems(categories, settings.showAdultChannels) { open(ChatRoute.Category(it)) }
                } else {
                    items(joined.filter(visible), key = { it.id }) { c -> ChannelRowView(c, settings, Modifier.clickable { openChannel(c) }) }
                }
                MODE_NEW -> {
                    items(newOnes, key = { it.id }) { c -> ChannelRowView(c, settings, Modifier.clickable { openChannel(c) }) }
                    item { Footnote(if (newOnes.isEmpty()) stringResource(R.string.finding_new) else stringResource(R.string.new_count, newOnes.size)) }
                }
                else -> categoryItems(categories, settings.showAdultChannels) { open(ChatRoute.Category(it)) }
            }
        }
    }
    if (creating) {
        ChannelEditSheet(model, editing = null, close = { creating = false }) { id, name ->
            mode = MODE_JOINED
            open(ChatRoute.Channel(id, name, null))
        }
    }
}

/** Channels of one category, most recently active first. */
@Composable
private fun CategoryChannelsScreen(model: AppModel, category: String, onOpen: (ChatRoute) -> Unit, onBack: () -> Unit) {
    var rows by remember { mutableStateOf(emptyList<ChannelRow>()) }
    val settings = model.settings
    OnCoreChange(model, category) { rows = model.read { it.channelsInCategory(category, settings.showAdultChannels) } }
    Scaffold(topBar = { BackTopBar(categoryLabel(category), onBack) }) { inner ->
        LazyColumn(Modifier.fillMaxSize().padding(inner)) {
            if (category == ADULT_CATEGORY) {
                item { Text(stringResource(R.string.adult_channel_note), style = MaterialTheme.typography.bodySmall, color = Theme.warning, modifier = Modifier.padding(16.dp)) }
            }
            items(rows, key = { it.id }) { c ->
                ChannelRowView(c, settings, Modifier.clickable { onOpen(ChatRoute.Channel(c.id, c.name, c.picture.ifEmpty { null })) })
            }
            if (rows.isEmpty()) item { LoadingNote(stringResource(R.string.loading)) }
        }
    }
}
