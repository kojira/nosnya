// The OS's revocation check with and without RevocationListStore must come to the same verdict.
// Certificates and lists of a throwaway CA, served from this process. scripts/revocation-list-test-android.sh
import io.kojira.nosnya.MAX_REVOCATION_LIST_BYTES
import io.kojira.nosnya.RevocationListStore
import java.io.ByteArrayInputStream
import java.math.BigInteger
import java.net.InetAddress
import java.net.ServerSocket
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.Signature
import java.security.cert.CertPathValidator
import java.security.cert.CertPathValidatorException
import java.security.cert.CertificateFactory
import java.security.cert.PKIXParameters
import java.security.cert.PKIXRevocationChecker
import java.security.cert.TrustAnchor
import java.security.cert.X509Certificate
import java.text.SimpleDateFormat
import java.util.Collections
import java.util.Date
import java.util.EnumSet
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread
import kotlin.system.exitProcess

// ---------- DER writing ----------
fun der(tag: Int, vararg parts: ByteArray): ByteArray {
    val size = parts.sumOf { it.size }
    val length = if (size < 0x80) byteArrayOf(size.toByte()) else {
        val n = BigInteger.valueOf(size.toLong()).toByteArray().dropWhile { it == 0.toByte() }.toByteArray()
        byteArrayOf((0x80 or n.size).toByte()) + n
    }
    val out = java.io.ByteArrayOutputStream(size + 6)
    out.write(tag)
    out.write(length, 0, length.size)
    for (p in parts) out.write(p, 0, p.size)
    return out.toByteArray()
}
fun seq(vararg parts: ByteArray) = der(0x30, *parts)
fun int(n: BigInteger) = der(2, n.toByteArray())
fun oid(s: String): ByteArray {
    val n = s.split(".").map { it.toInt() }
    val b = ArrayList<Byte>()
    for (v in listOf(n[0] * 40 + n[1]) + n.drop(2)) {
        val g = ArrayList<Byte>()
        var x = v
        g.add((x and 0x7f).toByte()); x = x shr 7
        while (x > 0) { g.add(((x and 0x7f) or 0x80).toByte()); x = x shr 7 }
        b.addAll(g.reversed())
    }
    return der(6, b.toByteArray())
}
fun time(d: Date) = der(0x17, SimpleDateFormat("yyMMddHHmmss'Z'").apply { timeZone = TimeZone.getTimeZone("UTC") }.format(d).toByteArray())
fun name(cn: String) = seq(der(0x31, seq(oid("2.5.4.3"), der(0x0c, cn.toByteArray()))))
fun ext(id: String, critical: Boolean, value: ByteArray) = if (critical) seq(oid(id), der(1, byteArrayOf(-1)), der(4, value)) else seq(oid(id), der(4, value))
val ALG = seq(oid("1.2.840.10045.4.3.2"))
fun signed(body: ByteArray, by: KeyPair): ByteArray {
    val s = Signature.getInstance("SHA256withECDSA").run { initSign(by.private); update(body); sign() }
    return seq(body, ALG, der(3, byteArrayOf(0), s))
}

const val DAY = 86_400_000L
val now = System.currentTimeMillis()
fun day(n: Int) = Date(now + n * DAY)
fun key(): KeyPair = KeyPairGenerator.getInstance("EC").apply { initialize(256) }.generateKeyPair()

fun cert(subject: String, key: KeyPair, issuer: String, by: KeyPair, serial: BigInteger, ca: Boolean, vararg more: ByteArray): X509Certificate {
    val exts = listOf(
        ext("2.5.29.19", true, if (ca) seq(der(1, byteArrayOf(-1))) else seq()),
        ext("2.5.29.15", true, if (ca) der(3, byteArrayOf(1, 6)) else der(3, byteArrayOf(7, 0x80.toByte()))),
    ) + more
    val body = seq(der(0xa0, int(BigInteger.TWO)), int(serial), ALG, name(issuer), seq(time(day(-30)), time(day(60))), name(subject), key.public.encoded, der(0xa3, seq(*exts.toTypedArray())))
    return CertificateFactory.getInstance("X.509").generateCertificate(ByteArrayInputStream(signed(body, by))) as X509Certificate
}
fun uri(s: String) = der(0x86, s.toByteArray())
fun point(vararg names: ByteArray, more: ByteArray = byteArrayOf()) = seq(der(0xa0, der(0xa0, *names)), more)
fun points(vararg p: ByteArray) = ext("2.5.29.31", false, seq(*p))
fun ocsp(url: String) = ext("1.3.6.1.5.5.7.1.1", false, seq(seq(oid("1.3.6.1.5.5.7.48.1"), uri(url))))

fun entry(serial: BigInteger, at: Date = day(-2), vararg exts: ByteArray) = if (exts.isEmpty()) seq(int(serial), time(at)) else seq(int(serial), time(at), seq(*exts))
fun list(entries: List<ByteArray>, issuer: String = "Test Issuer", by: KeyPair = issuerKey, from: Date = day(-1), until: Date = day(5), exts: List<ByteArray> = emptyList()): ByteArray {
    val e = listOf(ext("2.5.29.20", false, int(BigInteger.TEN))) + exts
    val revoked = if (entries.isEmpty()) byteArrayOf() else seq(*entries.toTypedArray())
    return signed(seq(int(BigInteger.ONE), ALG, name(issuer), time(from), time(until), revoked, der(0xa0, seq(*e.toTypedArray()))), by)
}

// ---------- the CA ----------
val rootKey = key()
val issuerKey = key()
val otherKey = key()
val root = cert("Test Root", rootKey, "Test Root", rootKey, BigInteger.ONE, true)
val issuer = cert("Test Issuer", issuerKey, "Test Root", rootKey, BigInteger.TWO, true)
val others = List(300) { BigInteger(120, java.util.Random(it.toLong())).setBit(119) }
fun many(count: Int, extra: ByteArray? = null) = ArrayList<ByteArray>(count + 1).apply {
    repeat(count) { add(entry(BigInteger.valueOf(it.toLong()).setBit(118))) }
    if (extra != null) add(size / 2, extra)
}

// ---------- the server ----------
val lists = ConcurrentHashMap<String, ByteArray>()
val requests: MutableList<String> = Collections.synchronizedList(ArrayList())
val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
val base = "http://127.0.0.1:${server.localPort}"
val refused = ServerSocket(0).use { "http://127.0.0.1:${it.localPort}" }
fun serve() = thread(isDaemon = true) {
    while (true) {
        val s = server.accept()
        thread(isDaemon = true) {
            try {
                s.use {
                    val r = it.getInputStream().bufferedReader()
                    val path = r.readLine().split(" ")[1]
                    while (!r.readLine().isNullOrEmpty()) { }
                    requests.add(path)
                    val body = lists[path]
                    val out = it.getOutputStream()
                    out.write("HTTP/1.1 ${if (body == null) "404 Not Found" else "200 OK"}\r\nContent-Length: ${body?.size ?: 0}\r\nConnection: close\r\n\r\n".toByteArray())
                    body?.let(out::write)
                    out.flush()
                }
            } catch (_: Exception) {
                // the client hung up
            }
        }
    }
}

/** The same options as org.rustls.platformverifier.CertificateVerifier. */
fun verdict(leaf: X509Certificate, store: Boolean): String {
    val validator = CertPathValidator.getInstance("PKIX")
    val checker = validator.revocationChecker as PKIXRevocationChecker
    checker.options = EnumSet.of(PKIXRevocationChecker.Option.SOFT_FAIL, PKIXRevocationChecker.Option.ONLY_END_ENTITY)
    val parameters = PKIXParameters(setOf(TrustAnchor(root, null)))
    if (store) parameters.addCertStore(RevocationListStore())
    parameters.certPathCheckers = listOf(checker)
    parameters.isRevocationEnabled = false
    return try {
        validator.validate(CertificateFactory.getInstance("X.509").generateCertPath(listOf(leaf, issuer)), parameters)
        "ok"
    } catch (e: CertPathValidatorException) {
        if (e.reason == CertPathValidatorException.BasicReason.REVOKED) "revoked" else "refused"
    }
}

var failed = 0
var serials = 1000L

/** [requests]: how often the list is asked for with the store; 1 means the OS took what the store gave. */
fun case(title: String, expected: String, asked: Int?, exts: (String) -> List<ByteArray>, body: (BigInteger) -> ByteArray?) {
    val serial = BigInteger.valueOf(serials++).setBit(100)
    val got = listOf(false, true).map { store ->
        // its own address and certificate per run: the OS remembers lists by address for 30 s
        val path = "/$serial-$store.crl"
        body(serial)?.let { lists[path] = it }
        val leaf = cert("leaf.example", otherKey, "Test Issuer", issuerKey, serial, false, *exts(base + path).toTypedArray())
        requests.clear()
        val v = verdict(leaf, store)
        lists.remove(path)
        v to requests.count { it == path }
    }
    val ok = got.all { it.first == expected } && (asked == null || got[1].second == asked)
    if (!ok) failed++
    println("${if (ok) "ok  " else "FAIL"} $title: without the store ${got[0]}, with it ${got[1]}, expected $expected")
}

/** With "no-big" (for a phone, where the OS runs out of memory on such a list) the too big ones are left out. */
fun main(args: Array<String>) {
    serve()
    val one = { u: String -> listOf(points(point(uri(u)))) }
    val rest = others.map { entry(it) }
    fun with(s: BigInteger, vararg e: ByteArray) = rest.take(150) + entry(s, day(-2), *e) + rest.drop(150)

    case("not in the list", "ok", 1, one) { list(rest) }
    case("empty list", "ok", 1, one) { list(emptyList()) }
    case("revoked", "revoked", 1, one) { list(with(it)) }
    case("revoked, only entry", "revoked", 1, one) { list(listOf(entry(it))) }
    case("revoked, with a reason", "revoked", 1, one) { s -> list(with(s, ext("2.5.29.21", false, der(10, byteArrayOf(1))))) }
    case("revoked from tomorrow on", "ok", 1, one) { list(rest + entry(it, day(1))) }
    case("list of 100,000", "ok", 1, one) { list(many(100_000)) }
    case("list of 100,000, revoked", "revoked", 1, one) { list(many(100_000, entry(it))) }
    // over the limit: both the store and the OS ask
    val big = { s: BigInteger, r: Boolean -> list(many(330_000, if (r) entry(s) else null)).also { check(it.size > MAX_REVOCATION_LIST_BYTES) } }
    if ("no-big" !in args) {
        case("too big for the store", "ok", 2, one) { big(it, false) }
        case("too big for the store, revoked", "revoked", 2, one) { big(it, true) }
    }

    // lists the OS must not trust: no OCSP address, so an unknown status is a refusal, today as well
    case("signature broken", "refused", 2, one) { list(rest).also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() } }
    case("entry removed after signing", "refused", 2, one) { s ->
        val whole = list(with(s))
        val gone = list(rest)
        // body of the clean list, signature of the other one
        val sig = whole.copyOfRange(whole.size - 72, whole.size)
        gone.copyOf(gone.size - 72) + sig
    }
    case("signed by another key under the issuer's name", "refused", 2, one) { list(rest, by = otherKey) }
    case("expired", "refused", 2, one) { list(rest, from = day(-9), until = day(-2)) }
    case("expired, revoked in it", "refused", 2, one) { list(with(it), from = day(-9), until = day(-2)) }
    case("another issuer", "refused", 2, one) { list(rest, issuer = "Someone Else", by = otherKey) }
    case("unknown critical extension", "refused", 2, one) { list(rest, exts = listOf(ext("1.2.3.4", true, seq()))) }
    case("issued for another address", "refused", 2, one) { list(rest, exts = listOf(ext("2.5.29.28", true, seq(der(0xa0, der(0xa0, uri("http://elsewhere.example/a.crl"))))))) }
    case("only for CA certificates", "refused", 2, one) { list(rest, exts = listOf(ext("2.5.29.28", true, seq(der(0x82, byteArrayOf(-1)))))) }
    case("404", "refused", 2, one) { null }
    case("not a list", "refused", 2, one) { "<html>".toByteArray() }
    case("cut off", "refused", 2, one) { list(rest).let { it.copyOf(it.size / 2) } }
    case("nobody answers", "refused", 0, { listOf(points(point(uri("$refused/a.crl")))) }) { null }
    case("no list named", "refused", 0, { emptyList() }) { null }

    // with an OCSP address that does not answer: soft failure
    val both = { u: String -> listOf(points(point(uri(u))), ocsp("$refused/ocsp")) }
    case("OCSP down, not in the list", "ok", 1, both) { list(rest) }
    case("OCSP down, revoked", "revoked", 1, both) { list(with(it)) }
    case("OCSP down, 404", "ok", 2, both) { null }

    // addresses the store leaves to the OS, or where the first one fails
    case("two addresses in a point", "revoked", 1, { u -> listOf(points(point(uri("$refused/a.crl"), uri(u)))) }) { list(with(it)) }
    case("second point, first one down", "revoked", 1, { u -> listOf(points(point(uri("$refused/a.crl")), point(uri(u)))) }) { list(with(it)) }
    case("some reasons only", "refused", null, { u -> listOf(points(point(uri(u), more = der(0x81, byteArrayOf(1, 6))))) }) { list(rest) }
    case("another list issuer", "refused", null, { u -> listOf(points(point(uri(u), more = der(0xa2, der(0xa4, name("Someone Else")))))) }) { list(rest, issuer = "Someone Else", by = otherKey) }

    println(if (failed == 0) "== revocation lists OK" else "== FAILED: $failed")
    exitProcess(if (failed == 0) 0 else 1)
}
