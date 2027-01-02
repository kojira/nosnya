package io.kojira.nosnya

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics

/**
 * A tab whose root can push notes and profiles (iOS profileNavigation): taps on names,
 * mentions, quotes and rows push onto `stack`; back pops. The root stays
 * composed under pushed screens (like a NavigationStack), so a feed keeps its
 * window and position; it is hidden from accessibility while covered. Pushed
 * screens below the top keep their saveable state. The tab bar is hidden while
 * something is pushed (iOS .toolbar(.hidden, for: .tabBar)).
 */
@Composable
fun PostStackHost(model: AppModel, stack: NavStack<PostRoute>, root: @Composable () -> Unit) {
    val actions = remember(model, stack) { RichTextActions(
            openProfile = { stack.push(PostRoute.Profile(it)) },
            openHashtag = { stack.push(PostRoute.Search(initial = "#$it")) },
            pushNote = { id, channel -> stack.pushNote(id, channel) },
            openMoment = { stack.push(PostRoute.Moment(MomentTimeline(model, it))) },
            openSong = { stack.push(PostRoute.Song(it)) },
            startDrawing = { pixel, grid -> stack.push(PostRoute.DrawEdit(DrawStart.New(pixel, grid))) },
        ) }
    val saved = rememberSaveableStateHolder()
    val top = stack.top
    val uncovered = LocalUncovered.current
    val rootUncovered = remember(uncovered, stack) { { uncovered() && stack.top == null } }
    CompositionLocalProvider(LocalRichTextActions provides actions) {
        Box(Modifier.fillMaxSize()) {
            Box(if (top == null) Modifier.fillMaxSize() else Modifier.fillMaxSize().clearAndSetSemantics {}) {
                CompositionLocalProvider(LocalUncovered provides rootUncovered) { root() }
            }
            if (top != null) {
                BackHandler { stack.pop() }
                // an opaque Surface: touches do not reach the root underneath
                Surface(Modifier.fillMaxSize()) {
                    // keyed by depth too: the same note twice in the stack keeps two states
                    saved.SaveableStateProvider("${stack.routes.size}:$top") { PostRouteScreen(model, top, stack) }
                }
            }
        }
    }
}

@Composable
private fun PostRouteScreen(model: AppModel, r: PostRoute, stack: NavStack<PostRoute>) {
    when (r) {
        is PostRoute.Note -> QuotingTo(r.channel) { NoteScreen(model, r.id, r.channel, r.opening) { stack.pop() } }
        is PostRoute.Profile -> ProfileScreen(model, r.pubkey, stack, onBack = { stack.pop() })
        is PostRoute.Follows -> FollowListScreen(model, r.pubkey, stack) { stack.pop() }
        is PostRoute.Followers -> FollowersScreen(model, r.pubkey, stack) { stack.pop() }
        is PostRoute.Relays -> ProfileRelaysScreen(model, r.pubkey, r.isMe, stack) { stack.pop() }
        PostRoute.Push -> model.push?.let { PushSettingsScreen(model, it) { stack.pop() } }
        PostRoute.EditRelays -> RelayListScreen(model) { stack.pop() }
        PostRoute.EditProfile -> ProfileEditScreen(model) { stack.pop() }
        PostRoute.OwnBadges -> OwnBadgesScreen(model, stack) { stack.pop() }
        is PostRoute.MadeBadges -> MadeBadgesScreen(model, r, stack) { stack.pop() }
        is PostRoute.GiveBadge -> GiveBadgeScreen(model, r, stack) { stack.pop() }
        is PostRoute.PickPeople -> PickBadgePeopleScreen(model, r) { stack.pop() }
        is PostRoute.EditBadge -> BadgeEditorScreen(model, r.making) { stack.pop() }
        PostRoute.Yo -> YoListScreen(model, stack) { stack.pop() }
        is PostRoute.Bookmarks -> BookmarksScreen(model, r.visit, stack) { stack.pop() }
        is PostRoute.Moment -> MomentScreen(model, r.timeline) { stack.pop() }
        is PostRoute.Stats -> StatsScreen(model, r.visit, stack) { stack.pop() }
        is PostRoute.Channel -> ChannelScreen(model, r.channel) { stack.pop() }
        is PostRoute.Search -> SearchScreen(model, stack, r.author, r.authorName, r.initial) { stack.pop() }
        is PostRoute.Drawing -> DrawingScreen(model, r.pubkey, r.identifier, stack) { stack.pop() }
        is PostRoute.Song -> SongDetailScreen(model, r.id, stack) { stack.pop() }
        is PostRoute.DrawEdit -> DrawEditor(model, r.start, stack) { stack.pop() }
    }
}
