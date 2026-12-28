package io.kojira.nosnya

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.math.BigInteger
import java.net.URI
import java.net.URISyntaxException
import java.security.GeneralSecurityException
import java.security.Principal
import java.security.PublicKey
import java.security.cert.CRL
import java.security.cert.CRLSelector
import java.security.cert.CertSelector
import java.security.cert.CertStore
import java.security.cert.CertStoreException
import java.security.cert.CertStoreSpi
import java.security.cert.Certificate
import java.security.cert.CertificateFactory
import java.security.cert.X509CRL
import java.security.cert.X509CRLEntry
import java.security.cert.X509CRLSelector
import java.security.cert.X509Certificate
import java.util.Date
import javax.security.auth.x500.X500Principal

/**
 * Hands the certificate revocation list (CRL) of the certificate being checked to the OS's own
 * revocation check (PKIXRevocationChecker).
 *
 * Left to itself the OS downloads the list, turns every entry into Java objects (over 1 MB for a
 * 200 KB list) and keeps up to 750 lists until the heap is full. With this store it gets a [SlimCrl],
 * and what it keeps is about 1 KB.
 *
 * The OS still decides: it checks dates, issuer, distribution point and signature of the list and
 * looks the certificate up in it. Whenever this store has nothing to give (download failed, list too
 * big or unreadable, more than one address, ...) or the OS does not accept the list, the OS goes on
 * to download by itself, as without this store.
 */
class RevocationListStore : CertStore(Spi(), null, "NosnyaCRL", null) {
    private class Spi : CertStoreSpi(null) {
        override fun engineGetCertificates(selector: CertSelector?): Collection<Certificate> = emptyList()

        override fun engineGetCRLs(selector: CRLSelector?): Collection<CRL> {
            val cert = (selector as? X509CRLSelector)?.certificateChecking ?: return emptyList()
            try {
                val uri = revocationListUri(cert) ?: return emptyList()
                val list = download(uri) ?: return emptyList()
                val full = CertificateFactory.getInstance("X.509").generateCRL(ByteArrayInputStream(list)) as? X509CRL ?: return emptyList()
                val slim = SlimCrl(full, withOnlyEntriesOf(cert.serialNumber, full.encoded))
                return if (selector.match(slim)) listOf(slim) else emptyList()
            } catch (e: IOException) {
                throw CertStoreException(e)
            } catch (e: GeneralSecurityException) {
                throw CertStoreException(e)
            }
        }
    }
}

/** A bigger list is left to the OS. */
internal const val MAX_REVOCATION_LIST_BYTES = 10 * 1024 * 1024

/** Short: when this runs out, the OS tries again with its own 15 s. */
private const val TIMEOUT_MS = 5_000

private fun download(uri: URI): ByteArray? {
    val connection = uri.toURL().openConnection()
    connection.connectTimeout = TIMEOUT_MS
    connection.readTimeout = TIMEOUT_MS
    connection.getInputStream().use { input ->
        val out = ByteArrayOutputStream(maxOf(connection.contentLength.coerceAtMost(MAX_REVOCATION_LIST_BYTES), 32 * 1024))
        val buffer = ByteArray(16 * 1024)
        while (true) {
            val n = input.read(buffer)
            if (n < 0) return out.toByteArray()
            if (out.size() + n > MAX_REVOCATION_LIST_BYTES) return null
            out.write(buffer, 0, n)
        }
    }
}

/**
 * A list as the OS's parser gave it, except that [getEncoded], which the OS parses into Java objects
 * and keeps, returns [slim]. Signature check and lookups use the full list.
 */
private class SlimCrl(private val full: X509CRL, private val slim: ByteArray) : X509CRL() {
    override fun getEncoded(): ByteArray = slim.clone()
    override fun verify(key: PublicKey?) = full.verify(key)
    override fun verify(key: PublicKey?, sigProvider: String?) = full.verify(key, sigProvider)
    override fun isRevoked(cert: Certificate?): Boolean = full.isRevoked(cert)
    override fun getRevokedCertificate(serialNumber: BigInteger?): X509CRLEntry? = full.getRevokedCertificate(serialNumber)
    override fun getRevokedCertificate(certificate: X509Certificate?): X509CRLEntry? = full.getRevokedCertificate(certificate)
    override fun getRevokedCertificates(): Set<X509CRLEntry>? = full.revokedCertificates
    override fun getVersion(): Int = full.version
    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun getIssuerDN(): Principal? = full.issuerDN
    override fun getIssuerX500Principal(): X500Principal? = full.issuerX500Principal
    override fun getThisUpdate(): Date? = full.thisUpdate
    override fun getNextUpdate(): Date? = full.nextUpdate
    override fun getTBSCertList(): ByteArray = full.tbsCertList
    override fun getSignature(): ByteArray = full.signature
    override fun getSigAlgName(): String? = full.sigAlgName
    override fun getSigAlgOID(): String? = full.sigAlgOID
    override fun getSigAlgParams(): ByteArray? = full.sigAlgParams
    override fun getCriticalExtensionOIDs(): Set<String>? = full.criticalExtensionOIDs
    override fun getNonCriticalExtensionOIDs(): Set<String>? = full.nonCriticalExtensionOIDs
    override fun getExtensionValue(oid: String?): ByteArray? = full.getExtensionValue(oid)
    override fun hasUnsupportedCriticalExtension(): Boolean = full.hasUnsupportedCriticalExtension()
    override fun toString(): String = full.toString()
}

// ---------- DER (RFC 5280) ----------

private const val INTEGER = 0x02
private const val OCTET_STRING = 0x04
private const val SEQUENCE = 0x30
private const val CONTEXT_0 = 0xa0
private const val URI_NAME = 0x86

/** One DER element of [bytes]: header from [start], content from [content] up to [end]. */
private class Der(val bytes: ByteArray, val start: Int, limit: Int) {
    val tag: Int
    val content: Int
    val end: Int

    init {
        if (limit - start < 2) throw IOException("DER: cut off")
        tag = bytes[start].toInt() and 0xff
        val first = bytes[start + 1].toInt() and 0xff
        var length = first
        var at = start + 2
        if (first >= 0x80) {
            val count = first and 0x7f
            if (count !in 1..4 || count > limit - at) throw IOException("DER: length")
            length = 0
            repeat(count) { length = (length shl 8) or (bytes[at++].toInt() and 0xff) }
        }
        if (length < 0 || length > limit - at) throw IOException("DER: length")
        content = at
        end = at + length
    }

    fun children(): Sequence<Der> = sequence {
        var at = content
        while (at < end) {
            val child = Der(bytes, at, end)
            yield(child)
            at = child.end
        }
    }

    fun expect(expected: Int): Der = if (tag == expected) this else throw IOException("DER: tag $tag, not $expected")
}

/**
 * Where to get the list for [cert]: the address in its first distribution point. Null when that is
 * anything but a single http(s) address for all revocation reasons and signed by the certificate's
 * own issuer; those cases are left to the OS.
 */
internal fun revocationListUri(cert: X509Certificate): URI? {
    val value = cert.getExtensionValue("2.5.29.31") ?: return null
    val inner = Der(value, 0, value.size).expect(OCTET_STRING)
    val point = Der(value, inner.content, inner.end).expect(SEQUENCE).children().firstOrNull() ?: return null
    // no reasons [1] and no cRLIssuer [2] beside the name [0]
    val name = point.expect(SEQUENCE).children().toList().singleOrNull()?.takeIf { it.tag == CONTEXT_0 } ?: return null
    val fullName = name.children().singleOrNull()?.takeIf { it.tag == CONTEXT_0 } ?: return null
    val address = fullName.children().singleOrNull()?.takeIf { it.tag == URI_NAME } ?: return null
    val uri = try {
        URI(String(value, address.content, address.end - address.content, Charsets.US_ASCII))
    } catch (_: URISyntaxException) {
        return null
    }
    return uri.takeIf { it.scheme.equals("http", ignoreCase = true) || it.scheme.equals("https", ignoreCase = true) }
}

/**
 * The DER of a list with the entries of all other certificates left out. The entries of [serial] stay,
 * so that an OS version that looks into this copy finds them too.
 */
internal fun withOnlyEntriesOf(serial: BigInteger, list: ByteArray): ByteArray {
    val outer = Der(list, 0, list.size).expect(SEQUENCE)
    val parts = outer.children().toList()
    val body = ByteArrayOutputStream()
    var sequences = 0
    for (field in (parts.firstOrNull() ?: throw IOException("CRL: empty")).expect(SEQUENCE).children()) {
        // signature algorithm, issuer, then the entries (absent when there are none)
        if (field.tag != SEQUENCE || ++sequences < 3) {
            body.write(list, field.start, field.end - field.start)
            continue
        }
        val kept = ByteArrayOutputStream()
        val wanted = serial.toByteArray()
        for (entry in field.children()) {
            val number = Der(list, entry.expect(SEQUENCE).content, entry.end).expect(INTEGER)
            if (sameNumber(list, number, wanted)) kept.write(list, entry.start, entry.end - entry.start)
        }
        if (kept.size() > 0) body.writeSequence(kept.toByteArray())
    }
    val all = ByteArrayOutputStream()
    all.writeSequence(body.toByteArray())
    for (part in parts.drop(1)) all.write(list, part.start, part.end - part.start)
    return ByteArrayOutputStream().apply { writeSequence(all.toByteArray()) }.toByteArray()
}

private fun sameNumber(bytes: ByteArray, number: Der, wanted: ByteArray): Boolean {
    val length = number.end - number.content
    if (length == wanted.size) return wanted.indices.all { bytes[number.content + it] == wanted[it] }
    // not the shortest form: compare as numbers
    return length > wanted.size && BigInteger(bytes.copyOfRange(number.content, number.end)) == BigInteger(wanted)
}

private fun ByteArrayOutputStream.writeSequence(content: ByteArray) {
    write(SEQUENCE)
    if (content.size < 0x80) {
        write(content.size)
    } else {
        val length = BigInteger.valueOf(content.size.toLong()).toByteArray().dropWhile { it == 0.toByte() }.toByteArray()
        write(0x80 or length.size)
        write(length, 0, length.size)
    }
    write(content, 0, content.size)
}
