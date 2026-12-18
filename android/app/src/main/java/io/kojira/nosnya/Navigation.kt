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

/** Screens pushed in the "自分" tab. */
sealed interface MeRoute {
    data object RemoteLogin : MeRoute
}
