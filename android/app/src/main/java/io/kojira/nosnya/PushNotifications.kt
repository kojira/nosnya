package io.kojira.nosnya

import android.content.Context
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.unifiedpush.android.connector.UnifiedPush
import java.io.IOException
import java.security.SecureRandom

/** An installed app that can receive for us (a UnifiedPush distributor, such as ntfy). */
data class PushDistributor(val id: String, val name: String)

/**
 * Registers this phone at the notification service (iOS PushNotifications). Where the messages
 * arrive comes from the distributor app through [PushReceiver]. Main thread only; made with the
 * app model, and only in builds that name a service.
 */
class PushNotifications(private val model: AppModel, private val context: Context) {
    private val engine = model.engine
    private val state = PushState.of(context)
    private val scope = MainScope()
    /** the UnifiedPush library writes a database: in order, and not on the main thread */
    private val library = Dispatchers.IO.limitedParallelism(1)

    var enabled by mutableStateOf(state.enabled)
        private set
    var images by mutableStateOf(state.images)
        private set
    var account by mutableStateOf(state.account)
        private set
    var channels by mutableStateOf(state.channels)
        private set
    var authors by mutableStateOf(state.authors)
        private set
    var keywords by mutableStateOf(state.keywords)
        private set

    /** null until looked up */
    var distributors by mutableStateOf<List<PushDistributor>?>(null)
        private set
    var distributor by mutableStateOf(state.distributor)
        private set
    var problem by mutableStateOf(state.problem)
        private set
    /** the system does not let the app show notifications */
    var denied by mutableStateOf(false)
        private set
    var confirmed by mutableStateOf(false)
        private set
    var failed by mutableStateOf(false)
        private set
    /** [failed], because the service's message did not come through the distributor */
    var undelivered by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    /** [PushHost] shows the system's question, then calls [permissionAnswered] */
    var askPermission by mutableStateOf(false)
        private set
    /** the post of a tapped notification, until [PushHost] opened it */
    var pending by mutableStateOf<PostRoute.Note?>(null)

    private var matched = emptyList<String>()
    private var inboxAttempt = 0
    private var viewing = false
    private var sendingRead = false

    /** a distributor and the permission are there */
    private var ready = false
    private var checking = false
    private var checkAgain = false
    private var syncing = false
    private var generation = 0
    private var addressAsked = false
    private var addressTimeout: Job? = null
    private var expectedNonce: String? = null
    private var answer: String? = null
    private var sentMutes: String? = null
    private var waitingForMutes = false
    /** The settings the account did not sign. In memory only: the next launch asks once more. */
    private var declined: String? = null

    private val signedInOwner: String?
        get() = if (engine.signerKind() in listOf("local", "remote")) engine.myPubkey() else null

    // what the user chooses

    fun setPushEnabled(value: Boolean) {
        choose(value)
        refresh()
    }

    /** On the first screens: nothing is asked or sent before the promises are agreed to. */
    fun choose(value: Boolean) {
        enabled = value
        state.enabled = value
    }

    fun setLoadImages(value: Boolean) {
        images = value
        state.images = value
        sync()
    }

    fun setChannel(id: String, on: Boolean) {
        if (!enabled || !ready) return
        channels = if (on) channels + id else channels - id
        state.channels = channels
        sync()
    }

    /** `flags` null stops notifying of this person's posts. */
    fun setAuthor(pubkey: String, flags: Int?) {
        if (!enabled || !ready || account == null || account != signedInOwner || pubkey == account) return
        if (pubkey !in authors && authors.size >= PushRules.AUTHORS_MAX) return
        if (flags == null) state.authorStarts -= pubkey
        else if (pubkey !in authors) state.authorStarts += pubkey to System.currentTimeMillis() / 1000
        authors = if (flags == null) authors - pubkey else authors + (pubkey to flags)
        state.authors = authors
        updateFeed()
        sync()
    }

    fun changeKeywords(next: Map<String, Boolean>) {
        if (!enabled || !ready || account == null || account != signedInOwner || next.size > PushRules.KEYWORDS_MAX) return
        keywords = next
        state.keywords = next
        matched = emptyList()
        updateFeed()
        sync()
    }

    /** Uses this app from now on; also registers again at the one in use. */
    fun use(id: String) {
        if (syncing || checking) return
        clearRegistration()
        state.distributor = id
        distributor = id
        state.problem = null
        problem = null
        refresh()
    }

    /** The user asks again after a failure, also when the account did not sign. */
    fun retry() {
        declined = null
        refresh()
    }

    // registration

    fun refresh() {
        // the key is there but cannot be read now: not a logout
        if (model.loginUnreadable && model.npub == null) return
        val owner = signedInOwner
        val changed = account != owner
        if (changed) {
            state.account = owner
            account = owner
            state.forgetChoices()
            channels = emptySet()
            authors = emptyMap()
            keywords = emptyMap()
            PushAlerts.clear(context)
        }
        // the previous account's registration ends before a new address is asked for
        if (changed || !enabled || owner == null) {
            denied = false
            if (changed || !syncing || ready) clearRegistration()
        }
        if (owner == null || !enabled) return
        if (checking || syncing) {
            checkAgain = true
            return
        }
        checking = true
        busy = true
        val attempt = generation
        scope.launch {
            try {
                check(owner, attempt)
            } finally {
                checking = false
                busy = syncing
                resumeRefresh()
            }
        }
    }

    private suspend fun check(owner: String, attempt: Int) {
        val found = withContext(library) { installed() }
        if (attempt != generation || owner != signedInOwner || !enabled) return
        distributors = found
        problem = state.problem
        // several: the user chooses in the settings; none: they say what is missing
        val chosen = state.distributor ?: found.singleOrNull()?.id ?: return
        state.distributor = chosen
        distributor = chosen
        if (found.none { it.id == chosen }) {
            state.problem = PushProblem.Gone
            problem = PushProblem.Gone
        }
        if (problem != null) {
            clearRegistration()
            return
        }
        if (!PushAlerts.allowed(context)) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !state.permissionAsked) {
                state.permissionAsked = true
                askPermission = true
            } else {
                denied = true
                clearRegistration()
            }
            return
        }
        denied = false
        ready = true
        updateFeed()
        if (!addressAsked) askAddress(chosen)
        if (state.address != null) sync()
    }

    private fun installed(): List<PushDistributor> {
        val packages = context.packageManager
        return UnifiedPush.getDistributors(context).map { id ->
            PushDistributor(id, runCatching { packages.getApplicationLabel(packages.getApplicationInfo(id, 0)).toString() }.getOrDefault(id))
        }.sortedBy { it.name }
    }

    /** Once per process: the same address comes back unless the distributor changed it. */
    private fun askAddress(chosen: String) {
        addressAsked = true
        state.requested = true
        scope.launch(library) {
            UnifiedPush.saveDistributor(context, chosen)
            UnifiedPush.register(context, vapid = BuildConfig.PUSH_VAPID)
        }
        addressTimeout?.cancel()
        addressTimeout = scope.launch {
            delay(ADDRESS_TIMEOUT_MS)
            if (state.address == null) {
                state.problem = PushProblem.Refused
                addressLost()
            }
        }
    }

    fun permissionAnswered() {
        askPermission = false
        refresh()
    }

    private fun resumeRefresh() {
        if (!checkAgain || checking || syncing) return
        checkAgain = false
        refresh()
    }

    /** [PushReceiver] stored an address, perhaps the same again. */
    fun addressArrived() {
        addressTimeout?.cancel()
        problem = null
        if (enabled && ready && account != null && account == signedInOwner) sync()
    }

    /** [PushReceiver] stored why. */
    fun addressLost() {
        problem = state.problem
        clearRegistration()
    }

    private fun clearRegistration() {
        ready = false
        generation++
        addressTimeout?.cancel()
        addressAsked = false
        matched = emptyList()
        updateFeed()
        pending = null
        confirmed = false
        waitingForMutes = false
        declined = null
        failed = false
        state.session = null
        state.revision = null
        state.readThrough = null
        state.accepted = null
        if (state.address != null) state.address = null
        if (state.requested) {
            state.requested = false
            scope.launch(library) { UnifiedPush.unregister(context) }
        }
        if (state.registered) sync() else busy = checking
    }

    /** Core adds the mutes and the link setting to the settings; resend when they change. */
    fun mutesMaybeChanged() {
        if ((!confirmed && !waitingForMutes) || syncing) return
        scope.launch {
            val mutes = withContext(Dispatchers.IO) { state.installationKey(create = false, ::random)?.let(engine::pushMuteState) } ?: return@launch
            if (!mutes.reading && !syncing && (waitingForMutes || (confirmed && mutes.revision != sentMutes))) sync()
        }
    }

    /** One at a time, with the changes made meanwhile, also during remote signing. */
    private fun sync() {
        generation++
        confirmed = false
        if (syncing) return
        syncing = true
        busy = true
        failed = false
        undelivered = false
        scope.launch {
            try {
                while (true) {
                    val attempt = generation
                    try {
                        submit(attempt)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        if (attempt == generation) failed = true
                    }
                    if (attempt == generation) break
                }
            } finally {
                syncing = false
                busy = checking
                resumeRefresh()
                mutesMaybeChanged() // those that changed meanwhile
            }
        }
    }

    private suspend fun submit(attempt: Int) {
        waitingForMutes = false
        val address = withContext(Dispatchers.IO) { state.address }
        if (attempt != generation) return
        val owner = if (enabled && ready && address != null) account else null
        if (owner == null && !state.registered) return
        val secret = withContext(Dispatchers.IO) { state.installationKey(create = owner != null && !state.registered, ::random) } ?: throw IOException("no installation key")
        if (attempt != generation) return
        var fingerprint: String? = null
        var settings: JSONObject? = null
        if (owner != null && address != null) {
            if (owner != engine.myPubkey()) throw IOException("another account")
            val language = if (appLocale.language == "ja") "ja" else "en"
            val mutes = withContext(Dispatchers.IO) { engine.pushMuteState(secret) }
            if (attempt != generation) return
            val session = state.session ?: random().also { state.session = it }
            val now = PushRules.fingerprint(
                listOf(BuildConfig.PUSH_SERVICE, owner, address.endpoint, address.p256dh, address.auth, session, language, images.toString(), mutes.revision) +
                    channels.sorted() + authors.toSortedMap().map { "${it.key}:${it.value}" } + keywords.toSortedMap().map { "keyword:${it.key}:${it.value}" },
            )
            val step = PushRules.step(now, state.accepted, mutes.reading, declined, System.currentTimeMillis() / 1000)
            when {
                step == PushRules.Step.Keep && state.revision != null -> {
                    sentMutes = mutes.revision
                    accepted()
                    return
                }
                step == PushRules.Step.Wait -> {
                    waitingForMutes = true // mutesMaybeChanged goes on
                    return
                }
                step == PushRules.Step.Declined -> {
                    failed = true
                    return
                }
            }
            sentMutes = mutes.revision
            fingerprint = now
            settings = JSONObject().put("images", images).put("keywords", JSONObject(keywords)).put("authors", JSONObject(authors))
                .put("session", session).put("token", "").put("channels", JSONArray(channels.sorted())).put("language", language)
                .put("web_push", JSONObject().put("endpoint", address.endpoint).put("p256dh", address.p256dh).put("auth", address.auth))
        }
        val sequence = withContext(Dispatchers.IO) { state.nextSequence(System.currentTimeMillis()) } ?: throw IOException("no sequence")
        val nonce = random()
        val change = JSONObject().put("seq", sequence).put("nonce", nonce)
        settings?.let { change.put("settings", it) }
        val body = change.toString()
        if (attempt != generation) return
        expectedNonce = nonce
        answer = null
        // a lost answer means sending again, and must be revocable
        state.accepted = null
        state.registered = true
        try {
            repeat(TRIES) { n ->
                if (attempt != generation) return
                val code = answer
                val response = try {
                    withContext(Dispatchers.IO) { engine.pushSync(BuildConfig.PUSH_SERVICE, secret, body, code, owner) }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (n == TRIES - 1) throw e
                    delay(RETRY_MS)
                    return@repeat
                }
                if (attempt != generation) return
                if (response == "unsigned") {
                    declined = fingerprint
                    throw IOException("not signed")
                }
                if (response.startsWith("ok:")) {
                    state.revision = if (owner == null) null else response.removePrefix("ok:")
                    if (fingerprint != null) state.accepted = PushRules.Accepted(fingerprint, System.currentTimeMillis() / 1000)
                    declined = null
                    state.registered = owner != null
                    if (owner != null) accepted()
                    return
                }
                // the server sends a code to the address, which may arrive before this answer
                var waited = 0L
                while (answer == null && attempt == generation && waited < CODE_TIMEOUT_MS) {
                    delay(CODE_POLL_MS)
                    waited += CODE_POLL_MS
                }
                if (attempt == generation && answer == null) {
                    undelivered = true
                    throw IOException("no code arrived")
                }
            }
            throw IOException("not accepted")
        } finally {
            expectedNonce = null
            answer = null
        }
    }

    private fun accepted() {
        confirmed = true
        refreshInbox()
        flushRead()
    }

    /** The code that proves the address is ours; only for the request being made. */
    fun challenge(nonce: String, code: String) {
        if (nonce == expectedNonce && PushRules.isId(code)) answer = code
    }

    // the notifications tab

    /** A message for this account arrived. True while the list is on screen: nothing more to show. */
    fun received(): Boolean {
        refreshInbox()
        if (viewing) markRead()
        return viewing
    }

    fun notificationsVisible(visible: Boolean) {
        viewing = visible
        if (visible) {
            refreshInbox()
            markRead()
        }
    }

    private fun markRead() {
        if (!enabled || account == null || account != signedInOwner) return
        PushAlerts.clear(context)
        if (state.session == null) return
        state.readThrough = System.currentTimeMillis()
        flushRead()
    }

    /** Signed by the installation only. The time stays that of the reading when it is sent later. */
    private fun flushRead() {
        val session = state.session ?: return
        val through = state.readThrough ?: return
        if (sendingRead || !confirmed) return
        sendingRead = true
        scope.launch {
            val response = send(JSONObject().put("nonce", random()).put("seq", through).put("read", JSONObject().put("session", session).put("through_ms", through)))
            sendingRead = false
            if (state.session != session || state.readThrough != through) flushRead()
            else if (response?.startsWith("ok:") == true) state.readThrough = null
        }
    }

    /**
     * Posts that matched the keywords, by ID, from the service itself: the words are never
     * given to a relay.
     */
    private fun refreshInbox() {
        val session = state.session ?: return
        val revision = state.revision ?: return
        val owner = account ?: return
        if (!confirmed || keywords.isEmpty() || owner != signedInOwner) return
        val attempt = ++inboxAttempt
        scope.launch {
            val inbox = JSONObject().put("session", session).put("owner", owner).put("revision", revision)
            val parts = send(JSONObject().put("nonce", random()).put("seq", 1).put("inbox", inbox))?.split(":") ?: return@launch
            if (parts.size != 3 || parts[0] != "inbox" || attempt != inboxAttempt || !confirmed) return@launch
            if (state.session != session || state.revision != revision || owner != signedInOwner) return@launch
            matched = parts[1].split(",").filter { it.isNotEmpty() }
            updateFeed()
        }
    }

    private suspend fun send(request: JSONObject): String? = withContext(Dispatchers.IO) {
        runCatching {
            state.installationKey(create = false, ::random)?.let { engine.pushSync(BuildConfig.PUSH_SERVICE, it, request.toString(), null, null) }
        }.getOrNull()
    }

    /** The chosen people and matched posts also appear in the notifications tab. */
    private fun updateFeed() {
        val owner = account
        val npub = model.npub
        if (!enabled || !ready || owner == null || owner != signedInOwner || npub == null) {
            engine.setNotificationAuthors("", emptyMap(), emptyMap(), emptyList())
            return
        }
        val starts = state.authorStarts
        engine.setNotificationAuthors(
            owner, authors.mapValues { it.value.toUByte() },
            authors.keys.associateWith { (starts[it] ?: 0L).toULong() }, matched,
        )
    }

    /** A tapped notification, of a message in `channel` if any; the account may have changed since it was shown. */
    fun open(event: String, channel: String?, proof: String?, tap: String?) {
        if (!enabled || account == null || account != engine.myPubkey() || proof == null || !PushRules.isId(event)) return
        if (proof != state.session && proof != state.revision) return
        // the system starts a stopped app with the tap that once opened it, also from the launcher
        if (tap == null || tap in state.tapped) return
        state.tapped = (state.tapped + tap).takeLast(TAPS_KEPT)
        pending = PostRoute.Note(event, channel?.takeIf(PushRules::isId))
    }

    private fun random(): String = ByteArray(32).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }

    companion object {
        /** Without the keys of a service the app has no push: no settings, question or traffic. */
        val configured: Boolean get() = BuildConfig.PUSH_SERVICE.isNotEmpty()

        private const val ADDRESS_TIMEOUT_MS = 30_000L
        private const val CODE_TIMEOUT_MS = 20_000L
        private const val CODE_POLL_MS = 200L
        private const val RETRY_MS = 2_000L
        private const val TAPS_KEPT = 50
        private const val TRIES = 3
    }
}
