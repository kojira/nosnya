package io.kojira.nosnya

import android.Manifest
import android.annotation.SuppressLint
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState

/** Connects push notifications to the tabs (iOS RootView): when to register again, the system's question and taps. */
@SuppressLint("InlinedApi") // asked for on Android 13 and later only
@Composable
fun PushHost(model: AppModel, push: PushNotifications, listVisible: Boolean, showTab: () -> Unit) {
    val resumed = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value.isAtLeast(Lifecycle.State.RESUMED)
    val agreed = model.settings.termsAccepted >= TERMS_VERSION
    OnCoreChange(model, push) { push.mutesMaybeChanged() }
    // the signer: a read-only account can gain one without its public key changing
    LaunchedEffect(push, resumed, agreed, model.npub, model.engine.signerKind(), model.settings.language) {
        if (resumed && agreed) push.refresh()
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { push.permissionAnswered() }
    LaunchedEffect(push.askPermission) { if (push.askPermission) ask.launch(Manifest.permission.POST_NOTIFICATIONS) }
    LaunchedEffect(push.pending) {
        val event = push.pending ?: return@LaunchedEffect
        model.notificationStack.routes.clear()
        model.notificationStack.push(PostRoute.Note(event))
        showTab()
        push.pending = null
    }
    val visible = listVisible && resumed && agreed && push.pending == null && model.studio == null && model.onboarding == null
    LaunchedEffect(push, visible) { push.notificationsVisible(visible) }
}
