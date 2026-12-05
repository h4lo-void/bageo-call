// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.pairv2

import java.math.BigInteger
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class Spake2Test {
    private fun h(s: String): ByteArray = Spake2.hexDecode(s.filterNot { it.isWhitespace() })!!

    private fun n(s: String) = BigInteger(s, 16)

    private class Vector(
        val a: String,
        val b: String,
        val w: String,
        val x: String,
        val pa: String,
        val y: String,
        val pb: String,
        val k: String,
        val tt: String,
        val ke: String,
        val kcA: String,
        val kcB: String,
        val confA: String,
        val confB: String,
    )

    /** RFC 9382 appendix B, as published. */
    private val rfcVectors = listOf(
        Vector(
            a = "server",
            b = "client",
            w = "2ee57912099d31560b3a44b1184b9b4866e904c49d12ac5042c97dca461b1a5f",
            x = "43dd0fd7215bdcb482879fca3220c6a968e66d70b1356cac18bb26c84a78d729",
            pa = """04a56fa807caaa53a4d28dbb9853b9815c61a411118a6fe516a8798434751470
                f9010153ac33d0d5f2047ffdb1a3e42c9b4e6be662766e1eeb4116988ede5f912c""",
            y = "dcb60106f276b02606d8ef0a328c02e4b629f84f89786af5befb0bc75b6e66be",
            pb = """0406557e482bd03097ad0cbaa5df82115460d951e3451962f1eaf4367a420676
                d09857ccbc522686c83d1852abfa8ed6e4a1155cf8f1543ceca528afb591a1e0b7""",
            k = """0412af7e89717850671913e6b469ace67bd90a4df8ce45c2af19010175e37eed
                69f75897996d539356e2fa6a406d528501f907e04d97515fbe83db277b715d3325""",
            tt = """06000000000000007365727665720600000000000000636c69656e744100000
                00000000004a56fa807caaa53a4d28dbb9853b9815c61a411118a6fe516a8798434751
                470f9010153ac33d0d5f2047ffdb1a3e42c9b4e6be662766e1eeb4116988ede5f912c4
                1000000000000000406557e482bd03097ad0cbaa5df82115460d951e3451962f1eaf43
                67a420676d09857ccbc522686c83d1852abfa8ed6e4a1155cf8f1543ceca528afb591a
                1e0b741000000000000000412af7e89717850671913e6b469ace67bd90a4df8ce45c2a
                f19010175e37eed69f75897996d539356e2fa6a406d528501f907e04d97515fbe83db2
                77b715d332520000000000000002ee57912099d31560b3a44b1184b9b4866e904c49d1
                2ac5042c97dca461b1a5f""",
            ke = "0e0672dc86f8e45565d338b0540abe69",
            kcA = "00c12546835755c86d8c0db7851ae86f",
            kcB = "a9fa3406c3b781b93d804485430ca27a",
            confA = "58ad4aa88e0b60d5061eb6b5dd93e80d9c4f00d127c65b3b35b1b5281fee38f0",
            confB = "d3e2e547f1ae04f2dbdbf0fc4b79f8ecff2dff314b5d32fe9fcef2fb26dc459b",
        ),
        Vector(
            a = "",
            b = "client",
            w = "0548d8729f730589e579b0475a582c1608138ddf7054b73b5381c7e883e2efae",
            x = "403abbe3b1b4b9ba17e3032849759d723939a27a27b9d921c500edde18ed654b",
            pa = """04a897b769e681c62ac1c2357319a3d363f610839c4477720d24cbe32f5fd8
                5f44fb92ba966578c1b712be6962498834078262caa5b441ecfa9d4a9485720e918a""",
            y = "903023b6598908936ea7c929bd761af6039577a9c3f9581064187c3049d87065",
            pb = """04e0f816fd1c35e22065d5556215c097e799390d16661c386e0ecc84593974
                a61b881a8c82327687d0501862970c64565560cb5671f696048050ca66ca5f8cc7fc""",
            k = """048f83ec9f6e4f87cc6f9dc740bdc2769725f923364f01c84148c049a39a735e
                bda82eac03e00112fd6a5710682767cff5361f7e819e53d8d3c3a2922e0d837aa6""",
            tt = """00000000000000000600000000000000636c69656e74410000000000000004a
                897b769e681c62ac1c2357319a3d363f610839c4477720d24cbe32f5fd85f44fb92ba9
                66578c1b712be6962498834078262caa5b441ecfa9d4a9485720e918a4100000000000
                00004e0f816fd1c35e22065d5556215c097e799390d16661c386e0ecc84593974a61b8
                81a8c82327687d0501862970c64565560cb5671f696048050ca66ca5f8cc7fc4100000
                000000000048f83ec9f6e4f87cc6f9dc740bdc2769725f923364f01c84148c049a39a7
                35ebda82eac03e00112fd6a5710682767cff5361f7e819e53d8d3c3a2922e0d837aa62
                0000000000000000548d8729f730589e579b0475a582c1608138ddf7054b73b5381c7e
                883e2efae""",
            ke = "642f05c473c2cd79909f9a841e2f30a7",
            kcA = "c6be376fc7cd1301fd0a13adf3e7bffd",
            kcB = "b7243f4ae60440a49b3f8cab3c1fba07",
            confA = "47d29e6666af1b7dd450d571233085d7a9866e4d49d2645e2df975489521232b",
            confB = "3313c5cefc361d27fb16847a91c2a73b766ffa90a4839122a9b70a2f6bd1d6df",
        ),
        Vector(
            a = "server",
            b = "",
            w = "626e0cdc7b14c9db3e52a0b1b3a768c98e37852d5db30febe0497b14eae8c254",
            x = "07adb3db6bc623d3399726bfdbfd3d15a58ea776ab8a308b00392621291f9633",
            pa = """04f88fb71c99bfffaea370966b7eb99cd4be0ff1a7d335caac4211c4afd855e2
                e15a873b298503ad8ba1d9cbb9a392d2ba309b48bfd7879aefd0f2cea6009763b0""",
            y = "b6a4fc8dbb629d4ba51d6f91ed1532cf87adec98f25dd153a75accafafedec16",
            pb = """040c269d6be017dccb15182ac6bfcd9e2a14de019dd587eaf4bdfd353f031101
                e7cca177f8eb362a6e83e7d5e729c0732e1b528879c086f39ba0f31a9661bd34db""",
            k = """0445ee233b8ecb51ebd6e7da3f307e88a1616bae2166121221fdc0dadb986afa
                f3ec8a988dc9c626fa3b99f58a7ca7c9b844bb3e8dd9554aafc5b53813504c1cbe""",
            tt = """06000000000000007365727665720000000000000000410000000000000004f
                88fb71c99bfffaea370966b7eb99cd4be0ff1a7d335caac4211c4afd855e2e15a873b2
                98503ad8ba1d9cbb9a392d2ba309b48bfd7879aefd0f2cea6009763b04100000000000
                000040c269d6be017dccb15182ac6bfcd9e2a14de019dd587eaf4bdfd353f031101e7c
                ca177f8eb362a6e83e7d5e729c0732e1b528879c086f39ba0f31a9661bd34db4100000
                0000000000445ee233b8ecb51ebd6e7da3f307e88a1616bae2166121221fdc0dadb986
                afaf3ec8a988dc9c626fa3b99f58a7ca7c9b844bb3e8dd9554aafc5b53813504c1cbe2
                000000000000000626e0cdc7b14c9db3e52a0b1b3a768c98e37852d5db30febe0497b1
                4eae8c254""",
            ke = "005184ff460da2ce59062c87733c299c",
            kcA = "f3da53604f0aeecea5a33be7bddf6edf",
            kcB = "9e3f86848736f159bd92b6e107ec6799",
            confA = "bc9f9bbe99f26d0b2260e6456e05a86196a3307ec6663a18bf6ac825736533b2",
            confB = "c2370e1bf813b086dff0d834e74425a06e6390f48f5411900276dcccc5a297ec",
        ),
        Vector(
            a = "",
            b = "",
            w = "7bf46c454b4c1b25799527d896508afd5fc62ef4ec59db1efb49113063d70cca",
            x = "8cef65df64bb2d0f83540c53632de911b5b24b3eab6cc74a97609fd659e95473",
            pa = """04a65b367a3f613cf9f0654b1b28a1e3a8a40387956c8ba6063e8658563890f4
                6ca1ef6a676598889fc28de2950ab8120b79a5ef1ea4c9f44bc98f585634b46d66""",
            y = "d7a66f64074a84652d8d623a92e20c9675c61cb5b4f6a0063e4648a2fdc02d53",
            pb = """04589f13218822710d98d8b2123a079041052d9941b9cf88c6617ddb2fcc0494
                662eea8ba6b64692dc318250030c6af045cb738bc81ba35b043c3dcb46adf6f58d""",
            k = """041a3c03d51b452537ca2a1fea6110353c6d5ed483c4f0f86f4492ca3f378d40
                a994b4477f93c64d928edbbcd3e85a7c709b7ea73ee97986ce3d1438e135543772""",
            tt = """00000000000000000000000000000000410000000000000004a65b367a3f613
                cf9f0654b1b28a1e3a8a40387956c8ba6063e8658563890f46ca1ef6a676598889fc28
                de2950ab8120b79a5ef1ea4c9f44bc98f585634b46d66410000000000000004589f132
                18822710d98d8b2123a079041052d9941b9cf88c6617ddb2fcc0494662eea8ba6b6469
                2dc318250030c6af045cb738bc81ba35b043c3dcb46adf6f58d4100000000000000041
                a3c03d51b452537ca2a1fea6110353c6d5ed483c4f0f86f4492ca3f378d40a994b4477
                f93c64d928edbbcd3e85a7c709b7ea73ee97986ce3d1438e1355437722000000000000
                0007bf46c454b4c1b25799527d896508afd5fc62ef4ec59db1efb49113063d70cca""",
            ke = "fc6374762ba5cf11f4b2caa08b2cd1b9",
            kcA = "5dbd2f477166b7fb6d61febbd77a5563",
            kcB = "7689b4654407a5faeffdc8f18359d8a3",
            confA = "dfb4db8d48ae5a675963ea5e6c19d98d4ea028d8e898dad96ea19a80ade95dca",
            confB = "d0f0609d1613138d354f7e95f19fb556bf52d751947241e8c7118df5ef0ae175",
        ),
    )

    @Test
    fun m_and_n_are_the_rfc_points() {
        assertEquals(
            "02886e2f97ace46e55ba9dd7242579f2993b64e16ef3dcab95afd497333d8fa12f",
            Spake2.hex(Spake2.m.getEncoded(true)),
        )
        assertEquals(
            "03d8bbd6c639c62937b04d997f38c3770719c629d7014d49a24b4f98baa1292b49",
            Spake2.hex(Spake2.n.getEncoded(true)),
        )
    }

    @Test
    fun rfc_9382_test_vectors() {
        for ((i, v) in rfcVectors.withIndex()) {
            val a = v.a.toByteArray(Charsets.US_ASCII)
            val b = v.b.toByteArray(Charsets.US_ASCII)
            val phone = Spake2.startWith(n(v.x), n(v.w), a, b)
            assertArrayEquals("vector $i: pA", h(v.pa), phone.share)
            val (host, pb) = Spake2.respondWith(n(v.y), n(v.w), a, b, phone.share)!!
            assertArrayEquals("vector $i: pB", h(v.pb), pb)
            val mine = phone.finish(pb)!!
            for (ex in listOf(host, mine)) {
                assertArrayEquals("vector $i: TT", h(v.tt), ex.tt)
                // K sits before len(w) || w (8 + 32 bytes).
                val end = ex.tt.size - 40
                assertArrayEquals("vector $i: K", h(v.k), ex.tt.copyOfRange(end - Spake2.POINT_LEN, end))
                assertEquals("vector $i: Ke", v.ke, Spake2.hex(ex.ke))
                assertEquals("vector $i: KcA", v.kcA, Spake2.hex(ex.kcA))
                assertEquals("vector $i: KcB", v.kcB, Spake2.hex(ex.kcB))
                assertEquals("vector $i: A conf", v.confA, Spake2.hex(ex.phoneConfirm()))
                assertEquals("vector $i: B conf", v.confB, Spake2.hex(ex.hostConfirm()))
            }
            assertTrue(host.checkPhone(h(v.confA)))
            assertTrue(mine.checkHost(h(v.confB)))
        }
    }

    // This protocol with fixed x and y: Bageo's tests (pair_v2.rs) check the same values,
    // worked out separately with plain big-number P-256 arithmetic.
    private val pin = "a1".repeat(32)
    private val code = "042517"
    private val fixedX = "43dd0fd7215bdcb482879fca3220c6a968e66d70b1356cac18bb26c84a78d729"
    private val fixedY = "dcb60106f276b02606d8ef0a328c02e4b629f84f89786af5befb0bc75b6e66be"

    @Test
    fun bageo_fixed_vector() {
        val w = Spake2.password(code)
        assertEquals("54df5a70d9cfa82b71b77bc8259f512e01337b922f557500da0aa64bbe7d50b3", w.toString(16).padStart(64, '0'))
        val a = Spake2.PHONE_ID.toByteArray(Charsets.UTF_8)
        val b = Spake2.hostId(pin).toByteArray(Charsets.UTF_8)
        assertEquals("bageo-pair-v2:host:$pin", Spake2.hostId(pin.uppercase()))
        val phone = Spake2.startWith(n(fixedX), w, a, b)
        assertEquals(
            "04d69cc6d05a519ba8cb2be7c6f992ecf44b4c11980be878632e25cc6497c86c26" +
                "017317e37dfaf235c51c106ab177f2ef54715a79915d55474cc75559b5e57d3f",
            Spake2.hex(phone.share),
        )
        val (host, pb) = Spake2.respondWith(n(fixedY), w, a, b, phone.share)!!
        assertEquals(
            "04f50d95ef0a57e58801522fca858f574d86ee6ff7846e183aa58abb9026535a9d" +
                "ea29e9ceeb017a0e1bba000cfb2e10327f323b4871af90c70069ffb3014133bb",
            Spake2.hex(pb),
        )
        val mine = phone.finish(pb)!!
        assertEquals("c80f5c488d96d9445796448d980d39abc76b1aad988be04a73807d2f3dea7ca4", Spake2.hex(mine.phoneConfirm()))
        assertEquals("f7ae371116bad7bb85b28c39568eacce41fecef7957a9464162ca2ba13e43cc3", Spake2.hex(host.hostConfirm()))
        assertTrue(mine.checkHost(host.hostConfirm()))
    }

    @Test
    fun a_wrong_code_fails_both_confirmations() {
        val phone = Spake2.start("111111", pin)
        val b = Spake2.hostId(pin).toByteArray(Charsets.UTF_8)
        val y = n(fixedY)
        val (host, pb) = Spake2.respondWith(y, Spake2.password("222222"), Spake2.PHONE_ID.toByteArray(), b, phone.share)!!
        val mine = phone.finish(pb)!!
        assertFalse("the phone keeps nothing", mine.checkHost(host.hostConfirm()))
        assertFalse("Bageo refuses cA", host.checkPhone(mine.phoneConfirm()))
    }

    @Test
    fun another_certificate_fails_the_confirmation() {
        // The phone saw another certificate (someone in between): Bageo refuses its cA.
        val phone = Spake2.start(code, "0f".repeat(32))
        val b = Spake2.hostId(pin).toByteArray(Charsets.UTF_8)
        val (host, pb) = Spake2.respondWith(n(fixedY), Spake2.password(code), Spake2.PHONE_ID.toByteArray(), b, phone.share)!!
        val mine = phone.finish(pb)!!
        assertFalse(host.checkPhone(mine.phoneConfirm()))
        assertFalse(mine.checkHost(host.hostConfirm()))
    }

    @Test
    fun shares_are_fresh_and_the_same_code_agrees() {
        val one = Spake2.start(code, pin)
        val two = Spake2.start(code, pin)
        assertFalse("a fresh x each time", one.share.contentEquals(two.share))
        val b = Spake2.hostId(pin).toByteArray(Charsets.UTF_8)
        val (host, pb) = Spake2.respondWith(n(fixedY), Spake2.password(code), Spake2.PHONE_ID.toByteArray(), b, one.share)!!
        val mine = one.finish(pb)!!
        assertTrue(mine.checkHost(host.hostConfirm()))
        assertTrue(host.checkPhone(mine.phoneConfirm()))
        assertFalse("a cut MAC", mine.checkHost(host.hostConfirm().copyOf(16)))
        assertFalse(mine.checkHost(null))
    }

    @Test
    fun points_off_the_curve_or_at_infinity_are_refused() {
        val good = Spake2.start(code, pin).share
        assertNotNull(Spake2.decodePoint(good))
        val off = good.copyOf()
        off[64] = (off[64].toInt() xor 1).toByte()
        assertNull("not on the curve", Spake2.decodePoint(off))
        assertNull("the point at infinity", Spake2.decodePoint(byteArrayOf(0)))
        assertNull(Spake2.decodePoint(ByteArray(Spake2.POINT_LEN)))
        assertNull("compressed", Spake2.decodePoint(Spake2.m.getEncoded(true)))
        assertNull("cut", Spake2.decodePoint(good.copyOf(33)))
        val hybrid = good.copyOf()
        hybrid[0] = 0x06
        assertNull("hybrid form", Spake2.decodePoint(hybrid))
        val beyond = ByteArray(Spake2.POINT_LEN) { 0xff.toByte() }
        beyond[0] = 0x04
        assertNull("coordinates past the field", Spake2.decodePoint(beyond))
        assertNull(Spake2.decodePoint(null))
        assertNull("the phone refuses such a pB", Spake2.start(code, pin).finish(off))
        assertNull(Spake2.respondWith(n(fixedY), Spake2.password(code), byteArrayOf(), byteArrayOf(), off))
    }

    @Test
    fun the_fixed_step_multiply_matches_the_plain_one() {
        val rng = java.security.SecureRandom()
        val points = listOf(Spake2.m, Spake2.n, Spake2.decodePoint(h(rfcVectors[0].pa))!!, Spake2.decodePoint(h(rfcVectors[1].pb))!!)
        val scalars = rfcVectors.flatMap { listOf(n(it.w), n(it.x), n(it.y)) } +
            listOf(BigInteger.ONE, BigInteger.TWO, Spake2.order.subtract(BigInteger.ONE), Spake2.password(code)) +
            List(20) { BigInteger(256, rng).mod(Spake2.order) }
        for (p in points) {
            for (k in scalars) {
                assertEquals("k=${k.toString(16)}", p.multiply(k).normalize(), Spake2.mul(p, k))
            }
        }
    }

    @Test
    fun hex_round_trip() {
        assertEquals("00abff", Spake2.hex(byteArrayOf(0, 0xab.toByte(), 0xff.toByte())))
        assertArrayEquals(byteArrayOf(0, 0xab.toByte(), 0xff.toByte()), Spake2.hexDecode("00ABff"))
        assertNull(Spake2.hexDecode("0"))
        assertNull(Spake2.hexDecode("zz"))
        assertNull("only ASCII digits", Spake2.hexDecode("\u0663\u0663"))
    }
}
