// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Signed release indexes: what a signature covers, which signature files
//! are refused, and the two commands that make keys and signatures. Every
//! key here is made by the test itself.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use bageo_packs::signing::*;

const PACK_INDEX: &str = "bageo-pack-index.json";
const EXTRAS_INDEX: &str = "bageo-extras-index.json";
const VOICES_INDEX: &str = "bageo-voices-index.json";
const BODY: &[u8] = br#"{"format":1,"version":2026112801,"file":"bageo-pack.json","bytes":10,"sha256":"00","min_bageo":"1.0.0"}"#;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("bageo-signing-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn key() -> (Seed, PublicKey) {
    let seed = new_seed().unwrap();
    (seed, public_key_of(&seed).unwrap())
}

fn packs() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_packs"));
    c.env_remove(SIGNING_KEY_ENV);
    c
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_signature_checks_out_only_for_its_own_index_and_key() {
    let (a, pa) = key();
    let (b, pb) = key();
    let sig = sign_index(&a, PACK_INDEX, BODY).unwrap();
    assert_eq!(sig.len(), 129);
    assert!(sig.ends_with('\n'));
    assert_eq!(verify_index(PACK_INDEX, BODY, sig.as_bytes(), &[pa]), Ok(()));
    // Either of two keys.
    assert_eq!(verify_index(PACK_INDEX, BODY, sig.as_bytes(), &[pb, pa]), Ok(()));
    let by_b = sign_index(&b, PACK_INDEX, BODY).unwrap();
    assert_eq!(verify_index(PACK_INDEX, BODY, by_b.as_bytes(), &[pa, pb]), Ok(()));
    // Another key.
    assert_eq!(verify_index(PACK_INDEX, BODY, sig.as_bytes(), &[pb]), Err(SigError::Mismatch));
    // Another index's name with the same bytes.
    for other in [EXTRAS_INDEX, VOICES_INDEX] {
        assert_eq!(verify_index(other, BODY, sig.as_bytes(), &[pa]), Err(SigError::Mismatch), "{other}");
    }
    // Every single changed bit, a byte more or a byte less.
    for i in 0..BODY.len() {
        for bit in 0..8 {
            let mut changed = BODY.to_vec();
            changed[i] ^= 1 << bit;
            assert_eq!(verify_index(PACK_INDEX, &changed, sig.as_bytes(), &[pa]), Err(SigError::Mismatch), "byte {i} bit {bit}");
        }
    }
    let mut longer = BODY.to_vec();
    longer.push(b' ');
    assert_eq!(verify_index(PACK_INDEX, &longer, sig.as_bytes(), &[pa]), Err(SigError::Mismatch));
    assert_eq!(verify_index(PACK_INDEX, &BODY[..BODY.len() - 1], sig.as_bytes(), &[pa]), Err(SigError::Mismatch));
    // A changed signature.
    let mut bent = sig.into_bytes();
    bent[10] = if bent[10] == b'0' { b'1' } else { b'0' };
    assert_eq!(verify_index(PACK_INDEX, BODY, &bent, &[pa]), Err(SigError::Mismatch));
}

#[test]
fn no_key_refuses_every_index() {
    let (a, _) = key();
    let sig = sign_index(&a, PACK_INDEX, BODY).unwrap();
    assert_eq!(verify_index(PACK_INDEX, BODY, sig.as_bytes(), &[]), Err(SigError::NoKey));
    assert_eq!(verify_index(PACK_INDEX, BODY, b"", &[]), Err(SigError::NoKey));
}

#[test]
fn malformed_signature_files_are_refused() {
    let (a, pa) = key();
    let good = sign_index(&a, PACK_INDEX, BODY).unwrap();
    let hex = good.trim_end();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("a newline", b"\n".to_vec()),
        ("without its newline", hex.as_bytes().to_vec()),
        ("one character short", hex.as_bytes()[1..].to_vec()),
        ("one character more", format!("{hex}0\n").into_bytes()),
        ("upper case", format!("{}\n", hex.to_uppercase()).into_bytes()),
        ("two newlines", format!("{hex}\n\n").into_bytes()),
        ("a Windows line end", format!("{hex}\r\n").into_bytes()),
        ("a space first", format!(" {hex}\n").into_bytes()),
        ("base64-like", b"QUJD".repeat(32)),
        ("raw bytes", vec![0u8; 64]),
        ("too large", vec![b'a'; MAX_SIG_BYTES as usize + 1]),
        ("much too large", vec![b'a'; 1 << 20]),
    ];
    for (what, file) in cases {
        let want = if what == "without its newline" { Ok(()) } else { Err(SigError::Malformed) };
        assert_eq!(verify_index(PACK_INDEX, BODY, &file, &[pa]), want, "{what}");
    }
    // Well formed, but no key made it.
    let zeros = format!("{}\n", "0".repeat(128));
    assert_eq!(verify_index(PACK_INDEX, BODY, zeros.as_bytes(), &[pa]), Err(SigError::Mismatch));
}

#[test]
fn index_names_must_be_plain_file_names() {
    let (a, pa) = key();
    let sig = sign_index(&a, PACK_INDEX, BODY).unwrap();
    for name in ["", "../bageo-pack-index.json", "a/b.json", "a\\b.json", "a\nb.json", ".sig", "x".repeat(65).as_str()] {
        assert_eq!(sign_index(&a, name, BODY), Err(SigError::BadName), "{name:?}");
        assert_eq!(verify_index(name, BODY, sig.as_bytes(), &[pa]), Err(SigError::BadName), "{name:?}");
    }
}

#[test]
fn the_signed_message_is_the_label_the_name_and_the_bytes() {
    assert_eq!(signed_message("bageo-voices-index.json", b"{}"), b"bageo-packs-index-v1\nbageo-voices-index.json\n{}".to_vec());
    assert_ne!(signed_message(PACK_INDEX, BODY), signed_message(VOICES_INDEX, BODY));
    // A name with a newline could pass for another name and other bytes,
    // which is why only plain file names are signed or checked.
    assert_eq!(signed_message("a.json", b"b\nc"), signed_message("a.json\nb", b"c"));
    let (a, _) = key();
    assert_eq!(sign_index(&a, "a.json\nb", b"c"), Err(SigError::BadName));
}

#[test]
fn keys_read_back_from_their_text() {
    const ZERO: PublicKey = public_key("0000000000000000000000000000000000000000000000000000000000000000");
    assert_eq!(ZERO, [0u8; 32]);
    let (seed, public) = key();
    assert_eq!(public_key(&to_hex(&public)), public);
    assert_eq!(parse_seed(&format!("  {}\n", to_hex(&seed))), Some(seed));
    assert_eq!(parse_seed(&to_hex(&seed).to_uppercase()), None);
    assert_eq!(parse_seed(&to_hex(&seed)[1..]), None);
    assert_eq!(parse_seed(""), None);
    assert_ne!(new_seed().unwrap(), seed, "a new key each time");
}

#[test]
fn new_signing_key_writes_the_private_key_only_into_its_file() {
    let d = tmp("new-key");
    let out = d.0.join("signing.key");
    let o = packs().args(["new-signing-key", "--out"]).arg(&out).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let saved = fs::read_to_string(&out).unwrap();
    assert_eq!(saved.len(), 65);
    let seed = parse_seed(&saved).expect("64 hex characters");
    let public = to_hex(&public_key_of(&seed).unwrap());
    let said = text(&o);
    assert!(said.contains(&format!("public key: {public}")), "{said}");
    assert!(!said.contains(saved.trim()), "the signing key is never printed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // An existing file is never overwritten.
    let again = packs().args(["new-signing-key", "--out"]).arg(&out).output().unwrap();
    assert_eq!(again.status.code(), Some(1), "{}", text(&again));
    assert_eq!(fs::read_to_string(&out).unwrap(), saved);
    assert!(!text(&again).contains(saved.trim()));
    // Nowhere to write it: nothing made.
    let none = packs().arg("new-signing-key").output().unwrap();
    assert_eq!(none.status.code(), Some(2));
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
}

/// Today's first release number.
fn today() -> u64 {
    bageo_packs::util::today_version()
}

fn now() -> i64 {
    bageo_packs::util::now_secs()
}

#[test]
fn sign_index_signs_with_the_key_in_the_environment() {
    let d = tmp("sign");
    let (seed, public) = key();
    let seq = today().to_string();
    for name in [PACK_INDEX, EXTRAS_INDEX, VOICES_INDEX] {
        let index = d.0.join(name);
        fs::write(&index, BODY).unwrap();
        let o = packs().arg("sign-index").arg(&index).args(["--seq", &seq]).env(SIGNING_KEY_ENV, format!("{}\n", to_hex(&seed))).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        assert!(!text(&o).contains(&to_hex(&seed)), "the signing key is never printed");
        assert!(text(&o).contains(&to_hex(&public)));
        let sig = fs::read(d.0.join(format!("{name}{SIG_SUFFIX}"))).unwrap();
        assert_eq!(verify_index(name, BODY, &sig, &[public]), Ok(()), "{name}");
        let sig2 = fs::read(d.0.join(format!("{name}{SIG2_SUFFIX}"))).unwrap();
        let stamp = verify_index_v2(name, BODY, &sig2, &[public]).unwrap();
        assert_eq!(stamp.seq, today(), "{name}");
        assert!((stamp.issued - now()).abs() < 600, "{name}: signed now");
        assert_eq!(stamp.expires - stamp.issued, i64::from(DEFAULT_VALID_DAYS) * 86_400, "{name}");
        assert_eq!(check_stamp(&stamp, now(), today()), Ok(()));
        let others: Vec<&str> = [PACK_INDEX, EXTRAS_INDEX, VOICES_INDEX].into_iter().filter(|n| *n != name).collect();
        for other in others {
            assert_eq!(verify_index(other, BODY, &sig, &[public]), Err(SigError::Mismatch), "{name} as {other}");
            assert_eq!(verify_index_v2(other, BODY, &sig2, &[public]), Err(SigError::Mismatch), "{name} as {other}");
        }
    }
    // --out picks the file, the stamped one is next to it; --valid-days the expiry.
    let index = d.0.join(PACK_INDEX);
    let out = d.0.join("elsewhere.sig");
    let o = packs()
        .arg("sign-index")
        .arg(&index)
        .args(["--seq", &seq, "--valid-days", "30", "--out"])
        .arg(&out)
        .env(SIGNING_KEY_ENV, to_hex(&seed))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(verify_index(PACK_INDEX, BODY, &fs::read(&out).unwrap(), &[public]), Ok(()));
    let stamp = verify_index_v2(PACK_INDEX, BODY, &fs::read(d.0.join("elsewhere.sig2")).unwrap(), &[public]).unwrap();
    assert_eq!(stamp.expires - stamp.issued, 30 * 86_400);
}

#[test]
fn sign_index_without_a_usable_key_or_release_number_signs_nothing() {
    let d = tmp("no-key");
    let index = d.0.join(PACK_INDEX);
    fs::write(&index, BODY).unwrap();
    let sig = d.0.join(format!("{PACK_INDEX}{SIG_SUFFIX}"));
    let sig2 = d.0.join(format!("{PACK_INDEX}{SIG2_SUFFIX}"));
    let seq = today().to_string();
    let not_a_key = "not-a-key-0123456789";
    for value in [None, Some(""), Some("  \n"), Some(not_a_key), Some(&"A".repeat(64)[..])] {
        let mut c = packs();
        c.arg("sign-index").arg(&index).args(["--seq", &seq]);
        if let Some(v) = value {
            c.env(SIGNING_KEY_ENV, v);
        }
        let o = c.output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{value:?}: {}", text(&o));
        assert!(text(&o).contains(SIGNING_KEY_ENV), "{value:?}");
        assert!(!text(&o).contains(not_a_key), "the value is never printed");
        assert!(!sig.exists() && !sig2.exists(), "{value:?}: no signature written");
    }
    // A missing index: nothing written either.
    let (seed, _) = key();
    let o = packs().arg("sign-index").arg(d.0.join("missing.json")).args(["--seq", &seq]).env(SIGNING_KEY_ENV, to_hex(&seed)).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(!d.0.join("missing.json.sig").exists());
    // No release number, or one that cannot be: nothing signed.
    let o = packs().arg("sign-index").arg(&index).env(SIGNING_KEY_ENV, to_hex(&seed)).output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let later = bageo_packs::util::civil_from_days(bageo_packs::util::now_days() + 3);
    let later = format!("{:04}{:02}{:02}01", later.0, later.1, later.2);
    for (seq, days) in [("2026023001", "90"), ("12345", "90"), (later.as_str(), "90"), (seq.as_str(), "0"), (seq.as_str(), "367"), (seq.as_str(), "x")] {
        let o = packs().arg("sign-index").arg(&index).args(["--seq", seq, "--valid-days", days]).env(SIGNING_KEY_ENV, to_hex(&seed)).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{seq} {days}: {}", text(&o));
        assert!(!sig.exists() && !sig2.exists(), "{seq} {days}");
    }
    // Lower than the previous release, or a previous release that is no number.
    for prev in [(today() + 1).to_string(), "v2026120501".to_string()] {
        let o = packs().arg("sign-index").arg(&index).args(["--seq", &seq, "--prev-seq", &prev]).env(SIGNING_KEY_ENV, to_hex(&seed)).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{prev}: {}", text(&o));
        assert!(!sig.exists() && !sig2.exists(), "{prev}");
    }
    // The same number as the previous release (a release run again) or a higher one: signed.
    for prev in [seq.clone(), (today() - 100).to_string()] {
        let o = packs().arg("sign-index").arg(&index).args(["--seq", &seq, "--prev-seq", &prev]).env(SIGNING_KEY_ENV, to_hex(&seed)).output().unwrap();
        assert!(o.status.success(), "{prev}: {}", text(&o));
        assert!(sig.exists() && sig2.exists());
        fs::remove_file(&sig).unwrap();
        fs::remove_file(&sig2).unwrap();
    }
}

/// The stamp a test signs with: release `seq`, signed `ago` seconds ago,
/// valid for `days`.
fn stamp(seq: u64, ago: i64, days: u32) -> Stamp {
    Stamp::new(seq, now() - ago, days).unwrap()
}

#[test]
fn a_stamped_signature_covers_the_stamp_the_name_and_the_bytes() {
    let (a, pa) = key();
    let (_, pb) = key();
    let st = stamp(today(), 60, 90);
    let file = sign_index_v2(&a, PACK_INDEX, BODY, &st).unwrap();
    assert!(file.ends_with('\n') && file.len() as u64 <= MAX_SIG2_BYTES, "{file}");
    assert_eq!(verify_index_v2(PACK_INDEX, BODY, file.as_bytes(), &[pb, pa]), Ok(st));
    assert_eq!(verify_index_v2(PACK_INDEX, BODY, file.as_bytes(), &[pb]), Err(SigError::Mismatch));
    assert_eq!(verify_index_v2(PACK_INDEX, BODY, file.as_bytes(), &[]), Err(SigError::NoKey));
    for other in [EXTRAS_INDEX, VOICES_INDEX] {
        assert_eq!(verify_index_v2(other, BODY, file.as_bytes(), &[pa]), Err(SigError::Mismatch), "{other}");
    }
    let mut longer = BODY.to_vec();
    longer.push(b' ');
    assert_eq!(verify_index_v2(PACK_INDEX, &longer, file.as_bytes(), &[pa]), Err(SigError::Mismatch));
    // Any field of the stamp changed after signing: a later expiry, a higher
    // number, another signing time.
    let v: serde_json::Value = serde_json::from_str(&file).unwrap();
    for (field, value) in [("expires", v["expires"].as_i64().unwrap() + 86_400), ("seq", (today() + 1) as i64), ("issued", v["issued"].as_i64().unwrap() - 1)] {
        let mut changed = v.clone();
        changed[field] = value.into();
        let changed = changed.to_string();
        assert_eq!(verify_index_v2(PACK_INDEX, BODY, changed.as_bytes(), &[pa]), Err(SigError::Mismatch), "{field}");
    }
    // A plain signature is no stamped one, nor the other way round.
    let plain = sign_index(&a, PACK_INDEX, BODY).unwrap();
    assert_eq!(verify_index_v2(PACK_INDEX, BODY, plain.as_bytes(), &[pa]), Err(SigError::Malformed));
    assert_eq!(verify_index(PACK_INDEX, BODY, file.as_bytes(), &[pa]), Err(SigError::Malformed));
    let msg = signed_message_v2(VOICES_INDEX, &Stamp { seq: 2026120501, issued: 10, expires: 20 }, b"{}");
    assert_eq!(msg, b"bageo-packs-index-v2\nbageo-voices-index.json\nseq 2026120501\nissued 10\nexpires 20\n{}".to_vec());
}

#[test]
fn malformed_stamped_files_and_unsound_stamps_are_refused() {
    let (a, pa) = key();
    let good = sign_index_v2(&a, PACK_INDEX, BODY, &stamp(today(), 60, 90)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&good).unwrap();
    let with = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut c = v.clone();
        f(&mut c);
        c.to_string().into_bytes()
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("not JSON", b"seq 1".to_vec()),
        ("an unknown field", with(&|c| c["note"] = "x".into())),
        ("no expiry", with(&|c| drop(c.as_object_mut().unwrap().remove("expires")))),
        ("upper-case signature", with(&|c| c["sig"] = c["sig"].as_str().unwrap().to_uppercase().into())),
        ("a short signature", with(&|c| c["sig"] = c["sig"].as_str().unwrap()[2..].to_string().into())),
        ("a negative release number", with(&|c| c["seq"] = (-1).into())),
        ("too large", [good.trim_end().as_bytes(), &vec![b' '; MAX_SIG2_BYTES as usize]].concat()),
    ];
    for (what, file) in cases {
        assert_eq!(verify_index_v2(PACK_INDEX, BODY, &file, &[pa]), Err(SigError::Malformed), "{what}");
    }
    // Spaces and a line end around the JSON are fine.
    assert!(verify_index_v2(PACK_INDEX, BODY, format!(" {}\n", good.trim_end()).as_bytes(), &[pa]).is_ok());
    // Stamps that cannot be signed: no real date, no expiry after signing,
    // valid for too long or not at all.
    for (what, s) in [
        ("not a date", Stamp { seq: 2026023001, issued: now(), expires: now() + 86_400 }),
        ("nine digits", Stamp { seq: 202612051, issued: now(), expires: now() + 86_400 }),
        ("expires when signed", Stamp { seq: today(), issued: now(), expires: now() }),
        ("expires before", Stamp { seq: today(), issued: now(), expires: now() - 1 }),
        ("over a year", Stamp { seq: today(), issued: now(), expires: now() + (i64::from(MAX_VALID_DAYS) + 1) * 86_400 }),
        ("before 1970", Stamp { seq: today(), issued: -5, expires: 86_400 }),
    ] {
        assert!(!s.sound(), "{what}");
        assert_eq!(sign_index_v2(&a, PACK_INDEX, BODY, &s), Err(SigError::BadStamp), "{what}");
    }
    assert_eq!(Stamp::new(today(), now(), 0), Err(SigError::BadStamp));
    assert_eq!(Stamp::new(today(), now(), MAX_VALID_DAYS + 1), Err(SigError::BadStamp));
    assert!(Stamp::new(today(), now(), MAX_VALID_DAYS).is_ok());
}

#[test]
fn a_stamp_is_used_before_it_expires_and_never_below_the_highest_number_seen() {
    let st = stamp(today(), 60, 90);
    assert_eq!(check_stamp(&st, now(), 0), Ok(()));
    assert_eq!(check_stamp(&st, now(), today()), Ok(()), "the same release again");
    assert_eq!(check_stamp(&st, now(), today() + 1), Err(SigError::Older));
    assert_eq!(check_stamp(&st, st.expires - 1, 0), Ok(()));
    assert_eq!(check_stamp(&st, st.expires, 0), Err(SigError::Expired));
    assert_eq!(check_stamp(&st, st.expires + 400 * 86_400, 0), Err(SigError::Expired));
    // A number later than tomorrow is refused even when signed: taken in,
    // it would hold every real release back.
    let (y, m, d) = bageo_packs::util::civil_from_days(bageo_packs::util::now_days() + 2);
    let ahead = y as u64 * 1_000_000 + u64::from(m) * 10_000 + u64::from(d) * 100 + 1;
    assert_eq!(check_stamp(&stamp(ahead, 0, 90), now(), 0), Err(SigError::BadStamp));
    let (y, m, d) = bageo_packs::util::civil_from_days(bageo_packs::util::now_days() + 1);
    let tomorrow = y as u64 * 1_000_000 + u64::from(m) * 10_000 + u64::from(d) * 100 + 1;
    assert_eq!(check_stamp(&stamp(tomorrow, 0, 90), now(), 0), Ok(()));
}

// ---- the key list ----

fn statement(seq: u64, keys: &[PublicKey], revoked: &[PublicKey]) -> String {
    key_statement_json(&KeyStatement { seq, keys: keys.to_vec(), revoked: revoked.to_vec() })
}

/// The `.sig` of `body` signed by each of `seeds` in turn.
fn signed_by(seeds: &[&Seed], body: &str) -> String {
    let mut sig: Option<String> = None;
    for s in seeds {
        sig = Some(add_key_signature(sig.as_deref().map(str::as_bytes), s, body.as_bytes()).unwrap());
    }
    sig.unwrap_or_default()
}

#[test]
fn a_key_list_needs_both_backup_keys() {
    let (b1, p1) = key();
    let (b2, p2) = key();
    let (main, pmain) = key();
    let (_, pnew) = key();
    let body = statement(2026120501, &[pnew], &[pmain]);
    let both = signed_by(&[&b1, &b2], &body);
    assert_eq!(both.lines().count(), 2, "{both}");
    let st = verify_key_statement(body.as_bytes(), both.as_bytes(), &[p1, p2]).unwrap();
    assert_eq!(st, KeyStatement { seq: 2026120501, keys: vec![pnew], revoked: vec![pmain] });
    assert_eq!(parse_key_statement(body.as_bytes()), Ok(st));
    assert!(verify_key_statement(body.as_bytes(), signed_by(&[&b2, &b1], &body).as_bytes(), &[p1, p2]).is_ok(), "either order");
    // One backup key, the same one twice, one with an index key: not enough.
    for (what, sig) in [("one", signed_by(&[&b1], &body)), ("twice", signed_by(&[&b1, &b1], &body)), ("with the index key", signed_by(&[&b1, &main], &body))] {
        assert_eq!(verify_key_statement(body.as_bytes(), sig.as_bytes(), &[p1, p2]), Err(SigError::Mismatch), "{what}");
    }
    // Signed by keys that are not the backup keys.
    assert_eq!(verify_key_statement(body.as_bytes(), both.as_bytes(), &[pmain, pnew]), Err(SigError::Mismatch));
    // Fewer than two backup keys in the program: no list is usable.
    assert_eq!(verify_key_statement(body.as_bytes(), both.as_bytes(), &[p1]), Err(SigError::NoKey));
    assert_eq!(verify_key_statement(body.as_bytes(), both.as_bytes(), &[]), Err(SigError::NoKey));
    // An index signature never passes for a list's, nor the other way round.
    let as_index = sign_index(&b1, KEYS_FILE, body.as_bytes()).unwrap();
    assert_eq!(verify_key_statement(body.as_bytes(), as_index.as_bytes(), &[p1, p2]), Err(SigError::Malformed));
    assert_eq!(verify_index(KEYS_FILE, body.as_bytes(), both.as_bytes(), &[p1]), Err(SigError::Malformed));
    // A changed list, a bad signature file.
    let changed = body.replace("2026120501", "2026120502");
    assert_eq!(verify_key_statement(changed.as_bytes(), both.as_bytes(), &[p1, p2]), Err(SigError::Mismatch));
    for bad in [&b"zz"[..], &b""[..], both.to_uppercase().as_bytes(), format!("{both}{both}{both}").as_bytes()] {
        assert_eq!(verify_key_statement(body.as_bytes(), bad, &[p1, p2]), Err(SigError::Malformed));
    }
    // A signature already there for another list is never kept.
    assert_eq!(add_key_signature(Some(both.as_bytes()), &b1, changed.as_bytes()), Err(SigError::Mismatch));
    // The backup keys the list revokes are not used again.
    let revoke_b1 = KeyStatement { seq: 2026120601, keys: vec![], revoked: vec![p1] };
    assert_eq!(usable_backup_keys(&[p1, p2], Some(&revoke_b1), &[]), vec![p2]);
    assert_eq!(usable_backup_keys(&[p1, p2], None, &[p2]), vec![p1]);
}

#[test]
fn a_key_list_that_does_not_read_is_not_signed_or_used() {
    let (backup, pbackup) = key();
    let (backup2, pbackup2) = key();
    let (_, pa) = key();
    let (_, pb) = key();
    let (_, pc) = key();
    let hex = to_hex(&pa);
    let bad = [
        ("not JSON", "keys".to_string()),
        ("format 2", format!(r#"{{"format":2,"seq":2026120501,"revoked":["{hex}"]}}"#)),
        ("no date", format!(r#"{{"format":1,"seq":2026023001,"revoked":["{hex}"]}}"#)),
        ("an unknown field", format!(r#"{{"format":1,"seq":2026120501,"revoked":["{hex}"],"note":"x"}}"#)),
        ("no key at all", r#"{"format":1,"seq":2026120501}"#.to_string()),
        ("upper-case key", format!(r#"{{"format":1,"seq":2026120501,"revoked":["{}"]}}"#, hex.to_uppercase())),
        ("twice", format!(r#"{{"format":1,"seq":2026120501,"revoked":["{hex}","{hex}"]}}"#)),
        ("trusted and revoked", format!(r#"{{"format":1,"seq":2026120501,"keys":["{hex}"],"revoked":["{hex}"]}}"#)),
        ("three new keys", statement(2026120501, &[pa, pb, pc], &[])),
    ];
    for (what, body) in bad {
        assert!(parse_key_statement(body.as_bytes()).is_err(), "{what}");
        assert_eq!(sign_key_statement(&backup, body.as_bytes()), Err(SigError::BadStatement), "{what}");
        // Signed anyway (by hand): refused all the same.
        let msg = signed_keys_message(body.as_bytes());
        let sig = format!(
            "{} {}\n{} {}\n",
            to_hex(&pbackup),
            to_hex(Ed25519::sign(&backup, &msg).as_ref()),
            to_hex(&pbackup2),
            to_hex(Ed25519::sign(&backup2, &msg).as_ref())
        );
        assert_eq!(verify_key_statement(body.as_bytes(), sig.as_bytes(), &[pbackup, pbackup2]), Err(SigError::BadStatement), "{what}");
    }
    let big = vec![b' '; MAX_KEYS_BYTES as usize + 1];
    assert!(parse_key_statement(&big).is_err());
}

/// Signs bytes the way the list's signature does, without its checks.
struct Ed25519;

impl Ed25519 {
    fn sign(seed: &Seed, msg: &[u8]) -> ring::signature::Signature {
        ring::signature::Ed25519KeyPair::from_seed_unchecked(seed).unwrap().sign(msg)
    }
}

#[test]
fn revoked_keys_stay_revoked_and_new_keys_come_in() {
    let (_, old) = key();
    let (_, new) = key();
    let (_, newer) = key();
    // Nothing kept: the built-in key.
    assert_eq!(trusted_keys(&[old], None, &[]), vec![old]);
    // The list revokes the built-in key and trusts a new one.
    let first = merge_statements(None, KeyStatement { seq: 2026120501, keys: vec![new], revoked: vec![old] }).unwrap();
    assert_eq!(trusted_keys(&[old], Some(&first), &[]), vec![new]);
    // An older or the same list again changes nothing.
    assert_eq!(merge_statements(Some(&first), KeyStatement { seq: 2026120401, keys: vec![old], revoked: vec![] }), None);
    assert_eq!(merge_statements(Some(&first), first.clone()), None);
    // A later list cannot trust a revoked key again; its revocations add up.
    let second = merge_statements(Some(&first), KeyStatement { seq: 2026120601, keys: vec![old, newer], revoked: vec![new] }).unwrap();
    assert_eq!(second.revoked, vec![old, new]);
    assert_eq!(second.keys, vec![newer]);
    assert_eq!(trusted_keys(&[old], Some(&second), &[]), vec![newer]);
    // A key the program revokes is never used, whoever lists it.
    assert_eq!(trusted_keys(&[old, new], Some(&KeyStatement { seq: 2026120501, keys: vec![newer], revoked: vec![] }), &[newer]), vec![old, new]);
    assert_eq!(trusted_keys(&[old], None, &[old]), Vec::<PublicKey>::new());
}

#[test]
fn the_keys_folder_holds_only_a_well_formed_list_and_its_signature() {
    let d = tmp("keys-folder");
    assert!(check_key_files(&d.0).is_empty(), "no keys/ folder: nothing to check");
    let keys = d.0.join("keys");
    fs::create_dir_all(&keys).unwrap();
    let (backup, _) = key();
    let (backup2, _) = key();
    let (_, old) = key();
    let body = statement(2026120501, &[], &[old]);
    fs::write(keys.join(KEYS_FILE), &body).unwrap();
    let issues = check_key_files(&d.0);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].rule, bageo_packs::rule::KEYS);
    let sig_file = keys.join(format!("{KEYS_FILE}{SIG_SUFFIX}"));
    // One backup key's signature is not enough; a signature of another list neither.
    fs::write(&sig_file, signed_by(&[&backup], &body)).unwrap();
    assert_eq!(check_key_files(&d.0).len(), 1);
    let other = statement(2026120502, &[], &[old]);
    fs::write(&sig_file, signed_by(&[&backup, &backup2], &other)).unwrap();
    assert_eq!(check_key_files(&d.0).len(), 1);
    fs::write(&sig_file, signed_by(&[&backup, &backup2], &body)).unwrap();
    assert!(check_key_files(&d.0).is_empty(), "{:?}", check_key_files(&d.0));
    // Anything else in the folder, a broken list or signature.
    fs::write(keys.join("backup.key"), to_hex(&backup)).unwrap();
    assert_eq!(check_key_files(&d.0).len(), 1);
    fs::remove_file(keys.join("backup.key")).unwrap();
    fs::write(keys.join(KEYS_FILE), b"{}").unwrap();
    assert_eq!(check_key_files(&d.0).len(), 1);
    fs::write(keys.join(KEYS_FILE), &body).unwrap();
    fs::write(keys.join(format!("{KEYS_FILE}{SIG_SUFFIX}")), b"not a signature").unwrap();
    assert_eq!(check_key_files(&d.0).len(), 1);
}

#[test]
fn sign_keys_signs_a_list_with_each_backup_key_file_in_turn() {
    let d = tmp("sign-keys");
    let mut keys = Vec::new();
    for name in ["backup-1.key", "backup-2.key"] {
        let key_file = d.0.join(name);
        let o = packs().args(["new-signing-key", "--out"]).arg(&key_file).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        let seed = parse_seed(&fs::read_to_string(&key_file).unwrap()).unwrap();
        keys.push((key_file, seed, public_key_of(&seed).unwrap()));
    }
    let backups = [keys[0].2, keys[1].2];
    let key_file = keys[0].0.clone();
    let (_, old) = key();
    let (_, new) = key();
    let list = d.0.join(KEYS_FILE);
    let sig_file = d.0.join(format!("{KEYS_FILE}{SIG_SUFFIX}"));
    fs::write(&list, statement(2026120501, &[new], &[old])).unwrap();
    // The first key: one signature of the two needed.
    let o = packs().arg("sign-keys").arg(&list).arg("--key-file").arg(&keys[0].0).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let said = text(&o);
    assert!(said.contains(&to_hex(&keys[0].2)) && said.contains(&format!("revoked: {}", to_hex(&old))) && said.contains(&format!("trusted: {}", to_hex(&new))), "{said}");
    assert!(said.contains("signatures: 1 of the 2 needed"), "{said}");
    assert!(!said.contains(&to_hex(&keys[0].1)), "the backup key is never printed");
    assert_eq!(verify_key_statement(&fs::read(&list).unwrap(), &fs::read(&sig_file).unwrap(), &backups), Err(SigError::Mismatch));
    // The second key adds its own; signing again with a key changes nothing.
    for (k, n) in [(1, 2), (0, 2)] {
        let o = packs().arg("sign-keys").arg(&list).arg("--key-file").arg(&keys[k].0).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        assert!(text(&o).contains(&format!("signatures: {n} of the 2 needed")), "{}", text(&o));
        assert!(!text(&o).contains(&to_hex(&keys[k].1)));
    }
    assert!(verify_key_statement(&fs::read(&list).unwrap(), &fs::read(&sig_file).unwrap(), &backups).is_ok());
    // The list changed after the first signature: the old signatures are not kept.
    fs::write(&list, statement(2026120502, &[new], &[old])).unwrap();
    let before = fs::read(&sig_file).unwrap();
    let o = packs().arg("sign-keys").arg(&list).arg("--key-file").arg(&keys[1].0).output().unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(fs::read(&sig_file).unwrap(), before);
    // A list that does not read, or no usable key: nothing signed.
    let bad = d.0.join("bad.json");
    fs::write(&bad, b"{}").unwrap();
    let o = packs().arg("sign-keys").arg(&bad).arg("--key-file").arg(&key_file).output().unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(!d.0.join("bad.json.sig").exists());
    let not_key = d.0.join("not.key");
    fs::write(&not_key, b"secret-but-not-a-key").unwrap();
    let o = packs().arg("sign-keys").arg(&list).arg("--key-file").arg(&not_key).args(["--out"]).arg(d.0.join("x.sig")).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(!text(&o).contains("secret-but-not-a-key"));
    assert!(!d.0.join("x.sig").exists());
    let o = packs().arg("sign-keys").arg(&list).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
}
