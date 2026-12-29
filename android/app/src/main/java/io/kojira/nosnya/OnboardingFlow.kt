package io.kojira.nosnya

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.nosnya_core.FeaturedChannels
import uniffi.nosnya_core.deriveLoginNsec
import java.util.Locale

enum class OnboardingMode {
    /** first launch: everything */
    Full,
    /** the terms changed: only the promises */
    TermsOnly,
    /** looking around without an account, then tried to write: from "how to start", no promises */
    StartWriting,
}

enum class OnboardingStep { Nostr, Start, Profile, NewAccount, Login, AccountLogin, Signer, Channels, Notify, Rules, Terms }

/** How the person started (decides what the channel screen offers). */
enum class OnboardingPath { New, Login, Look }

/** What the account form is doing, in order. */
enum class AccountStage { Key, Icon, Profile }

/**
 * The state of the onboarding (iOS OnboardingView). Held by the AppModel, so it and its running
 * work outlive a rotation. [save] is what survives the end of the process: never the password,
 * the secret emoji or the nsec.
 */
class OnboardingFlow(private val model: AppModel, private val app: Context, val mode: OnboardingMode) {
    private val scope: CoroutineScope = MainScope()

    val stack = mutableStateListOf<OnboardingStep>()
    private var path = if (mode == OnboardingMode.StartWriting) OnboardingPath.New else OnboardingPath.Look

    var displayName by mutableStateOf("")
    var icon by mutableStateOf<Uri?>(null)
        private set
    var iconPreview by mutableStateOf<Bitmap?>(null)
        private set
    var iconUnreadable by mutableStateOf(false)
        private set

    var account by mutableStateOf("")

    // secrets: in memory only (an nsec may be pasted into the npub field by mistake)
    var npub by mutableStateOf("")
    var password by mutableStateOf("")
    var nsec by mutableStateOf("")
    val emoji = mutableStateListOf<String>()
    var noted by mutableStateOf(false)

    var stage by mutableStateOf<AccountStage?>(null)
        private set
    var accountError by mutableStateOf<String?>(null)
        private set

    /** the icon or the profile did not go out: said on the screens that follow */
    var notice by mutableStateOf<Int?>(null)
        private set

    var featured by mutableStateOf<FeaturedChannels?>(null)
        private set
    private var loadingFeatured: Job? = null
    val picked = mutableStateListOf<String>()
    private var waiting by mutableStateOf<Job?>(null)

    /** waiting for the featured channels before the next screen */
    val busy: Boolean get() = waiting != null
    val canJoin: Boolean get() = path != OnboardingPath.Look

    /** Back goes one screen back; only the welcome and changed terms leave it to the system (the app closes). */
    val handlesBack: Boolean get() = stack.isNotEmpty() || mode == OnboardingMode.StartWriting

    fun push(step: OnboardingStep) {
        if (stack.lastOrNull() != step) stack.add(step)
    }

    fun back() {
        // the account is being made: it goes on by itself in a moment
        if (stage != null) return
        waiting?.cancel()
        waiting = null
        if (stack.isEmpty()) finish(agreed = false) else stack.removeAt(stack.lastIndex)
    }

    fun startNew() {
        path = OnboardingPath.New
        push(OnboardingStep.Profile)
    }

    fun startLogin() {
        path = OnboardingPath.Login
        push(OnboardingStep.Login)
    }

    fun look() {
        path = OnboardingPath.Look
        // read-only login after trying to write: nothing more to agree to
        if (mode == OnboardingMode.StartWriting) finish(agreed = false)
        else withFeatured { any -> push(if (any) OnboardingStep.Channels else OnboardingStep.Rules) }
    }

    fun pickIcon(uri: Uri) {
        // so it can still be read if the system ends the app before it is uploaded
        runCatching { app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        scope.launch {
            val thumb = withContext(Dispatchers.IO) { ImageCompressor.decode(app.contentResolver, uri, ICON_PREVIEW_PX) }
            iconUnreadable = thumb == null
            if (thumb != null) {
                icon = uri
                iconPreview = thumb
            }
        }
    }

    fun ready(creating: Boolean): Boolean =
        account.isNotBlank() && password.codePointCount(0, password.length) >= PasswordStrength.MIN_CHARS && emoji.size >= MIN_EMOJI &&
            (!creating || (PasswordStrength.of(password) != PasswordStrength.Weak && noted))

    /** Works out the key from the three secrets and logs in; a new account also sends its icon and name. */
    fun runAccount(creating: Boolean) {
        if (stage != null || busy || !ready(creating)) return
        stage = AccountStage.Key
        accountError = null
        notice = null
        val name = account
        val secret = password
        val extra = emoji.joinToString("")
        scope.launch {
            try {
                // Argon2id: about a second and 64 MiB, never on the main thread
                val key = withContext(Dispatchers.Default) { deriveLoginNsec(name, secret, extra) }
                model.login(key)
                if (creating) sendProfile()
                afterSignIn()
            } catch (e: Exception) {
                accountError = coreMessage(e)
            } finally {
                stage = null
            }
        }
    }

    private suspend fun sendProfile() {
        var picture = ""
        icon?.let { uri ->
            stage = AccountStage.Icon
            picture = uploadIcon(uri) ?: ""
            if (picture.isEmpty()) notice = R.string.ob_icon_failed
        }
        stage = AccountStage.Profile
        val name = displayName.trim()
        runCatching {
            model.read { engine ->
                // the same three secrets may already have a profile: only these two fields change
                val now = engine.myProfileFields()
                engine.updateProfile(now.copy(displayName = name.ifEmpty { now.displayName }, picture = picture.ifEmpty { now.picture }))
            }
        }.onFailure { notice = R.string.ob_profile_failed }
    }

    /** The URL, or null when it failed or took too long (the account goes on without it). */
    private suspend fun uploadIcon(uri: Uri): String? {
        val level = Compression.of(model.settings.imageCompression)
        val server = model.blossomServer
        val upload = scope.async(Dispatchers.IO) {
            runCatching {
                val resolver = app.contentResolver
                ImageCompressor.compress(resolver, uri, resolver.getType(uri), level)?.let { (data, mime) -> model.engine.uploadMedia(data, mime, server).url }
            }.getOrNull()
        }
        return withTimeoutOrNull(UPLOAD_TIMEOUT_MS) { upload.await() }
    }

    /** Throws when the key cannot be read. */
    fun loginNsec() {
        model.login(nsec)
        nsec = ""
        afterSignIn()
    }

    /** Throws when the npub cannot be read. */
    fun loginReadonly() {
        model.loginReadonly(npub)
        look()
    }

    fun afterSignIn() {
        if (model.npub == null || stack.any { it in listOf(OnboardingStep.Channels, OnboardingStep.Notify, OnboardingStep.Rules) }) return
        withFeatured { any -> if (any) push(OnboardingStep.Channels) else afterChannels() }
    }

    fun channelsDone() {
        val f = featured
        if (canJoin && f != null) {
            val ids = f.defaults.map { it.id } + f.picks.map { it.id }.filter { it in picked }
            // adds to the list on the relays (kind 10005), never replaces it
            scope.launch { runCatching { model.read { it.joinChannels(ids) } } }
        }
        if (canJoin) afterChannels() else push(OnboardingStep.Rules)
    }

    private fun afterChannels() {
        if (model.push != null) push(OnboardingStep.Notify) else afterNotify()
    }

    /** The answer on the notifications screen; the system's own question comes after the promises. */
    fun notifyDone(on: Boolean) {
        model.push?.choose(on)
        afterNotify()
    }

    private fun afterNotify() {
        // started writing after looking around: the promises were agreed already
        if (mode == OnboardingMode.StartWriting) finish(agreed = false) else push(OnboardingStep.Rules)
    }

    fun finish(agreed: Boolean) {
        // no screen left to say it on
        if (mode == OnboardingMode.StartWriting && OnboardingStep.Channels !in stack && OnboardingStep.Notify !in stack) {
            notice?.let { Toast.makeText(app, MainActivity.localized(app, model.settings.language).getString(it), Toast.LENGTH_LONG).show() }
        }
        if (agreed) model.settings.termsAccepted = TERMS_VERSION
        model.endOnboarding()
    }

    /** Asks the relays for the featured channels, once, from "how to start" on. */
    fun loadFeatured() {
        if (featured != null || loadingFeatured != null) return
        val language = if (appLocale.language == "ja") "ja" else "en"
        loadingFeatured = scope.launch { featured = model.read { it.featuredChannels(language) } }
    }

    /** The channel screen is skipped while curators feature nothing. */
    private fun withFeatured(go: (Boolean) -> Unit) {
        if (busy) return
        loadFeatured()
        waiting = scope.launch {
            loadingFeatured?.join()
            waiting = null
            go(featured?.let { it.defaults.isNotEmpty() || it.picks.isNotEmpty() } == true)
        }
    }

    /** What may be written to the activity's saved state: no secrets. */
    fun save(): Bundle = Bundle().apply {
        putString("mode", mode.name)
        putString("path", path.name)
        putStringArrayList("stack", ArrayList(stack.map { it.name }))
        putString("displayName", displayName)
        putString("icon", icon?.toString())
        putString("account", account)
        putStringArrayList("picked", ArrayList(picked))
        notice?.let { putString("notice", if (it == R.string.ob_icon_failed) "icon" else "profile") }
    }

    companion object {
        const val MIN_EMOJI = 4
        const val MAX_EMOJI = 8
        private const val ICON_PREVIEW_PX = 240
        private const val UPLOAD_TIMEOUT_MS = 30_000L

        /** After the system ended the app: the same screen and inputs, without the secrets. */
        fun restore(model: AppModel, app: Context, saved: Bundle): OnboardingFlow? = runCatching {
            OnboardingFlow(model, app, OnboardingMode.valueOf(saved.getString("mode")!!)).apply {
                path = OnboardingPath.valueOf(saved.getString("path")!!)
                displayName = saved.getString("displayName") ?: ""
                account = saved.getString("account") ?: ""
                saved.getStringArrayList("picked")?.let { picked.addAll(it) }
                notice = when (saved.getString("notice")) {
                    "icon" -> R.string.ob_icon_failed
                    "profile" -> R.string.ob_profile_failed
                    else -> null
                }
                saved.getStringArrayList("stack")?.forEach { stack.add(OnboardingStep.valueOf(it)) }
                saved.getString("icon")?.let { pickIcon(it.toUri()) }
                if (OnboardingStep.Start in stack || mode == OnboardingMode.StartWriting) loadFeatured()
            }
        }.getOrNull()
    }
}

/** Password strength: only a rough guide, without bits (iOS PasswordStrength). */
enum class PasswordStrength {
    Weak, Fair, Strong;

    companion object {
        const val MIN_CHARS = 8
        private val COMMON = setOf(
            "password", "password1", "12345678", "123456789", "1234567890", "qwertyui", "qwerty123", "11111111", "abcdefgh", "abcd1234", "iloveyou", "sunshine",
            "princess", "football", "baseball", "welcome1", "passw0rd", "letmein1", "nostrnostr", "asdfghjk", "zxcvbnm1", "00000000", "87654321", "aaaaaaaa",
        )

        fun of(password: String): PasswordStrength {
            val chars = password.codePoints().toArray()
            if (chars.size < MIN_CHARS || chars.distinct().size <= 2 || password.lowercase(Locale.ROOT) in COMMON) return Weak
            // 12345678, abcdefgh: each character one after the last
            if ((1 until chars.size).all { kotlin.math.abs(chars[it] - chars[it - 1]) == 1 }) return Weak
            val kinds = listOf<(Int) -> Boolean>(
                Character::isLowerCase, Character::isUpperCase, Character::isDigit, { !Character.isLetterOrDigit(it) }, { it > 0x7f },
            ).count { kind -> chars.any(kind) }
            return when {
                kinds <= 1 && chars.size < 12 -> Weak
                (chars.size >= 12 && kinds >= 2) || (kinds >= 3 && chars.size >= 10) -> Strong
                else -> Fair
            }
        }
    }
}
