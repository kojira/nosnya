package io.kojira.nosnya

import androidx.compose.runtime.mutableStateListOf
import java.util.concurrent.atomic.AtomicInteger

/** A tab's back stack (the NavigationStack path on iOS). Empty = the tab's root screen. */
class NavStack<R> {
    val routes = mutableStateListOf<R>()
    val top: R? get() = routes.lastOrNull()
    fun push(r: R) { routes.add(r) }
    fun pop() { if (routes.isNotEmpty()) routes.removeAt(routes.lastIndex) }
}

/** Screens pushed in the chat tab. */
sealed interface ChatRoute {
    data class Category(val name: String) : ChatRoute
    data class Channel(val id: String, val name: String, val picture: String?) : ChatRoute
}

private val openings = AtomicInteger()

/** Screens any tab can push from a post (iOS profileNavigation): notes, profiles and follow lists. */
sealed interface PostRoute {
    /** `channel`: where quoting the post goes; null: the timeline (iOS NoteRoute.destination) */
    data class Note(val id: String, val channel: String? = null) : PostRoute {
        /** another one each time a post is opened: only going back to it finds the place it was left at */
        val opening = openings.incrementAndGet()
    }
    data class Profile(val pubkey: String) : PostRoute
    data class Follows(val pubkey: String) : PostRoute
    data class Followers(val pubkey: String) : PostRoute
    /** someone's NIP-65 relays (iOS ProfileRelaysView) */
    data class Relays(val pubkey: String, val isMe: Boolean) : PostRoute
    /** my relay list editor, from my own profile's relays */
    data object EditRelays : PostRoute
    data object EditProfile : PostRoute
    /** the badges I wear and was given (iOS OwnBadgesView) */
    data object OwnBadges : PostRoute
    /** the badges I made; with `person`, the choice of one for them. These routes hold what is being done, so a rotation keeps it. */
    class MadeBadges(val giving: BadgeGiving, val person: String? = null, val personName: String = "") : PostRoute
    class GiveBadge(val badge: uniffi.nosnya_core.MadeBadge, val giving: BadgeGiving) : PostRoute
    class PickPeople(val badge: String, val giving: BadgeGiving, val picking: PeoplePicking) : PostRoute
    class EditBadge(val making: BadgeMaking) : PostRoute
    data object Yo : PostRoute
    /** my bookmarks; the route holds the rows and the place, so they are there on the way back and after a rotation */
    class Bookmarks(val visit: BookmarksVisit = BookmarksVisit()) : PostRoute
    /** the push settings, from the bell on a profile */
    data object Push : PostRoute
    /** the timeline around the time of a post; the route holds its rows and place, so they are there on the way back */
    class Moment(val timeline: MomentTimeline) : PostRoute
    /** my statistics; the route holds the period, the numbers and the place, so they are there on the way back */
    class Stats(val visit: StatsVisit = StatsVisit()) : PostRoute
    /** a channel, from my statistics */
    data class Channel(val channel: ChatRoute.Channel) : PostRoute
    /** search; with `author` that person's posts; `initial` runs at once (a hashtag) */
    data class Search(val author: String? = null, val authorName: String? = null, val initial: String? = null) : PostRoute
    /** a posted drawing (iOS DrawingRoute) */
    data class Drawing(val pubkey: String, val identifier: String) : PostRoute
    /** a song's detail, by the event id of a version (iOS SongDetailPanel) */
    data class Song(val id: String) : PostRoute
    /** the drawing editor */
    data class DrawEdit(val start: DrawStart) : PostRoute
}

/** How the drawing editor opens: a blank canvas, a draft, or an addition onto a posted drawing. */
sealed interface DrawStart {
    /** `song`: event id of the song version this drawing is drawn for */
    data class New(val pixel: Boolean, val grid: Int, val song: String? = null) : DrawStart
    data class Draft(val id: String) : DrawStart
    /** a new addition each time it is pushed, even onto the same drawing (identity equality) */
    class Add(val parent: String, val base: uniffi.nosnya_core.Drawing, val song: String?) : DrawStart
}

/** push a note, or a drawing when the id is "draw:<pubkey>:<d>" (iOS appendNote) */
fun NavStack<PostRoute>.pushNote(id: String, channel: String? = null) {
    if (id.startsWith("draw:")) {
        val parts = id.split(":", limit = 3)
        if (parts.size == 3) { push(PostRoute.Drawing(parts[1], parts[2])); return }
    }
    push(PostRoute.Note(id, channel))
}

/** Screens pushed in the "自分" tab. */
sealed interface MeRoute {
    data object Settings : MeRoute
    data object RemoteLogin : MeRoute
    data object Display : MeRoute
    data object Terms : MeRoute
    data object Licenses : MeRoute
    data object Media : MeRoute
    data object NowPlaying : MeRoute
    data object Relays : MeRoute
    data object Cache : MeRoute
    data object Mute : MeRoute
    data object Push : MeRoute
    data object Cluster : MeRoute
    data object Wallet : MeRoute
}
