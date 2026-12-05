// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.pairv2

import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import org.bouncycastle.crypto.ec.CustomNamedCurves
import org.bouncycastle.math.ec.ECPoint
import org.bouncycastle.math.ec.FixedPointCombMultiplier

/**
 * Pairing a phone by code, version 2: SPAKE2 as in RFC 9382, suite
 * SPAKE2-P256-SHA256-HKDF-SHA256-HMAC-SHA256, no AAD. Bageo's side is
 * `crates/agent/src/pair_v2.rs`; both pass the RFC's test vectors (appendix B) and
 * the same fixed vectors of this protocol.
 *
 * - The phone is A (masks with M), Bageo is B (masks with N).
 * - A = [PHONE_ID]; B = `bageo-pair-v2:host:` + the SHA-256 of the TLS certificate the
 *   phone saw (lowercase hex), so someone in between with another certificate gets
 *   other keys.
 * - w = SHA-512(`bageo-pair-v2|w|` + code), read as a big-endian number, mod n.
 * - Points are SEC1 uncompressed (65 bytes); a received one must be on the curve and
 *   not the point at infinity. x is fresh for every pairing, uniform in [1, n-1].
 * - TT, Ke || Ka = SHA-256(TT), KcA || KcB = HKDF(Ka, nil, "ConfirmationKeys", 32),
 *   cA = HMAC(KcA, TT), cB = HMAC(KcB, TT).
 *
 * Curve arithmetic is BouncyCastle's lightweight API (no security provider is
 * registered). Plain JVM, so the unit tests run the exact code the app runs.
 */
object Spake2 {
    const val PHONE_ID = "bageo-pair-v2:phone"
    private const val HOST_ID_PREFIX = "bageo-pair-v2:host:"
    private const val W_PREFIX = "bageo-pair-v2|w|"
    private val CONFIRMATION_INFO = "ConfirmationKeys".toByteArray(Charsets.US_ASCII)

    /** RFC 9382 section 6, P-256 (compressed SEC1). */
    private const val M_SEC1 = "02886e2f97ace46e55ba9dd7242579f2993b64e16ef3dcab95afd497333d8fa12f"
    private const val N_SEC1 = "03d8bbd6c639c62937b04d997f38c3770719c629d7014d49a24b4f98baa1292b49"

    /** A point on the wire: SEC1 uncompressed. */
    const val POINT_LEN = 65

    /** A confirmation MAC on the wire (HMAC-SHA256). */
    const val MAC_LEN = 32

    private val params = CustomNamedCurves.getByName("secp256r1")
    private val curve = params.curve
    private val generator: ECPoint = params.g
    internal val order: BigInteger = params.n
    internal val m: ECPoint = curve.decodePoint(hexDecode(M_SEC1)!!).normalize()
    internal val n: ECPoint = curve.decodePoint(hexDecode(N_SEC1)!!).normalize()
    private val rng = SecureRandom()

    /** B's identity: Bageo, bound to the certificate the phone saw. */
    fun hostId(certPinSha256: String): String = HOST_ID_PREFIX + certPinSha256.trim().lowercase()

    /** w for a pairing code. */
    fun password(code: String): BigInteger {
        val digest = MessageDigest.getInstance("SHA-512").digest((W_PREFIX + code).toByteArray(Charsets.UTF_8))
        return BigInteger(1, digest).mod(order)
    }

    /** A uniform secret in [1, n-1] (rejection sampling). */
    private fun randomScalar(): BigInteger {
        val bytes = ByteArray(32)
        while (true) {
            rng.nextBytes(bytes)
            val s = BigInteger(1, bytes)
            if (s.signum() > 0 && s < order) return s
        }
    }

    /**
     * A point received from Bageo: 65 bytes SEC1 uncompressed, on the curve, not the
     * point at infinity. Null otherwise.
     */
    fun decodePoint(bytes: ByteArray?): ECPoint? {
        if (bytes == null || bytes.size != POINT_LEN || bytes[0] != 0x04.toByte()) return null
        return try {
            val p = curve.decodePoint(bytes)
            if (p.isInfinity || !p.isValid) null else p.normalize()
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    internal fun encode(p: ECPoint): ByteArray =
        if (p.isInfinity) byteArrayOf(0) else p.normalize().getEncoded(false)

    private val comb = FixedPointCombMultiplier()

    /**
     * [k] times [p] in a fixed number of steps (RFC 9382 section 7): BouncyCastle's comb
     * multiplier walks every column of the scalar with a constant-time table lookup,
     * unlike `ECPoint.multiply` (wNAF, whose additions follow the scalar). The table for
     * M, N and P is made once and kept with the point; for K's point it is made each time
     * from public values. Known, accepted remainder: turning the scalar into words
     * (`BigInteger`) is not strictly constant-time; on the phone this is local only.
     */
    internal fun mul(p: ECPoint, k: BigInteger): ECPoint = comb.multiply(p, k).normalize()

    private fun fixed32(v: BigInteger): ByteArray {
        val raw = v.toByteArray()
        val out = ByteArray(32)
        val len = minOf(raw.size, 32)
        System.arraycopy(raw, raw.size - len, out, 32 - len, len)
        return out
    }

    private fun hmac(key: ByteArray, message: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        return mac.doFinal(message)
    }

    /** The keys of one finished exchange (RFC 9382 section 4), and its transcript. */
    class Exchange internal constructor(
        internal val tt: ByteArray,
        internal val ke: ByteArray,
        internal val kcA: ByteArray,
        internal val kcB: ByteArray,
    ) {
        /** cA = HMAC(KcA, TT): the phone's confirmation. */
        fun phoneConfirm(): ByteArray = hmac(kcA, tt)

        /** cB = HMAC(KcB, TT): Bageo's confirmation. */
        fun hostConfirm(): ByteArray = hmac(kcB, tt)

        /** Is [mac] Bageo's confirmation? Constant-time compare. */
        fun checkHost(mac: ByteArray?): Boolean =
            mac != null && mac.size == MAC_LEN && MessageDigest.isEqual(hostConfirm(), mac)

        /** Is [mac] the phone's confirmation? Constant-time compare (tests play Bageo). */
        internal fun checkPhone(mac: ByteArray?): Boolean =
            mac != null && mac.size == MAC_LEN && MessageDigest.isEqual(phoneConfirm(), mac)
    }

    internal fun exchange(a: ByteArray, b: ByteArray, pa: ByteArray, pb: ByteArray, k: ECPoint, w: BigInteger): Exchange {
        val parts = listOf(a, b, pa, pb, encode(k), fixed32(w))
        val buf = ByteBuffer.allocate(parts.sumOf { 8 + it.size }).order(ByteOrder.LITTLE_ENDIAN)
        for (p in parts) {
            buf.putLong(p.size.toLong())
            buf.put(p)
        }
        val tt = buf.array()
        val hash = MessageDigest.getInstance("SHA-256").digest(tt)
        val ke = hash.copyOfRange(0, 16)
        val ka = hash.copyOfRange(16, 32)
        // HKDF-SHA256 with no salt (HashLen zeros), info "ConfirmationKeys", L = 32: one block.
        val prk = hmac(ByteArray(32), ka)
        val okm = hmac(prk, CONFIRMATION_INFO + byteArrayOf(1))
        return Exchange(tt, ke, okm.copyOfRange(0, 16), okm.copyOfRange(16, 32))
    }

    /** The phone's side (A) of one pairing. */
    class Phone internal constructor(
        private val x: BigInteger,
        private val w: BigInteger,
        private val a: ByteArray,
        private val b: ByteArray,
    ) {
        /** pA = x*P + w*M, to send. */
        val share: ByteArray = encode(mul(generator, x).add(mul(m, w)))

        /** The exchange once pB came; null when pB is not a usable point. */
        fun finish(pb: ByteArray?): Exchange? {
            val pbPoint = decodePoint(pb) ?: return null
            val k = mul(pbPoint.subtract(mul(n, w)), x)
            return exchange(a, b, share, pb!!, k, w)
        }
    }

    /** Start a pairing with [code] against the certificate whose SHA-256 is [certPinSha256]. */
    fun start(code: String, certPinSha256: String): Phone =
        Phone(randomScalar(), password(code), PHONE_ID.toByteArray(Charsets.UTF_8), hostId(certPinSha256).toByteArray(Charsets.UTF_8))

    internal fun startWith(x: BigInteger, w: BigInteger, a: ByteArray, b: ByteArray): Phone = Phone(x, w, a, b)

    /** Bageo's side (B) with a given y, for the tests: the exchange and pB; null for a bad pA. */
    internal fun respondWith(y: BigInteger, w: BigInteger, a: ByteArray, b: ByteArray, pa: ByteArray): Pair<Exchange, ByteArray>? {
        val paPoint = decodePoint(pa) ?: return null
        val pb = encode(mul(generator, y).add(mul(n, w)))
        val k = mul(paPoint.subtract(mul(m, w)), y)
        return exchange(a, b, pa, pb, k, w) to pb
    }

    /** Lowercase hex. */
    fun hex(bytes: ByteArray): String {
        val digits = "0123456789abcdef"
        val out = StringBuilder(bytes.size * 2)
        for (v in bytes) {
            val i = v.toInt() and 0xff
            out.append(digits[i ushr 4]).append(digits[i and 0x0f])
        }
        return out.toString()
    }

    /** Bytes from hex (either case); null for anything else. */
    fun hexDecode(text: String?): ByteArray? {
        val t = text?.trim() ?: return null
        if (t.length % 2 != 0) return null
        val out = ByteArray(t.length / 2)
        for (i in out.indices) {
            val hi = hexDigit(t[i * 2])
            val lo = hexDigit(t[i * 2 + 1])
            if (hi < 0 || lo < 0) return null
            out[i] = ((hi shl 4) or lo).toByte()
        }
        return out
    }

    private fun hexDigit(c: Char): Int = when (c) {
        in '0'..'9' -> c - '0'
        in 'a'..'f' -> c - 'a' + 10
        in 'A'..'F' -> c - 'A' + 10
        else -> -1
    }
}
