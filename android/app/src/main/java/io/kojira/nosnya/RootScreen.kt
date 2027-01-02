package io.kojira.nosnya

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The five tabs, in the iOS order (the tags match iOS: 創作 is 4, 自分 is 3). */
private val TabBarHeight = 56.dp

private enum class Tab(val tag: Int, @StringRes val label: Int, val icon: ImageVector) {
    Chat(0, R.string.chat, Ph.Chats),
    Timeline(1, R.string.timeline, Ph.House),
    Notifications(2, R.string.notifications, Ph.Bell),
    Creative(4, R.string.creative, Ph.PaintBrush),
    Me(3, R.string.me, Ph.UserCircle),
}

/** Bottom tabs, icons only with spoken labels (iOS RootView). Tapping the shown tab again goes to its top. */
@Composable
fun RootScreen(model: AppModel) {
    var tab by rememberSaveable { mutableIntStateOf(Tab.Chat.tag) }
    // pushed chat / note screens hide the tab bar, as on iOS
    val tabBarShown = when (tab) {
        Tab.Chat.tag -> model.chatStack.top == null
        Tab.Timeline.tag -> model.timelineStack.top == null
        Tab.Notifications.tag -> model.notificationStack.top == null
        Tab.Me.tag -> model.npub == null || model.profileStack.top == null
        Tab.Creative.tag -> model.creativeStack.top == null
        else -> true
    }
    val unread = rememberUnreadNotifications(model, listVisible = tab == Tab.Notifications.tag && model.notificationStack.top == null)
    model.push?.let { push ->
        PushHost(model, push, listVisible = tab == Tab.Notifications.tag && model.notificationStack.top == null) { tab = Tab.Notifications.tag }
    }
    val settings = model.settings
    val traveling = settings.tabReselect == 1
    val haptic = LocalHapticFeedback.current
    var announcement by remember { mutableStateOf("" to 0) }
    val travelLabel = stringResource(R.string.timeline_travel)
    val timelineLabel = stringResource(R.string.timeline)
    // reads the setting at call time: the tab's press handler keeps its first lambda
    fun toggleTravel() {
        val nowTraveling = settings.tabReselect != 1
        settings.tabReselect = if (nowTraveling) 1 else 0
        announcement = (if (nowTraveling) travelLabel else timelineLabel) to announcement.second + 1
    }
    val uncovered = remember(model) { { model.studio == null && model.onboarding == null } }
    CompositionLocalProvider(LocalAppModel provides model, LocalUncovered provides uncovered) {
        // spoken by TalkBack when it changes (a polite live region; announceForAccessibility is deprecated)
        if (announcement.second > 0) {
            key(announcement.second) {
                Box(Modifier.size(1.dp).semantics { liveRegion = LiveRegionMode.Polite; contentDescription = announcement.first })
            }
        }
        Scaffold(
            bottomBar = {
                // icon-only tabs: 56 dp over the system navigation bar instead of Material's 80 dp, close to iOS's 49 pt tab bar
                val systemBottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
                if (tabBarShown) NavigationBar(Modifier.height(TabBarHeight + systemBottom)) {
                    Tab.entries.forEach { t ->
                        val timeline = t == Tab.Timeline
                        val label = stringResource(if (timeline && traveling) R.string.timeline_travel else t.label)
                        NavigationBarItem(
                            selected = tab == t.tag,
                            onClick = {
                                if (tab == t.tag) model.reselectTab(t.tag)
                                tab = t.tag
                            },
                            icon = {
                                val badge = if (t == Tab.Notifications) badgeText(unread) else null
                                BadgedBox(badge = { if (badge != null) Badge { Text(badge) } }) {
                                    Icon(if (timeline && traveling) Ph.Clock else t.icon, contentDescription = label)
                                }
                            },
                            modifier = if (timeline) Modifier.timelineTabPress(haptic) { toggleTravel() } else Modifier,
                            alwaysShowLabel = false,
                        )
                    }
                }
            },
        ) { inner ->
            // consumed: screens with imePadding add only what the keyboard covers beyond the tab bar
            Box(Modifier.fillMaxSize().padding(bottom = inner.calculateBottomPadding()).consumeWindowInsets(PaddingValues(bottom = inner.calculateBottomPadding()))) {
                when (tab) {
                    Tab.Chat.tag -> ChatTab(model)
                    Tab.Timeline.tag -> PostStackHost(model, model.timelineStack) { TimelineTab(model) }
                    Tab.Notifications.tag -> NotificationsTab(model)
                    Tab.Creative.tag -> CreativeTab(model)
                    else -> MeTab(model)
                }
            }
        }
        model.studio?.let { session ->
            // an opaque Surface over the tabs, as the iOS full-screen cover
            Surface(Modifier.fillMaxSize()) { key(session) { StudioEditor(model, session) { model.studio = null } } }
        }
        // a song being written when the system ended the app opens again (iOS reopenedScore)
        LaunchedEffect(model.npub) {
            if (model.studio == null) {
                val owner = model.engine.myPubkey() ?: ""
                withContext(Dispatchers.IO) { StudioDraft.reopened(owner) }?.let { model.studio = StudioSession(owner, it) }
            }
        }
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) { UndeliveredNotice(model, Modifier.statusBarsPadding()) }
        ReactionPickerHost(model)
        RelayStatusSheet(model)
        ReportSheetHost(model)
        BookmarkConfirmHost(model)
        ZapSheetHost(model)
        // last: over the sheets it is opened from, also after a rotation
        EmojiScreensHost(model)
    }
}
