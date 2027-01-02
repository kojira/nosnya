package io.kojira.nosnya

import android.content.Context
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.Engine
import uniffi.nosnya_core.Observer
import uniffi.nosnya_core.SigningStatus

/** Bridges Rust change notifications to Compose (as ChangeRelay on iOS). Rust batches them (100 ms). */
class ChangeRelay(private val onChange: () -> Unit) : Observer {
    override fun changed() = onChange()
}

/** The single app model: one engine for the process, the account and the tab stacks (iOS AppModel). */
class AppModel(private val context: Context) {
    val engine = Engine(context.filesDir.absolutePath)
    val settings = Settings(context)
    private val secrets = SecretStore(context)
    private val prefs = context.getSharedPreferences("account", Context.MODE_PRIVATE)
    private var started = false

    /** null in builds without a notification service, and before [start] */
    var push: PushNotifications? = null
        private set

    /** an account is stored, but its key could not be read when the app started */
    var loginUnreadable = false
        private set

    val shownPosts = ShownPosts { engine.postsShown(it) }

    /** bumped on every change notification; screens reload when it moves, through [OnCoreChange] */
    var tick by mutableIntStateOf(0)
        private set

    /** moves when the cluster was turned on or off and other relays are in use, see [OnRelaysReplaced] (iOS relaysReplaced) */
    var relaysVersion by mutableStateOf(0uL)
        private set

    private val account = mutableStateOf<String?>(null)
    var npub: String?
        get() = account.value
        private set(v) {
            account.value = v
            music.update()
        }

    /** the songs on the profile */
    val music by lazy { MusicWatcher(context, engine) }

    /** the reselected tab and a counter, so the same tab reselected twice is seen twice */
    var tabReselect by mutableStateOf(-1 to 0)
        private set

    /**
     * The note the root emoji picker reacts to (iOS reactionTarget): presented from the
     * root, so a list row being recycled while the keyboard or list moves cannot close it.
     */
    var reactionTarget by mutableStateOf<ReactionTarget?>(null)

    /** the report sheet, presented from the root (iOS reportTarget) */
    var reportTarget by mutableStateOf<ReportTarget?>(null)

    /** the first post to be bookmarked, waiting for "bookmarks are public" at the root (iOS bookmarkTarget) */
    var bookmarkTarget by mutableStateOf<String?>(null)

    /** the Zap sheet, presented from the root (iOS zapTarget) */
    var zapTarget by mutableStateOf<ZapTarget?>(null)

    /** badge changes not saved yet; here so that they outlive a rotation */
    val badgeChanges = BadgeChanges(this)

    /** the screens of custom emoji, over everything; what is typed there and a save outlive a rotation */
    val emojiScreens = EmojiScreens(this)

    /** photos of the posts being written */
    val composerTrays = ComposerTrays()

    /** the first-launch screens, or "how to start" for someone who tried to write without an account (iOS OnboardingGate) */
    var onboarding by mutableStateOf<OnboardingFlow?>(null)
        private set

    /** Without an account, tapping something that writes opens "how to start" (iOS askToStart). */
    fun askToStart() {
        if (onboarding == null) onboarding = OnboardingFlow(this, context, OnboardingMode.StartWriting)
    }

    fun endOnboarding() {
        onboarding = null
    }

    /** the NWC connection string, kept in the Keystore-sealed store (iOS NWC.uri in the Keychain) */
    var nwcUri: String?
        get() = secrets.load(SecretStore.NWC)
        set(v) = if (v == null) secrets.delete(SecretStore.NWC) else secrets.save(v, SecretStore.NWC)

    /** the relay connection sheet, opened from the signal button of any tab */
    var showRelaySheet by mutableStateOf(false)

    /** remote signing, see [SigningBanner] */
    var signing by mutableStateOf(SigningStatus(0u, null))
        private set
    var signerAuthUrl by mutableStateOf<String?>(null)
        private set

    /** protected posts no relay took, not shown to the user yet, see [UndeliveredNotice] */
    var undeliveredProtected by mutableIntStateOf(0)

    /** redraws screens that read the core (after a setting the core does not announce) */
    fun bump() {
        tick += 1
    }

    /** back stacks of the tabs; kept here so they survive tab switches and rotation */
    val chatStack = NavStack<ChatRoute>()
    /** profiles, notes and so on opened from a channel, over it */
    val chatPostStack = NavStack<PostRoute>()
    val timelineStack = NavStack<PostRoute>()
    val notificationStack = NavStack<PostRoute>()
    val meStack = NavStack<MeRoute>()
    /** screens pushed over our own profile in the 自分 tab */
    val profileStack = NavStack<PostRoute>()
    val creativeStack = NavStack<PostRoute>()

    /** the composer, shown over every tab (iOS fullScreenCover of StudioEditor) */
    var studio by mutableStateOf<StudioSession?>(null)

    init {
        val main = Handler(Looper.getMainLooper())
        engine.setObserver(ChangeRelay {
            main.post {
                relaysVersion = engine.relaysVersion()
                signing = engine.signingStatus()
                signerAuthUrl = engine.signerAuthUrl()
                undeliveredProtected += engine.takeUndeliveredProtected().toInt()
                tick += 1
            }
        })
        engine.setSendClientTag(settings.sendVia)
        engine.setLinkPreviews(settings.linkPreviews)
        engine.setFeedReactions(settings.feedReactions)
        engine.setFeedStatuses(settings.feedStatuses)
        engine.setHideStrangerLinks(settings.hideStrangerLinks)
        engine.configureCluster(settings.useCluster)
    }

    /** Applies the debug hooks, restores the account and connects. Runs once per process. */
    /** debug launch hook: upload here instead of the setting, for this run only */
    private var testBlossom: String? = null

    /** where photos are uploaded (the Blossom server setting) */
    val blossomServer: String get() = testBlossom ?: settings.blossomServer
    val animServer: String get() = testBlossom ?: settings.animServer

    fun start(hooks: TestHooks, savedOnboarding: Bundle?) {
        if (started) return
        started = true
        hooks.relays?.let {
            engine.setFallbackRelays(it)
            engine.configureCluster(false)
        }
        testBlossom = hooks.blossom
        if (hooks.resetLogin) {
            secrets.delete()
            secrets.delete(SecretStore.NIP46)
            prefs.edit().remove(READONLY).apply()
        }
        val nsec = secrets.load()
        val session = secrets.load(SecretStore.NIP46)
        val readonly = prefs.getString(READONLY, null)
        npub = when {
            nsec != null -> runCatching { engine.login(nsec) }.getOrNull()
            session != null -> runCatching { engine.restoreRemote(session) }.getOrNull()
            readonly != null -> runCatching { engine.loginReadonly(readonly) }.getOrNull()
            else -> null
        }
        // whose posts are ours is unknown: the core must not delete any
        if (npub == null && (secrets.has() || secrets.has(SecretStore.NIP46))) {
            loginUnreadable = true
            engine.loginUnreadable()
        }
        engine.start()
        if (PushNotifications.configured) push = PushNotifications(this, context)
        onboarding = savedOnboarding?.let { OnboardingFlow.restore(this, context, it) } ?: when {
            settings.termsAccepted >= TERMS_VERSION -> null
            // agreed to an older version, or already has an account on this device
            settings.termsAccepted > 0 || npub != null -> OnboardingFlow(this, context, OnboardingMode.TermsOnly)
            else -> OnboardingFlow(this, context, OnboardingMode.Full)
        }
    }

    /**
     * Edits the private (NIP-51) mute list off the main thread, bound to the account
     * session it was started in (iOS editPrivateMutes): network reads and remote
     * signing can take seconds. Returns the error message, or null.
     */
    suspend fun editPrivateMutes(edit: (Engine, ULong) -> Unit): String? {
        val session = engine.muteSession()
        return withContext(Dispatchers.IO) { runCatching { edit(engine, session) }.exceptionOrNull()?.let(::coreMessage) }
    }

    /** how many screens show each feed: a timeline may be open over the one of the tab */
    private val openFeeds = HashMap<String, Int>()

    /** Subscribes a feed; it stays so until every screen that opened it closed it. Main thread only. */
    fun openFeed(feed: String) {
        openFeeds[feed] = (openFeeds[feed] ?: 0) + 1
        engine.openFeed(feed)
    }

    fun closeFeed(feed: String) {
        val left = (openFeeds[feed] ?: 1) - 1
        if (left > 0) { openFeeds[feed] = left; return }
        openFeeds.remove(feed)
        engine.closeFeed(feed)
    }

    /** Reads from the core off the main thread; screens assign the result (an equal value does not redraw). */
    suspend fun <T> read(block: (Engine) -> T): T = withContext(Dispatchers.IO) { block(engine) }

    fun reselectTab(tab: Int) {
        tabReselect = tab to tabReselect.second + 1
    }

    /** can sign: a key on this device or a remote signer (not read only, not logged out) */
    val canPost: Boolean
        get() = npub != null && engine.signerKind() != "readonly"

    /** the nsec kept on this device, to show it to its owner (local login only) */
    fun secretKey(): String? = if (engine.signerKind() == "local") secrets.load() else null

    fun login(secret: String) {
        val n = engine.login(secret)
        prefs.edit().remove(READONLY).apply()
        secrets.delete(SecretStore.NIP46)
        secrets.save(secret.trim())
        npub = n
    }

    /** Creates a key, logs in with it and returns the nsec to show once. */
    fun createKey(): String {
        val nsec = engine.generateKey()
        prefs.edit().remove(READONLY).apply()
        secrets.delete(SecretStore.NIP46)
        secrets.save(nsec)
        npub = engine.login(nsec)
        return nsec
    }

    /** npub only (no posting). */
    fun loginReadonly(value: String) {
        val n = engine.loginReadonly(value)
        secrets.delete()
        secrets.delete(SecretStore.NIP46)
        prefs.edit().putString(READONLY, n).apply()
        npub = n
    }

    /** NIP-46 with a bunker:// URI (network round trip; off the main thread). */
    suspend fun loginBunker(uri: String) {
        val session = withContext(Dispatchers.IO) { engine.loginBunker(uri.trim()) }
        keepRemote(session)
    }

    /** NIP-46 client-initiated: the nostrconnect:// URI to show. */
    fun beginNostrConnect(): String = engine.beginNostrconnect(emptyList())

    suspend fun waitNostrConnect() {
        val session = withContext(Dispatchers.IO) { engine.waitNostrconnect() }
        keepRemote(session)
    }

    private fun keepRemote(session: String) {
        secrets.delete()
        prefs.edit().remove(READONLY).apply()
        secrets.save(session, SecretStore.NIP46)
        npub = engine.npub()
    }

    fun logout() {
        prefs.edit().remove(READONLY).apply()
        engine.cancelNostrconnect()
        engine.logout()
        secrets.delete()
        secrets.delete(SecretStore.NIP46)
        npub = null
    }

    private companion object {
        const val READONLY = "readonlyNpub"
    }
}
