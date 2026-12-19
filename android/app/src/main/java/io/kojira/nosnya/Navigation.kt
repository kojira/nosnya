package io.kojira.nosnya

import androidx.compose.runtime.mutableStateListOf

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

/** Screens any tab can push from a post (iOS profileNavigation): notes, profiles and follow lists. */
sealed interface PostRoute {
    data class Note(val id: String) : PostRoute
    data class Profile(val pubkey: String) : PostRoute
    data class Follows(val pubkey: String) : PostRoute
    data class Followers(val pubkey: String) : PostRoute
    data object EditProfile : PostRoute
    data object Yo : PostRoute
    /** search; with `author` that person's posts; `initial` runs at once (a hashtag) */
    data class Search(val author: String? = null, val authorName: String? = null, val initial: String? = null) : PostRoute
}

/** Screens pushed in the "自分" tab. */
sealed interface MeRoute {
    data object Settings : MeRoute
    data object RemoteLogin : MeRoute
    data object Display : MeRoute
    data object Terms : MeRoute
    data object Media : MeRoute
    data object Relays : MeRoute
    data object Mute : MeRoute
    data object Cluster : MeRoute
    data object Wallet : MeRoute
}
