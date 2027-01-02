package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nosnya_core.Message42

/** A public chat channel (NIP-28): messages, composer, details and join / leave (iOS ChannelView). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChannelScreen(model: AppModel, route: ChatRoute.Channel, onBack: () -> Unit) {
    val id = route.id
    val engine = model.engine
    val scope = rememberCoroutineScope()
    val list = remember(id) { ChannelMessages(engine, id, scope) }
    var shown by remember(id) { mutableStateOf(route.name to route.picture) }
    var joined by remember(id) { mutableStateOf(false) }
    var nsfw by remember(id) { mutableStateOf(false) }
    var myCategory by remember(id) { mutableStateOf<String?>(null) }
    var category by remember(id) { mutableStateOf<String?>(null) }
    var showInfo by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var replyTo by rememberSaveable(id, stateSaver = NoteRef.Saver) { mutableStateOf<NoteRef?>(null) }
    var quoting by rememberSaveable(stateSaver = QuoteTarget.Saver) { mutableStateOf<QuoteTarget?>(null) }
    var status by remember(id) { mutableStateOf<String?>(null) }
    val title = shown.first
    val dark = LocalDarkTheme.current
    val noRelays = stringResource(R.string.no_relays)
    var sheetOpen by rememberSaveable(id) { mutableStateOf(false) }
    val draft = rememberPostDraft(model, replyTo?.id, onError = { status = it }) { p ->
        runCatching { engine.postMessage(id, p.text, replyTo?.id, p.warning, p.protected, p.recipients) }
            .onSuccess { sentTo ->
                replyTo = null
                sheetOpen = false
                // like the timeline: back to the latest, then follow our message in
                list.jumpToLatest(awaitMine = true)
                status = null
                if (sentTo.isEmpty() && engine.signerKind() == "local" && engine.connectedRelays() == 0u) status = noRelays
            }
            .onFailure { status = coreMessage(it) }
            .isSuccess
    }
    // people who spoke here recently come first
    val mentionContext = { listOfNotNull(replyTo?.pubkey) + list.messages.takeLast(80).asReversed().map { it.pubkey } }
    fun cancelReply() {
        replyTo = null
        draft.choice = ReplyChoice()
    }

    fun refreshMeta() {
        engine.channelDetail(id)?.let { d ->
            if (d.name.isNotEmpty()) shown = d.name to d.picture.ifEmpty { null }
            joined = d.joined
            nsfw = d.nsfw
            myCategory = d.myCategory
            category = d.category
        }
    }
    fun toggleJoin() {
        runCatching { engine.setJoined(id, !joined) }.onSuccess { joined = !joined }.onFailure { status = coreMessage(it) }
    }

    DisposableEffect(id) {
        refreshMeta()
        engine.openChannel(id)
        list.open()
        onDispose { list.close(); engine.closeChannel(id) }
    }
    OnCoreChange(model) { list.reload() }
    OnAppReturn { list.fill() }
    OnRelaysReplaced(model) { list.askNewRelays() }

    Scaffold(topBar = {
        CenterAlignedTopAppBar(
            navigationIcon = { IconButton(onClick = onBack) { Icon(Ph.CaretLeft, stringResource(R.string.back)) } },
            title = {
                val label = stringResource(R.string.details_of, title)
                Row(
                    Modifier.clickable { showInfo = true }.semantics(mergeDescendants = true) { contentDescription = label },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ChannelIcon(shown.second, id, title, 28.dp, dark)
                    Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            },
            actions = {
                SignalButton(model)
                IconButton(onClick = { menu = true }) {
                    if (joined) Icon(Ph.CheckCircleFill, stringResource(R.string.more), tint = MaterialTheme.colorScheme.primary)
                    else Icon(Ph.DotsThreeCircle, stringResource(R.string.more))
                }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.channel_details)) },
                        leadingIcon = { Icon(Ph.Info, null) },
                        onClick = { menu = false; showInfo = true },
                    )
                    if (model.npub == null) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.join_channel)) },
                            leadingIcon = { Icon(Ph.PlusCircle, null) },
                            onClick = { menu = false; model.askToStart() },
                        )
                    }
                    if (model.canPost) {
                        DropdownMenuItem(
                            text = { Text(stringResource(if (joined) R.string.leave_channel else R.string.join_channel)) },
                            leadingIcon = { Icon(if (joined) Ph.MinusCircle else Ph.PlusCircle, null) },
                            onClick = { menu = false; toggleJoin() },
                        )
                        ChannelCurationItems(model, id, myCategory, onStatus = { status = it }) { menu = false; refreshMeta() }
                    }
                    category?.let { DropdownMenuItem(text = { Text(stringResource(R.string.category_shown, categoryLabel(it))) }, onClick = {}, enabled = false) }
                }
            },
        )
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding()) {
            // adult channels: images stay blurred until tapped
            CompositionLocalProvider(LocalBlurImages provides nsfw) {
                QuotingTo(id) {
                    MessageList(
                        list, model.settings, Modifier.weight(1f),
                        onReply = { replyTo = NoteRef(it.id, it.pubkey, it.author, it.content) },
                        onChooseRecipients = {
                            if (model.npub == null) model.askToStart()
                            else {
                                replyTo = NoteRef(it.id, it.pubkey, it.author, it.content)
                                status = null
                                sheetOpen = true
                            }
                        },
                        onQuote = { quoting = QuoteTarget(id, it.id, it.author, it.content) },
                    )
                }
            }
            Composer(
                model, draft, stringResource(R.string.message_to, title), replyTo?.let { "${it.author}: ${it.text}" }, onCancelReply = ::cancelReply, error = status,
                mentionContext = mentionContext, emojiPalette = true,
                onChooseRecipients = if (replyTo != null) ({ sheetOpen = true }) else null, covered = sheetOpen,
            )
        }
    }
    if (sheetOpen && model.npub != null) {
        ComposeSheet(model, draft, replyTo, status, onCancelReply = ::cancelReply, onDismiss = { sheetOpen = false }, mentionContext = mentionContext)
    }
    if (showInfo) {
        ChannelInfoSheet(model, id, status, onToggleJoin = { toggleJoin() }) { showInfo = false; refreshMeta() }
    }
    quoting?.let { QuoteSheet(model, it) { quoting = null } }
}
