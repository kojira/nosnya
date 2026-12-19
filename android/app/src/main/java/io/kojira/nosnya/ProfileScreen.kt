package io.kojira.nosnya

import android.content.Intent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.launch
import uniffi.nosnya_core.FollowEdit
import uniffi.nosnya_core.Profile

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
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var showJson by rememberSaveable { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    DisposableEffect(pubkey) {
        engine.openProfile(pubkey)
        onDispose { engine.closeProfile(pubkey) }
    }
    LaunchedEffect(pubkey, model.tick) {
        val n = model.read { it.profile(pubkey) }
        if (n != p) p = n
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
                    onSettings != null -> IconButton(onClick = onSettings) { Icon(Icons.Outlined.Settings, stringResource(R.string.settings)) }
                    onBack != null -> IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
                    }
                }
            },
            actions = {
                if (onSettings != null) SignalButton(model)
                p?.let { ProfileMenu(it) { id -> showJson = id } }
            },
        )
    }) { inner ->
        Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) {
            FeedScreen(model, "user:$pubkey", composer = false, newestFirst = true, header = {
                // never empty: a zero-height first row would leave the list anchored on the posts
                val profile = p
                if (profile == null) LoadingNote(stringResource(R.string.loading_profile)) else {
                    ProfileHeader(
                        model, profile, busy, error,
                        onFollow = { toggleFollow(profile) },
                        onEdit = { stack.push(PostRoute.EditProfile) },
                        onFollows = { stack.push(PostRoute.Follows(pubkey)) },
                        onFollowers = { stack.push(PostRoute.Followers(pubkey)) },
                    )
                }
            })
        }
    }
    showJson?.let { id -> EventJsonSheet(model, id) { showJson = null } }
}

/** ⋮: copy npub / hex, the profile JSON, share (iOS ProfileView toolbar menu). */
@Composable
private fun ProfileMenu(p: Profile, showJson: (String) -> Unit) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    val share = stringResource(R.string.share)
    IconButton(onClick = { open = true }) { Icon(Icons.Outlined.MoreVert, stringResource(R.string.more)) }
    DropdownMenu(open, { open = false }) {
        DropdownMenuItem({ Text(stringResource(R.string.copy_npub)) }, { open = false; copyText(context, p.npub) })
        DropdownMenuItem({ Text(stringResource(R.string.copy_hex)) }, { open = false; copyText(context, p.pubkey) })
        p.eventId?.let { id -> DropdownMenuItem({ Text(stringResource(R.string.view_profile_json)) }, { open = false; showJson(id) }) }
        DropdownMenuItem({ Text(share) }, {
            open = false
            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "nostr:" + p.npub), share))
        })
    }
}
