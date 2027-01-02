package io.kojira.nosnya

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import kotlinx.coroutines.delay
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.launch
import uniffi.nosnya_core.FeedRow
import uniffi.nosnya_core.FollowEdit
import uniffi.nosnya_core.Profile
import uniffi.nosnya_core.ProfileBadge

/**
 * Someone's profile (iOS ProfileView): the header scrolls away with their posts,
 * newest first. `onSettings` (the 自分 tab root) puts ⚙️ at the top left instead
 * of a back arrow.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProfileScreen(model: AppModel, pubkey: String, stack: NavStack<PostRoute>, onBack: (() -> Unit)? = null, onSettings: (() -> Unit)? = null) {
    val engine = model.engine
    var p by remember(pubkey) { mutableStateOf<Profile?>(null) }
    var editingStatus by rememberSaveable(pubkey) { mutableStateOf(false) }
    var openedSong by rememberSaveable(pubkey, stateSaver = SongDetail.Saver) { mutableStateOf(null) }
    // the person was muted already when the song was opened: no reason to close it
    var openedSongMuted by rememberSaveable(pubkey) { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var showJson by rememberSaveable { mutableStateOf<String?>(null) }
    // >0 while the birthday cats fly; a new value replays them
    var celebration by remember { mutableIntStateOf(0) }
    var celebrated by remember { mutableStateOf(false) }
    // relays in their NIP-65 list (null when it is not known)
    var relayCount by remember(pubkey) { mutableStateOf<Int?>(null) }
    var badges by remember(pubkey) { mutableStateOf(emptyList<ProfileBadge>()) }
    var pinned by remember(pubkey) { mutableStateOf(emptyList<FeedRow>()) }
    var openedBadge by rememberSaveable(pubkey) { mutableStateOf<String?>(null) }
    // pictures and videos only; every profile starts with its posts
    var media by rememberSaveable(pubkey) { mutableStateOf(false) }
    val listState = rememberLazyListState()
    val badgePx = with(LocalDensity.current) { BADGE_ROW_SIZE.roundToPx() }.toUInt()
    val actions = LocalRichTextActions.current
    val scope = rememberCoroutineScope()

    DisposableEffect(pubkey) {
        engine.openProfile(pubkey)
        engine.openBadges(pubkey)
        engine.openPins(pubkey)
        onDispose { engine.closeProfile(pubkey) }
    }
    OnCoreChange(model, pubkey) {
        val n = model.read { it.profile(pubkey) }
        if (n != p) p = n
        // the sheet keeps the song it was opened with, also when that ends or another one starts
        openedSong?.let { s -> if (!openedSongMuted && model.read { it.isSongMuted(pubkey, s.song) }) openedSong = null }
        val rc = model.read { it.profileRelays(pubkey)?.size }
        if (rc != relayCount) relayCount = rc
        val bs = model.read { it.profileBadges(pubkey, badgePx) }
        if (bs != badges) badges = bs
        val pins = model.read { it.pinnedPosts(pubkey) }
        if (pins != pinned) pinned = pins
    }
    val messages = followMessages()
    // follow / unfollow: editFollows asks the relays for our newest list first, then
    // adds or removes only this person (and refuses to shrink it beyond that)
    fun toggleFollow(profile: Profile) {
        busy = true
        error = null
        val follow = !profile.followedByMe
        val edit = FollowEdit(remove = if (follow) emptyList() else listOf(profile.pubkey), add = if (follow) listOf(profile.pubkey) else emptyList(), petnames = emptyList(), allowLargeDrop = false)
        scope.launch {
            runCatching { model.read { it.editFollows(edit) } }.onFailure { error = messages.of(engine, it) }
            p = model.read { it.profile(pubkey) }
            busy = false
        }
    }

    Scaffold(contentWindowInsets = WindowInsets(0), topBar = {
        TopAppBar(
            title = { Text(p?.name ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            navigationIcon = {
                when {
                    onSettings != null -> Row {
                        IconButton(onClick = onSettings) { Icon(Ph.GearSix, stringResource(R.string.settings)) }
                        IconButton(onClick = { stack.push(PostRoute.Bookmarks()) }) { Icon(Ph.BookmarkSimple, stringResource(R.string.bookmarks)) }
                    }
                    onBack != null -> IconButton(onClick = onBack) {
                        Icon(Ph.CaretLeft, stringResource(R.string.back))
                    }
                }
            },
            actions = {
                if (onSettings != null) SignalButton(model)
                p?.let { pp -> IconButton(onClick = { stack.push(PostRoute.Search(pp.pubkey, pp.name)) }) { Icon(Ph.MagnifyingGlass, stringResource(R.string.search_posts_title)) } }
                p?.let { ProfileMenu(model, it, { stack.push(PostRoute.MadeBadges(BadgeGiving(model), it.pubkey, it.name)) }) { id -> showJson = id } }
            },
        )
    }) { inner ->
        Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) {
            val header = @Composable {
                // never empty: a zero-height first row would leave the list anchored on the posts
                val profile = p
                if (profile == null) LoadingNote(stringResource(R.string.loading_profile)) else Column {
                    ProfileHeader(
                        model, profile, badges, busy, error, relayCount, onBadge = { openedBadge = it.id },
                        onChooseBadges = { stack.push(PostRoute.OwnBadges) },
                        onFollow = { toggleFollow(profile) },
                        onStats = { stack.push(PostRoute.Stats()) },
                        onEdit = { stack.push(PostRoute.EditProfile) },
                        onStatus = { editingStatus = true },
                        onSong = {
                            openedSongMuted = engine.isSongMuted(pubkey, it.song)
                            openedSong = it
                        },
                        onFollows = { stack.push(PostRoute.Follows(pubkey)) },
                        onFollowers = { stack.push(PostRoute.Followers(pubkey)) },
                        onRelays = { stack.push(PostRoute.Relays(pubkey, profile.isMe)) },
                        onBirthday = { celebration += 1 },
                        onPushSettings = { stack.push(PostRoute.Push) },
                    )
                    ProfileMediaPicker(media) {
                        // the squares start with the header where it is among the posts
                        if (it && !media) MediaLists.list("user:$pubkey", model).grid.requestScrollToItem(0, if (listState.firstVisibleItemIndex == 0) listState.firstVisibleItemScrollOffset else 0)
                        media = it
                    }
                }
            }
            PostsOrMedia(
                media,
                posts = { FeedScreen(model, "user:$pubkey", composer = false, newestFirst = true, listState = listState, pinned = pinned, header = header) },
                squares = { MediaList(model, "user:$pubkey", header = header) },
            )
            // their birthday: cats float up (once per opening of the profile; tapping the birthday replays)
            if (celebration > 0) key(celebration) { BirthdayCats() }
        }
    }
    LaunchedEffect(p?.birthdayToday) { if (p?.birthdayToday == true && !celebrated) { celebrated = true; celebration += 1 } }
    LaunchedEffect(celebration) { if (celebration > 0) { delay(6000); celebration = 0 } }
    badges.find { it.id == openedBadge && it.ready }?.let { b -> BadgeSheet(b, actions.openProfile) { openedBadge = null } }
    openedSong?.let { SongSheet(it) { openedSong = null } }
    if (editingStatus) StatusEditSheet(model) { editingStatus = false }
    showJson?.let { id -> EventJsonSheet(model, id) { showJson = null } }
}

/** ⋮: copy npub / hex, the profile JSON, share (iOS ProfileView toolbar menu). */
