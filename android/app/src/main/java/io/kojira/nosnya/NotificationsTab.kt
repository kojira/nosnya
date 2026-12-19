package io.kojira.nosnya

import android.content.Context
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState

/** Notifications tab (iOS NotificationsTab): the "notifications" feed, newest first per the setting, no composer. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NotificationsTab(model: AppModel) {
    PostStackHost(model, model.notificationStack) {
        Scaffold(contentWindowInsets = WindowInsets(0), topBar = { CenterAlignedTopAppBar(title = { Text(stringResource(R.string.notifications)) }, actions = { SignalButton(model) }) }) { inner ->
            Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) {
                FeedScreen(model, "notifications", composer = false, tabTag = TAB_NOTIFICATIONS)
            }
        }
    }
}

/**
 * Notifications since the list was last seen, for the tab badge (iOS RootView.refreshUnread).
 * The seen time is kept per account (notifSeenAt:<npub>); the first run counts from now.
 * While the list itself is on screen (app in front, tab shown, nothing pushed) it is
 * marked seen and the count is 0.
 */
@Composable
fun rememberUnreadNotifications(model: AppModel, listVisible: Boolean): Int {
    val prefs = LocalContext.current.getSharedPreferences("notifications", Context.MODE_PRIVATE)
    val resumed by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    val visible = listVisible && resumed.isAtLeast(Lifecycle.State.RESUMED)
    var unread by remember { mutableStateOf(0) }
    LaunchedEffect(model.npub, model.tick, visible) {
        val npub = model.npub
        val key = "notifSeenAt:$npub"
        val now = System.currentTimeMillis() / 1000
        when {
            npub == null -> unread = 0
            visible -> { prefs.edit { putLong(key, now) }; unread = 0 }
            else -> {
                var seen = prefs.getLong(key, 0L)
                if (seen == 0L) { seen = now; prefs.edit { putLong(key, now) } }
                val n = model.read { it.unreadNotifications(seen.toULong()) }.toInt()
                if (n != unread) unread = n
            }
        }
    }
    return unread
}

/** The badge text: nothing at 0, then the count up to 99+. */
fun badgeText(n: Int): String? = if (n <= 0) null else if (n >= 100) "99+" else n.toString()
