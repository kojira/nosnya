package io.kojira.nosnya

import android.content.Context
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONObject

/** Where this phone receives: the address and the keys the UnifiedPush library made for it. */
data class PushAddress(val endpoint: String, val p256dh: String, val auth: String)

/** Why nothing arrives although push is on, until the user registers again. */
enum class PushProblem {
    /** the distributor was uninstalled */
    Gone,
    /** the distributor ended the registration */
    Ended,
    /** the distributor refused or did not answer */
    Refused,
}

/**
 * What push notifications keep on this device. A message may start the process without the
 * app: this and the notification are all that is loaded then, not the [AppModel].
 */
class PushState private constructor(context: Context) {
    private val prefs = context.getSharedPreferences("push", Context.MODE_PRIVATE)
    private val secrets = SecretStore(context)

    /** what the user wants, whatever the login and the permission are */
    var enabled: Boolean
        get() = prefs.getBoolean("enabled", true)
        set(v) = prefs.edit { putBoolean("enabled", v) }
    var images: Boolean
        get() = prefs.getBoolean("images", true)
        set(v) = prefs.edit { putBoolean("images", v) }
    var permissionAsked: Boolean
        get() = prefs.getBoolean("permissionAsked", false)
        set(v) = prefs.edit { putBoolean("permissionAsked", v) }
    var account by text("account")
    /** stable while the settings change, never across accounts or turning push off */
    var session by text("session")
    var revision by text("revision")
    /** package name of the app that receives for us */
    var distributor by text("distributor")
    var problem: PushProblem?
        get() = prefs.getString("problem", null)?.let { name -> PushProblem.entries.find { it.name == name } }
        set(v) = prefs.edit { putString("problem", v?.name) }
    /** the server may have a registration, also when its answer was lost */
    var registered: Boolean
        get() = prefs.getBoolean("registered", false)
        set(v) = prefs.edit { putBoolean("registered", v) }
    /** the notifications already opened, the latest last */
    var tapped: List<String>
        get() = prefs.getString("tapped", null)?.split(",").orEmpty()
        set(v) = prefs.edit { putString("tapped", v.joinToString(",")) }
    /** the distributor has a registration of ours to end */
    var requested: Boolean
        get() = prefs.getBoolean("requested", false)
        set(v) = prefs.edit { putBoolean("requested", v) }
    var accepted: PushRules.Accepted?
        get() = prefs.getString("accepted", null)?.let { PushRules.Accepted(it, prefs.getLong("acceptedAt", 0)) }
        set(v) = prefs.edit { putString("accepted", v?.fingerprint); putLong("acceptedAt", v?.at ?: 0) }
    /** read up to here, not yet told to the server (milliseconds) */
    var readThrough: Long?
        get() = prefs.getLong("readThrough", 0).takeIf { it > 0 }
        set(v) = prefs.edit { putLong("readThrough", v ?: 0) }

    var channels: Set<String>
        get() = prefs.getString("channels", null)?.let { s -> JSONArray(s).let { a -> List(a.length(), a::getString).toSet() } }.orEmpty()
        set(v) = prefs.edit { putString("channels", JSONArray(v).toString()) }
    /** author → bits: 1 replies too, 2 public chat too */
    var authors: Map<String, Int>
        get() = map("authors", JSONObject::getInt)
        set(v) = prefs.edit { putString("authors", JSONObject(v).toString()) }
    /** author → since when their posts are in the notifications tab */
    var authorStarts: Map<String, Long>
        get() = map("authorStarts", JSONObject::getLong)
        set(v) = prefs.edit { putString("authorStarts", JSONObject(v).toString()) }
    /** keyword → only from people I follow */
    var keywords: Map<String, Boolean>
        get() = map("keywords", JSONObject::getBoolean)
        set(v) = prefs.edit { putString("keywords", JSONObject(v).toString()) }

    private var addressRead = false
    private var addressKept: PushAddress? = null

    /** Who knows it can send to this phone: sealed like the keys. */
    @get:Synchronized
    @set:Synchronized
    var address: PushAddress?
        get() {
            if (!addressRead) {
                addressRead = true
                addressKept = secrets.load(ADDRESS)?.let { s -> runCatching { JSONArray(s).let { PushAddress(it.getString(0), it.getString(1), it.getString(2)) } }.getOrNull() }
            }
            return addressKept
        }
        set(v) {
            addressRead = true
            addressKept = v
            if (v == null) secrets.delete(ADDRESS) else secrets.save(JSONArray(listOf(v.endpoint, v.p256dh, v.auth)).toString(), ADDRESS)
        }

    /** The key that signs for this installation; `create` makes one when there is none that can be read. */
    fun installationKey(create: Boolean, random: () -> String): String? =
        secrets.load(KEY) ?: if (create) random().takeIf { secrets.saveNow(it, KEY) } else null

    /** Reserved before anything is sent; gaps do no harm. Null when it cannot be kept. */
    fun nextSequence(nowMs: Long): Long? {
        val last = secrets.load(SEQUENCE)?.toLongOrNull() ?: 0
        return maxOf(last + 1, nowMs).takeIf { secrets.saveNow(it.toString(), SEQUENCE) }
    }

    /** What was chosen for one account goes with it. */
    fun forgetChoices() = prefs.edit { listOf("channels", "authors", "authorStarts", "keywords").forEach(::remove) }

    private fun <T> map(key: String, read: (JSONObject, String) -> T): Map<String, T> {
        val json = JSONObject(prefs.getString(key, null) ?: return emptyMap())
        return json.keys().asSequence().associateWith { read(json, it) }
    }

    private fun text(key: String) = Text(key)

    private inner class Text(private val key: String) {
        operator fun getValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>): String? = prefs.getString(key, null)
        operator fun setValue(thisRef: Any?, property: kotlin.reflect.KProperty<*>, value: String?) = prefs.edit { putString(key, value) }
    }

    companion object {
        private const val KEY = "push-installation-key"
        private const val SEQUENCE = "push-installation-sequence"
        private const val ADDRESS = "push-address"
        private var instance: PushState? = null

        /** One for the process: the app and [PushReceiver] see each other's changes. */
        @Synchronized
        fun of(context: Context): PushState = instance ?: PushState(context.applicationContext).also { instance = it }
    }
}
