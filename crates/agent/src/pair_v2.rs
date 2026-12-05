// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Pairing a phone by code, version 2: SPAKE2 as in RFC 9382, suite
//! SPAKE2-P256-SHA256-HKDF-SHA256-HMAC-SHA256, no AAD.
//!
//! - The phone is A (masks with M), Bageo is B (masks with N).
//! - A = `bageo-pair-v2:phone`; B = `bageo-pair-v2:host:` + the SHA-256 of
//!   Bageo's TLS certificate (lowercase hex). A phone that saw another
//!   certificate than Bageo's derives other keys, so its `cA` is refused.
//! - w = SHA-512(`bageo-pair-v2|w|` + code), read as a big-endian number, mod n.
//! - Points are SEC1 uncompressed (65 bytes). A received point must be on the
//!   curve and not the point at infinity. x and y are fresh for every
//!   exchange, uniform in [1, n-1] (rejection sampling from the system's
//!   random source).
//! - TT, Ke || Ka = SHA-256(TT), KcA || KcB = HKDF(Ka, nil, "ConfirmationKeys", 32),
//!   cA = HMAC(KcA, TT), cB = HMAC(KcB, TT): RFC 9382 sections 3.3 and 4.
//!
//! Nothing here is keyed by the code alone: the code only enters through w.
//! The phone's side is `android/.../pairv2/Spake2.kt`; both pass the RFC's
//! test vectors (appendix B) and the same fixed vectors of this protocol.

use hmac::{Hmac, Mac};
use p256::elliptic_curve::group::Group;
use p256::elliptic_curve::ops::Reduce;
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::elliptic_curve::{Field, PrimeField};
use p256::{AffinePoint, FieldBytes, ProjectivePoint, Scalar, Sec1Point, U256};
use sha2::{Digest, Sha256, Sha512};

type HmacSha256 = Hmac<Sha256>;

/// A's identity: the phone.
pub const PHONE_ID: &str = "bageo-pair-v2:phone";
const HOST_ID_PREFIX: &str = "bageo-pair-v2:host:";
const W_PREFIX: &str = "bageo-pair-v2|w|";
const CONFIRMATION_INFO: &[u8] = b"ConfirmationKeys";

/// RFC 9382 section 6, P-256 (compressed SEC1).
const M_SEC1: &str = "02886e2f97ace46e55ba9dd7242579f2993b64e16ef3dcab95afd497333d8fa12f";
const N_SEC1: &str = "03d8bbd6c639c62937b04d997f38c3770719c629d7014d49a24b4f98baa1292b49";

/// A point on the wire: SEC1 uncompressed.
pub const POINT_LEN: usize = 65;
/// A confirmation MAC on the wire (HMAC-SHA256).
pub const MAC_LEN: usize = 32;

/// B's identity: Bageo, bound to its TLS certificate.
pub fn host_id(cert_pin_sha256: &str) -> String {
    format!("{HOST_ID_PREFIX}{}", cert_pin_sha256.trim().to_ascii_lowercase())
}

fn fixed_point(sec1_hex: &str) -> ProjectivePoint {
    let bytes = hex_decode(sec1_hex).expect("RFC 9382 point in hex");
    let encoded = Sec1Point::from_bytes(bytes).expect("RFC 9382 point in SEC1");
    let affine = AffinePoint::from_sec1_point(&encoded).into_option().expect("RFC 9382 point on P-256");
    ProjectivePoint::from(affine)
}

fn m() -> ProjectivePoint {
    fixed_point(M_SEC1)
}

fn n() -> ProjectivePoint {
    fixed_point(N_SEC1)
}

/// w for a pairing code: SHA-512("bageo-pair-v2|w|" + code) as a big-endian
/// number mod n (64 bits and more above n's size: no bias worth counting).
pub fn password(code: &str) -> Scalar {
    let digest = Sha512::digest(format!("{W_PREFIX}{code}").as_bytes());
    let half = |part: &[u8]| <Scalar as Reduce<FieldBytes>>::reduce(&FieldBytes::try_from(part).expect("32 bytes"));
    let (high, low) = (half(&digest[..32]), half(&digest[32..]));
    // 2^256 mod n
    let shift = <Scalar as Reduce<U256>>::reduce(&U256::MAX) + Scalar::ONE;
    high * shift + low
}

/// A uniform secret in [1, n-1], from the system's random source; None when
/// that source fails.
fn random_scalar() -> Option<Scalar> {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).ok()?;
        let candidate = Option::<Scalar>::from(Scalar::from_repr(FieldBytes::try_from(&bytes[..]).ok()?));
        if let Some(s) = candidate {
            if !bool::from(s.is_zero()) {
                return Some(s);
            }
        }
    }
}

/// A point received from the other side: 65 bytes SEC1 uncompressed, on the
/// curve, not the point at infinity. None otherwise.
pub fn decode_point(bytes: &[u8]) -> Option<ProjectivePoint> {
    if bytes.len() != POINT_LEN || bytes[0] != 0x04 {
        return None;
    }
    let encoded = Sec1Point::from_bytes(bytes).ok()?;
    let affine = AffinePoint::from_sec1_point(&encoded).into_option()?;
    let point = ProjectivePoint::from(affine);
    if bool::from(point.is_identity()) {
        return None;
    }
    Some(point)
}

fn encode_point(p: &ProjectivePoint) -> Vec<u8> {
    p.to_affine().to_sec1_point(false).as_bytes().to_vec()
}

/// A scalar as 32 big-endian bytes.
fn scalar_bytes(s: &Scalar) -> Vec<u8> {
    let repr = s.to_repr();
    let bytes: &[u8] = repr.as_ref();
    bytes.to_vec()
}

fn put(tt: &mut Vec<u8>, part: &[u8]) {
    tt.extend_from_slice(&(part.len() as u64).to_le_bytes());
    tt.extend_from_slice(part);
}

fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

/// The keys of one finished exchange (RFC 9382 section 4), and its transcript.
pub struct Exchange {
    tt: Vec<u8>,
    /// The RFC's shared secret. Unused: the keys Bageo hands over travel in
    /// the TLS connection whose certificate is in the transcript.
    #[allow(dead_code)]
    ke: [u8; 16],
    kc_a: [u8; 16],
    kc_b: [u8; 16],
}

impl Exchange {
    fn new(a: &[u8], b: &[u8], pa: &[u8], pb: &[u8], k: &ProjectivePoint, w: &Scalar) -> Self {
        let k = encode_point(k);
        let w = scalar_bytes(w);
        let mut tt = Vec::with_capacity(8 * 6 + a.len() + b.len() + 3 * POINT_LEN + 32);
        let parts: [&[u8]; 6] = [a, b, pa, pb, &k, &w];
        for part in parts {
            put(&mut tt, part);
        }
        let hash = Sha256::digest(&tt);
        let (ke, ka) = hash.split_at(16);
        // HKDF-SHA256 with no salt (HashLen zeros), info "ConfirmationKeys", L = 32: one block.
        let prk = hmac(&[0u8; 32], ka);
        let mut info = CONFIRMATION_INFO.to_vec();
        info.push(1);
        let okm = hmac(&prk, &info);
        let mut out = Self { tt, ke: [0; 16], kc_a: [0; 16], kc_b: [0; 16] };
        out.ke.copy_from_slice(ke);
        out.kc_a.copy_from_slice(&okm[..16]);
        out.kc_b.copy_from_slice(&okm[16..]);
        out
    }

    /// cA = HMAC(KcA, TT): the phone's confirmation.
    pub fn phone_confirm(&self) -> [u8; MAC_LEN] {
        hmac(&self.kc_a, &self.tt)
    }

    /// cB = HMAC(KcB, TT): Bageo's confirmation.
    pub fn host_confirm(&self) -> [u8; MAC_LEN] {
        hmac(&self.kc_b, &self.tt)
    }

    /// Is `mac` the phone's confirmation? Compared in constant time.
    pub fn check_phone(&self, mac: &[u8]) -> bool {
        let mut m = HmacSha256::new_from_slice(&self.kc_a).expect("HMAC takes any key length");
        m.update(&self.tt);
        m.verify_slice(mac).is_ok()
    }

    /// Is `mac` Bageo's confirmation? Compared in constant time.
    #[cfg(test)]
    pub fn check_host(&self, mac: &[u8]) -> bool {
        let mut m = HmacSha256::new_from_slice(&self.kc_b).expect("HMAC takes any key length");
        m.update(&self.tt);
        m.verify_slice(mac).is_ok()
    }
}

/// Bageo's side (B) of one exchange: [`HostSide::respond`] to the phone's pA
/// gives pB; only after [`Exchange::check_phone`] accepted cA may anything
/// derived from the keys ([`Exchange::host_confirm`]) leave.
pub struct HostSide;

impl HostSide {
    /// B's answer to `pa` (already checked by [`decode_point`]) for `code`,
    /// with a fresh y: the exchange and pB. None when the random source fails.
    pub fn respond(code: &str, cert_pin_sha256: &str, pa: &ProjectivePoint) -> Option<(Exchange, Vec<u8>)> {
        let y = random_scalar()?;
        Some(Self::respond_with(&y, &password(code), PHONE_ID.as_bytes(), host_id(cert_pin_sha256).as_bytes(), pa))
    }

    fn respond_with(y: &Scalar, w: &Scalar, a: &[u8], b: &[u8], pa: &ProjectivePoint) -> (Exchange, Vec<u8>) {
        let pb = ProjectivePoint::GENERATOR * y + n() * w;
        let k = (*pa - m() * w) * y;
        let pa_bytes = encode_point(pa);
        let pb_bytes = encode_point(&pb);
        (Exchange::new(a, b, &pa_bytes, &pb_bytes, &k, w), pb_bytes)
    }
}

/// The phone's side (A), for tests: the app has its own (`Spake2.kt`).
#[cfg(test)]
pub struct PhoneSide {
    x: Scalar,
    w: Scalar,
    a: Vec<u8>,
    b: Vec<u8>,
    pa: Vec<u8>,
}

#[cfg(test)]
impl PhoneSide {
    pub fn start(code: &str, cert_pin_sha256: &str) -> Self {
        let x = random_scalar().expect("random source");
        Self::start_with(x, password(code), PHONE_ID.as_bytes(), host_id(cert_pin_sha256).as_bytes())
    }

    fn start_with(x: Scalar, w: Scalar, a: &[u8], b: &[u8]) -> Self {
        let pa = encode_point(&(ProjectivePoint::GENERATOR * x + m() * w));
        Self { x, w, a: a.to_vec(), b: b.to_vec(), pa }
    }

    /// pA, to send.
    pub fn share(&self) -> &[u8] {
        &self.pa
    }

    /// The exchange once pB came; None when pB is not a usable point.
    pub fn finish(&self, pb: &[u8]) -> Option<Exchange> {
        let pb_point = decode_point(pb)?;
        let k = (pb_point - n() * self.w) * self.x;
        Some(Exchange::new(&self.a, &self.b, &self.pa, pb, &k, &self.w))
    }
}

/// Lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Bytes from hex (either case); None for anything else.
pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let t = text.trim().as_bytes();
    if !t.len().is_multiple_of(2) {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    t.chunks(2).map(|p| Some((digit(p[0])? << 4) | digit(p[1])?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> Vec<u8> {
        hex_decode(&s.split_whitespace().collect::<String>()).unwrap()
    }

    fn scalar(s: &str) -> Scalar {
        let b = h(s);
        Option::<Scalar>::from(Scalar::from_repr(FieldBytes::try_from(&b[..]).unwrap())).unwrap()
    }

    struct Vector {
        a: &'static str,
        b: &'static str,
        w: &'static str,
        x: &'static str,
        pa: &'static str,
        y: &'static str,
        pb: &'static str,
        k: &'static str,
        tt: &'static str,
        ke: &'static str,
        kc_a: &'static str,
        kc_b: &'static str,
        conf_a: &'static str,
        conf_b: &'static str,
    }

    /// RFC 9382 appendix B, as published.
    const RFC_VECTORS: [Vector; 4] = [
        Vector {
            a: "server",
            b: "client",
            w: "2ee57912099d31560b3a44b1184b9b4866e904c49d12ac5042c97dca461b1a5f",
            x: "43dd0fd7215bdcb482879fca3220c6a968e66d70b1356cac18bb26c84a78d729",
            pa: "04a56fa807caaa53a4d28dbb9853b9815c61a411118a6fe516a8798434751470
                 f9010153ac33d0d5f2047ffdb1a3e42c9b4e6be662766e1eeb4116988ede5f912c",
            y: "dcb60106f276b02606d8ef0a328c02e4b629f84f89786af5befb0bc75b6e66be",
            pb: "0406557e482bd03097ad0cbaa5df82115460d951e3451962f1eaf4367a420676
                 d09857ccbc522686c83d1852abfa8ed6e4a1155cf8f1543ceca528afb591a1e0b7",
            k: "0412af7e89717850671913e6b469ace67bd90a4df8ce45c2af19010175e37eed
                69f75897996d539356e2fa6a406d528501f907e04d97515fbe83db277b715d3325",
            tt: "06000000000000007365727665720600000000000000636c69656e744100000
                 00000000004a56fa807caaa53a4d28dbb9853b9815c61a411118a6fe516a8798434751
                 470f9010153ac33d0d5f2047ffdb1a3e42c9b4e6be662766e1eeb4116988ede5f912c4
                 1000000000000000406557e482bd03097ad0cbaa5df82115460d951e3451962f1eaf43
                 67a420676d09857ccbc522686c83d1852abfa8ed6e4a1155cf8f1543ceca528afb591a
                 1e0b741000000000000000412af7e89717850671913e6b469ace67bd90a4df8ce45c2a
                 f19010175e37eed69f75897996d539356e2fa6a406d528501f907e04d97515fbe83db2
                 77b715d332520000000000000002ee57912099d31560b3a44b1184b9b4866e904c49d1
                 2ac5042c97dca461b1a5f",
            ke: "0e0672dc86f8e45565d338b0540abe69",
            kc_a: "00c12546835755c86d8c0db7851ae86f",
            kc_b: "a9fa3406c3b781b93d804485430ca27a",
            conf_a: "58ad4aa88e0b60d5061eb6b5dd93e80d9c4f00d127c65b3b35b1b5281fee38f0",
            conf_b: "d3e2e547f1ae04f2dbdbf0fc4b79f8ecff2dff314b5d32fe9fcef2fb26dc459b",
        },
        Vector {
            a: "",
            b: "client",
            w: "0548d8729f730589e579b0475a582c1608138ddf7054b73b5381c7e883e2efae",
            x: "403abbe3b1b4b9ba17e3032849759d723939a27a27b9d921c500edde18ed654b",
            pa: "04a897b769e681c62ac1c2357319a3d363f610839c4477720d24cbe32f5fd8
                 5f44fb92ba966578c1b712be6962498834078262caa5b441ecfa9d4a9485720e918a",
            y: "903023b6598908936ea7c929bd761af6039577a9c3f9581064187c3049d87065",
            pb: "04e0f816fd1c35e22065d5556215c097e799390d16661c386e0ecc84593974
                 a61b881a8c82327687d0501862970c64565560cb5671f696048050ca66ca5f8cc7fc",
            k: "048f83ec9f6e4f87cc6f9dc740bdc2769725f923364f01c84148c049a39a735e
                bda82eac03e00112fd6a5710682767cff5361f7e819e53d8d3c3a2922e0d837aa6",
            tt: "00000000000000000600000000000000636c69656e74410000000000000004a
                 897b769e681c62ac1c2357319a3d363f610839c4477720d24cbe32f5fd85f44fb92ba9
                 66578c1b712be6962498834078262caa5b441ecfa9d4a9485720e918a4100000000000
                 00004e0f816fd1c35e22065d5556215c097e799390d16661c386e0ecc84593974a61b8
                 81a8c82327687d0501862970c64565560cb5671f696048050ca66ca5f8cc7fc4100000
                 000000000048f83ec9f6e4f87cc6f9dc740bdc2769725f923364f01c84148c049a39a7
                 35ebda82eac03e00112fd6a5710682767cff5361f7e819e53d8d3c3a2922e0d837aa62
                 0000000000000000548d8729f730589e579b0475a582c1608138ddf7054b73b5381c7e
                 883e2efae",
            ke: "642f05c473c2cd79909f9a841e2f30a7",
            kc_a: "c6be376fc7cd1301fd0a13adf3e7bffd",
            kc_b: "b7243f4ae60440a49b3f8cab3c1fba07",
            conf_a: "47d29e6666af1b7dd450d571233085d7a9866e4d49d2645e2df975489521232b",
            conf_b: "3313c5cefc361d27fb16847a91c2a73b766ffa90a4839122a9b70a2f6bd1d6df",
        },
        Vector {
            a: "server",
            b: "",
            w: "626e0cdc7b14c9db3e52a0b1b3a768c98e37852d5db30febe0497b14eae8c254",
            x: "07adb3db6bc623d3399726bfdbfd3d15a58ea776ab8a308b00392621291f9633",
            pa: "04f88fb71c99bfffaea370966b7eb99cd4be0ff1a7d335caac4211c4afd855e2
                 e15a873b298503ad8ba1d9cbb9a392d2ba309b48bfd7879aefd0f2cea6009763b0",
            y: "b6a4fc8dbb629d4ba51d6f91ed1532cf87adec98f25dd153a75accafafedec16",
            pb: "040c269d6be017dccb15182ac6bfcd9e2a14de019dd587eaf4bdfd353f031101
                 e7cca177f8eb362a6e83e7d5e729c0732e1b528879c086f39ba0f31a9661bd34db",
            k: "0445ee233b8ecb51ebd6e7da3f307e88a1616bae2166121221fdc0dadb986afa
                f3ec8a988dc9c626fa3b99f58a7ca7c9b844bb3e8dd9554aafc5b53813504c1cbe",
            tt: "06000000000000007365727665720000000000000000410000000000000004f
                 88fb71c99bfffaea370966b7eb99cd4be0ff1a7d335caac4211c4afd855e2e15a873b2
                 98503ad8ba1d9cbb9a392d2ba309b48bfd7879aefd0f2cea6009763b04100000000000
                 000040c269d6be017dccb15182ac6bfcd9e2a14de019dd587eaf4bdfd353f031101e7c
                 ca177f8eb362a6e83e7d5e729c0732e1b528879c086f39ba0f31a9661bd34db4100000
                 0000000000445ee233b8ecb51ebd6e7da3f307e88a1616bae2166121221fdc0dadb986
                 afaf3ec8a988dc9c626fa3b99f58a7ca7c9b844bb3e8dd9554aafc5b53813504c1cbe2
                 000000000000000626e0cdc7b14c9db3e52a0b1b3a768c98e37852d5db30febe0497b1
                 4eae8c254",
            ke: "005184ff460da2ce59062c87733c299c",
            kc_a: "f3da53604f0aeecea5a33be7bddf6edf",
            kc_b: "9e3f86848736f159bd92b6e107ec6799",
            conf_a: "bc9f9bbe99f26d0b2260e6456e05a86196a3307ec6663a18bf6ac825736533b2",
            conf_b: "c2370e1bf813b086dff0d834e74425a06e6390f48f5411900276dcccc5a297ec",
        },
        Vector {
            a: "",
            b: "",
            w: "7bf46c454b4c1b25799527d896508afd5fc62ef4ec59db1efb49113063d70cca",
            x: "8cef65df64bb2d0f83540c53632de911b5b24b3eab6cc74a97609fd659e95473",
            pa: "04a65b367a3f613cf9f0654b1b28a1e3a8a40387956c8ba6063e8658563890f4
                 6ca1ef6a676598889fc28de2950ab8120b79a5ef1ea4c9f44bc98f585634b46d66",
            y: "d7a66f64074a84652d8d623a92e20c9675c61cb5b4f6a0063e4648a2fdc02d53",
            pb: "04589f13218822710d98d8b2123a079041052d9941b9cf88c6617ddb2fcc0494
                 662eea8ba6b64692dc318250030c6af045cb738bc81ba35b043c3dcb46adf6f58d",
            k: "041a3c03d51b452537ca2a1fea6110353c6d5ed483c4f0f86f4492ca3f378d40
                a994b4477f93c64d928edbbcd3e85a7c709b7ea73ee97986ce3d1438e135543772",
            tt: "00000000000000000000000000000000410000000000000004a65b367a3f613
                 cf9f0654b1b28a1e3a8a40387956c8ba6063e8658563890f46ca1ef6a676598889fc28
                 de2950ab8120b79a5ef1ea4c9f44bc98f585634b46d66410000000000000004589f132
                 18822710d98d8b2123a079041052d9941b9cf88c6617ddb2fcc0494662eea8ba6b6469
                 2dc318250030c6af045cb738bc81ba35b043c3dcb46adf6f58d4100000000000000041
                 a3c03d51b452537ca2a1fea6110353c6d5ed483c4f0f86f4492ca3f378d40a994b4477
                 f93c64d928edbbcd3e85a7c709b7ea73ee97986ce3d1438e1355437722000000000000
                 0007bf46c454b4c1b25799527d896508afd5fc62ef4ec59db1efb49113063d70cca",
            ke: "fc6374762ba5cf11f4b2caa08b2cd1b9",
            kc_a: "5dbd2f477166b7fb6d61febbd77a5563",
            kc_b: "7689b4654407a5faeffdc8f18359d8a3",
            conf_a: "dfb4db8d48ae5a675963ea5e6c19d98d4ea028d8e898dad96ea19a80ade95dca",
            conf_b: "d0f0609d1613138d354f7e95f19fb556bf52d751947241e8c7118df5ef0ae175",
        },
    ];

    #[test]
    fn m_and_n_are_the_rfc_points() {
        assert_eq!(hex(m().to_affine().to_sec1_point(true).as_bytes()), M_SEC1);
        assert_eq!(hex(n().to_affine().to_sec1_point(true).as_bytes()), N_SEC1);
    }

    #[test]
    fn rfc_9382_test_vectors() {
        for (i, v) in RFC_VECTORS.iter().enumerate() {
            let (w, x, y) = (scalar(v.w), scalar(v.x), scalar(v.y));
            let phone = PhoneSide::start_with(x, w, v.a.as_bytes(), v.b.as_bytes());
            assert_eq!(phone.share(), h(v.pa).as_slice(), "vector {i}: pA");
            let pa = decode_point(phone.share()).unwrap();
            let (host, pb) = HostSide::respond_with(&y, &w, v.a.as_bytes(), v.b.as_bytes(), &pa);
            assert_eq!(pb, h(v.pb), "vector {i}: pB");
            let ours = phone.finish(&pb).unwrap();
            for ex in [&host, &ours] {
                assert_eq!(ex.tt, h(v.tt), "vector {i}: TT");
                // K sits before len(w) || w (8 + 32 bytes).
                let end = ex.tt.len() - 40;
                assert_eq!(hex(&ex.tt[end - POINT_LEN..end]), hex(&h(v.k)), "vector {i}: K");
                assert_eq!(hex(&ex.ke), v.ke, "vector {i}: Ke");
                assert_eq!(hex(&ex.kc_a), v.kc_a, "vector {i}: KcA");
                assert_eq!(hex(&ex.kc_b), v.kc_b, "vector {i}: KcB");
                assert_eq!(hex(&ex.phone_confirm()), v.conf_a, "vector {i}: A conf");
                assert_eq!(hex(&ex.host_confirm()), v.conf_b, "vector {i}: B conf");
            }
            assert!(host.check_phone(&h(v.conf_a)), "vector {i}: B takes A's confirmation");
            assert!(ours.check_host(&h(v.conf_b)), "vector {i}: A takes B's confirmation");
        }
    }

    // This protocol with fixed x and y: the app's tests (`Spake2Test.kt`)
    // check the same values, so both sides compute the same bytes.
    const BAGEO_PIN: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    const BAGEO_CODE: &str = "042517";
    const BAGEO_X: &str = "43dd0fd7215bdcb482879fca3220c6a968e66d70b1356cac18bb26c84a78d729";
    const BAGEO_Y: &str = "dcb60106f276b02606d8ef0a328c02e4b629f84f89786af5befb0bc75b6e66be";
    // Worked out separately (plain big-number P-256 arithmetic), not by this code.
    const BAGEO_W: &str = "54df5a70d9cfa82b71b77bc8259f512e01337b922f557500da0aa64bbe7d50b3";
    const BAGEO_PA: &str = "04d69cc6d05a519ba8cb2be7c6f992ecf44b4c11980be878632e25cc6497c86c26\
                            017317e37dfaf235c51c106ab177f2ef54715a79915d55474cc75559b5e57d3f";
    const BAGEO_PB: &str = "04f50d95ef0a57e58801522fca858f574d86ee6ff7846e183aa58abb9026535a9d\
                            ea29e9ceeb017a0e1bba000cfb2e10327f323b4871af90c70069ffb3014133bb";
    const BAGEO_CA: &str = "c80f5c488d96d9445796448d980d39abc76b1aad988be04a73807d2f3dea7ca4";
    const BAGEO_CB: &str = "f7ae371116bad7bb85b28c39568eacce41fecef7957a9464162ca2ba13e43cc3";

    #[test]
    fn bageo_fixed_vector() {
        let w = password(BAGEO_CODE);
        let phone = PhoneSide::start_with(scalar(BAGEO_X), w, PHONE_ID.as_bytes(), host_id(BAGEO_PIN).as_bytes());
        let pa = decode_point(phone.share()).unwrap();
        let (host, pb) = HostSide::respond_with(&scalar(BAGEO_Y), &w, PHONE_ID.as_bytes(), host_id(BAGEO_PIN).as_bytes(), &pa);
        let ours = phone.finish(&pb).unwrap();
        assert_eq!(hex(&scalar_bytes(&w)), BAGEO_W);
        assert_eq!(hex(phone.share()), BAGEO_PA);
        assert_eq!(hex(&pb), BAGEO_PB);
        assert_eq!(hex(&ours.phone_confirm()), BAGEO_CA);
        assert_eq!(hex(&host.host_confirm()), BAGEO_CB);
        assert!(host.check_phone(&h(BAGEO_CA)));
        assert!(ours.check_host(&h(BAGEO_CB)));
    }

    #[test]
    fn identities_and_password() {
        assert_eq!(host_id(&"AB".repeat(32)), format!("bageo-pair-v2:host:{}", "ab".repeat(32)));
        assert_eq!(PHONE_ID, "bageo-pair-v2:phone");
        // w for one code is fixed; another code gives another w.
        assert_eq!(password("123456"), password("123456"));
        assert_ne!(password("123456"), password("123457"));
        // 2^256 mod n = 2^256 - n.
        let shift = <Scalar as Reduce<U256>>::reduce(&U256::MAX) + Scalar::ONE;
        assert_eq!(hex(&scalar_bytes(&shift)), "00000000ffffffff00000000000000004319055258e8617b0c46353d039cdaaf");
    }

    #[test]
    fn a_wrong_code_fails_the_confirmation() {
        let pin = "c3".repeat(32);
        let phone = PhoneSide::start("111111", &pin);
        let (host, pb) = HostSide::respond("222222", &pin, &decode_point(phone.share()).unwrap()).unwrap();
        let ours = phone.finish(&pb).unwrap();
        assert!(!host.check_phone(&ours.phone_confirm()), "Bageo refuses cA");
        assert!(!ours.check_host(&host.host_confirm()), "the phone refuses cB");
    }

    #[test]
    fn another_certificate_fails_the_confirmation() {
        let phone = PhoneSide::start("123456", &"0f".repeat(32));
        let (host, pb) = HostSide::respond("123456", &"a1".repeat(32), &decode_point(phone.share()).unwrap()).unwrap();
        let ours = phone.finish(&pb).unwrap();
        assert!(!host.check_phone(&ours.phone_confirm()), "the phone saw another certificate: refused");
    }

    #[test]
    fn the_same_code_and_certificate_agree_and_shares_are_fresh() {
        let pin = "5e".repeat(32);
        let phone = PhoneSide::start("654321", &pin);
        let again = PhoneSide::start("654321", &pin);
        assert_ne!(phone.share(), again.share(), "a fresh x each time");
        let pa = decode_point(phone.share()).unwrap();
        let (host, pb) = HostSide::respond("654321", &pin, &pa).unwrap();
        let (_, pb2) = HostSide::respond("654321", &pin, &pa).unwrap();
        assert_ne!(pb, pb2, "a fresh y each time");
        let ours = phone.finish(&pb).unwrap();
        assert!(host.check_phone(&ours.phone_confirm()));
        assert!(ours.check_host(&host.host_confirm()));
        assert_eq!(ours.ke, host.ke);
        assert!(!host.check_phone(&[0u8; MAC_LEN]));
        assert!(!host.check_phone(&ours.phone_confirm()[..16]), "a cut MAC");
    }

    #[test]
    fn points_off_the_curve_or_at_infinity_are_refused() {
        let good = PhoneSide::start("123456", &"a1".repeat(32)).share().to_vec();
        assert!(decode_point(&good).is_some());
        let mut off = good.clone();
        off[64] ^= 1;
        assert!(decode_point(&off).is_none(), "not on the curve");
        assert!(decode_point(&[0u8]).is_none(), "the point at infinity");
        assert!(decode_point(&[0u8; POINT_LEN]).is_none());
        assert!(decode_point(&good[..33]).is_none(), "compressed or cut");
        let mut compressed = m().to_affine().to_sec1_point(true).as_bytes().to_vec();
        assert!(decode_point(&compressed).is_none(), "compressed form is not taken");
        compressed.resize(POINT_LEN, 0);
        assert!(decode_point(&compressed).is_none());
        let mut wrong_tag = good.clone();
        wrong_tag[0] = 0x06;
        assert!(decode_point(&wrong_tag).is_none(), "hybrid form is not taken");
        assert!(PhoneSide::start("123456", &"a1".repeat(32)).finish(&off).is_none(), "the phone refuses such a pB");
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(hex_decode("00ABff"), Some(vec![0x00, 0xab, 0xff]));
        assert_eq!(hex_decode("0"), None);
        assert_eq!(hex_decode("zz"), None);
    }
}
