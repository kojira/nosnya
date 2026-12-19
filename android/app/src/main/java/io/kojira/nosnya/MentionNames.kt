package io.kojira.nosnya

import uniffi.nosnya_core.Engine

/**
 * Plain-text previews from the core (the reply line of a message, the target
 * line of a feed row) keep `nostr:npub…` / `nostr:nprofile…` as typed; these
 * become `@name`, as mentions read in the post body. Runs where the screen
 * reads from the engine (off the main thread), never in a row.
 */
object MentionNames {
    private val MENTION = Regex("(?:nostr:)?((?:npub|nprofile)1[02-9ac-hj-np-z]+)")

    fun readable(text: String, engine: Engine): String {
        if (!text.contains("npub1") && !text.contains("nprofile1")) return text
        return MENTION.replace(text) { m ->
            val hex = pubkeyHex(m.groupValues[1]) ?: return@replace m.value
            "@" + engine.authorName(hex)
        }
    }

    /** npub → 32-byte hex; nprofile → its special (type 0) TLV entry. */
    fun pubkeyHex(bech32: String): String? {
        val (hrp, data) = Bech32.decode(bech32) ?: return null
        val bytes = when (hrp) {
            "npub" -> data
            "nprofile" -> tlvSpecial(data)
            else -> null
        } ?: return null
        if (bytes.size != 32) return null
        return bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }

    private fun tlvSpecial(data: ByteArray): ByteArray? {
        var i = 0
        while (i + 2 <= data.size) {
            val type = data[i].toInt() and 0xff
            val len = data[i + 1].toInt() and 0xff
            if (i + 2 + len > data.size) return null
            if (type == 0) return data.copyOfRange(i + 2, i + 2 + len)
            i += 2 + len
        }
        return null
    }
}

/** BIP-173 bech32 decoding (NIP-19 entities), checksum verified. */
object Bech32 {
    private const val CHARSET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l"
    private val GEN = intArrayOf(0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3)

    /** (human-readable part, data bytes), or null when it is not valid bech32 */
    fun decode(s: String): Pair<String, ByteArray>? {
        val str = s.lowercase()
        val sep = str.lastIndexOf('1')
        if (sep < 1 || sep + 7 > str.length) return null
        val hrp = str.substring(0, sep)
        val values = IntArray(str.length - sep - 1)
        for (i in values.indices) {
            values[i] = CHARSET.indexOf(str[sep + 1 + i]).takeIf { it >= 0 } ?: return null
        }
        if (polymod(expand(hrp) + values) != 1) return null
        return hrp to (convertBits(values.copyOf(values.size - 6)) ?: return null)
    }

    private fun expand(hrp: String): IntArray =
        IntArray(hrp.length * 2 + 1) { i ->
            when {
                i < hrp.length -> hrp[i].code shr 5
                i == hrp.length -> 0
                else -> hrp[i - hrp.length - 1].code and 31
            }
        }

    private fun polymod(values: IntArray): Int {
        var chk = 1
        for (v in values) {
            val top = chk ushr 25
            chk = (chk and 0x1ffffff) shl 5 xor v
            for (i in 0 until 5) if ((top shr i) and 1 == 1) chk = chk xor GEN[i]
        }
        return chk
    }

    /** 5-bit groups → bytes; leftover bits must be zero padding */
    private fun convertBits(values: IntArray): ByteArray? {
        var acc = 0
        var bits = 0
        val out = ArrayList<Byte>(values.size * 5 / 8)
        for (v in values) {
            acc = (acc shl 5) or v
            bits += 5
            if (bits >= 8) {
                bits -= 8
                out.add(((acc shr bits) and 0xff).toByte())
            }
        }
        if (bits >= 5 || ((acc shl (8 - bits)) and 0xff) != 0) return null
        return out.toByteArray()
    }
}
