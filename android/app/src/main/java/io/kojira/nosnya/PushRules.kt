package io.kojira.nosnya

import java.net.InetAddress
import java.net.URI
import java.security.MessageDigest

/** The decisions of push notifications that need no Android (android/PushRulesTests). Times are Unix seconds. */
object PushRules {
    /** Raise when the app must register again although the settings are the same. */
    private const val FORMAT = "1"
    /** The server may have dropped the registration (the distributor said the address is gone). */
    const val LIFETIME = 7 * 86_400L
    /** The phone's clock may differ this much from the server's; registering needs the same. */
    const val CLOCK_DIFFERENCE = 60L
    const val KEYWORDS_MAX = 3
    const val AUTHORS_MAX = 128
    private const val KEYWORD_BYTES = 192
    private const val URL_BYTES = 1024

    enum class Step {
        /** The server has these settings. */
        Keep,
        /** The mutes are still being read; sending now would drop those the server has. */
        Wait,
        /** The account did not sign these settings; only the user asks again. */
        Declined,
        Send,
    }

    /** The registration the server last accepted. Kept across launches, so the same settings are not sent, and not signed, again. */
    data class Accepted(val fingerprint: String, val at: Long)

    /** Only a hash is stored: the parts hold the address of the phone, people and words. */
    fun fingerprint(parts: List<String>): String {
        val hash = MessageDigest.getInstance("SHA-256")
        (listOf(FORMAT) + parts).forEach { part ->
            val bytes = part.toByteArray()
            hash.update("${bytes.size}:".toByteArray())
            hash.update(bytes)
        }
        return hash.digest().joinToString("") { "%02x".format(it) }
    }

    fun step(fingerprint: String, accepted: Accepted?, readingMutes: Boolean, declined: String?, now: Long): Step = when {
        readingMutes -> Step.Wait
        // a date in the future comes from a clock that was wrong
        accepted?.fingerprint == fingerprint && now - accepted.at in 0 until LIFETIME -> Step.Keep
        declined == fingerprint -> Step.Declined
        else -> Step.Send
    }

    /** `proof` is the session or the registration a message was made for: only those of the account in use are shown. */
    fun shows(proof: String?, session: String?, revision: String?, expires: Long, now: Long): Boolean =
        proof != null && (proof == session || proof == revision) && now <= expires + CLOCK_DIFFERENCE

    fun isId(value: String?): Boolean = value?.length == 64 && value.all { it in '0'..'9' || it in 'a'..'f' }

    fun validKeyword(term: String, others: Collection<String>): Boolean =
        term.isNotEmpty() && term.toByteArray().size <= KEYWORD_BYTES && term.none(Char::isISOControl) && others.none { it.equals(term, ignoreCase = true) }

    /** The URL of a picture that may be loaded for a notification: https on the usual port of a named host. */
    fun imageUrl(value: String?): String? {
        if (value == null || value.toByteArray().size > URL_BYTES) return null
        val uri = runCatching { URI(value) }.getOrNull() ?: return null
        val host = uri.host?.lowercase() ?: return null
        val named = host.contains('.') && !host.endsWith(".") && !host.endsWith(".local") &&
            host.all { it in 'a'..'z' || it in '0'..'9' || it == '-' || it == '.' } &&
            // an IP address, which would not be looked up and checked
            host.substringAfterLast('.').any { it in 'a'..'z' }
        return value.takeIf { uri.scheme.equals("https", ignoreCase = true) && uri.port == -1 && uri.userInfo == null && named }
    }

    /** Reachable on the internet: not this phone, its network or a reserved range (iOS PublicImage.address). */
    fun isPublic(address: InetAddress): Boolean {
        val b = address.address.map { it.toInt() and 0xff }
        if (b.size == 4) {
            return when (b[0]) {
                0, 10, 127 -> false
                100 -> b[1] !in 64..127
                169 -> b[1] != 254
                172 -> b[1] !in 16..31
                192 -> b[1] != 168 && !(b[1] == 0) && !(b[1] == 88 && b[2] == 99)
                198 -> b[1] !in 18..19 && !(b[1] == 51 && b[2] == 100)
                203 -> !(b[1] == 0 && b[2] == 113)
                else -> b[0] < 224
            }
        }
        // global unicast, without the forms that carry an IPv4 address and documentation
        return b[0] in 32..63 && !(b[0] == 63 && b[1] >= 240) &&
            !(b[0] == 32 && (b[1] == 2 || (b[1] == 1 && (b[2] < 2 || (b[2] == 13 && b[3] == 184)))))
    }
}
