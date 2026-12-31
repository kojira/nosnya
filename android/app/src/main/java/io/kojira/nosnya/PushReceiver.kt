package io.kojira.nosnya

import android.os.Handler
import android.os.Looper
import org.json.JSONException
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * What the distributor app sends, already decrypted by the UnifiedPush library. It may start the
 * process: nothing here touches the [AppModel], so neither the database nor relays are opened.
 */
class PushReceiver : PushService() {
    private val state by lazy { PushState.of(this) }
    private val main = Handler(Looper.getMainLooper())

    private fun tellApp(what: PushNotifications.() -> Unit) {
        main.post { (application as NosnyaApplication).push?.what() }
    }

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet ?: return
        val address = PushAddress(endpoint.url, keys.pubKey, keys.auth)
        // turned off meanwhile
        if (!PushNotifications.configured || !state.enabled || state.account == null) return
        state.problem = null
        if (state.address != address) state.address = address
        // without the app it is registered at the next start: that needs a signature
        tellApp { addressArrived() }
    }

    override fun onMessage(message: PushMessage, instance: String) {
        // anyone who knows the address can send; only the server has the keys to encrypt for us
        if (!PushNotifications.configured || !message.decrypted) return
        val data = try {
            JSONObject(String(message.content, Charsets.UTF_8))
        } catch (_: JSONException) {
            return
        }
        val code = data.text("challenge")
        if (code != null) {
            data.text("pushNonce")?.let { nonce -> tellApp { challenge(nonce, code) } }
            return
        }
        val proof = data.text("revision")
        if (!state.enabled || state.account == null || !PushRules.shows(proof, state.session, state.revision, data.optLong("expires"), System.currentTimeMillis() / 1000)) return
        main.post {
            val app = (application as NosnyaApplication).push
            // looking at the list itself: it is there already
            if (app == null || !app.received()) PushAlerts.show(applicationContext, data)
        }
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        // offline while asking whether the address is still the same: it stays in use
        if (reason == FailedReason.NETWORK && state.address != null) return
        lost(PushProblem.Refused)
    }

    override fun onUnregistered(instance: String) = lost(PushProblem.Ended)

    private fun lost(problem: PushProblem) {
        if (!state.enabled || state.account == null) return
        state.problem = problem
        state.address = null
        tellApp { addressLost() }
    }
}

/** A string that is there: org.json reads null as "null". */
fun JSONObject.text(name: String): String? = if (isNull(name)) null else optString(name).ifEmpty { null }
