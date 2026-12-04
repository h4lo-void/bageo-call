// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A look at an uploaded sound file before the decoder reads it
//! ([`crate::ambience_user`]). Only MP3, WAV and FLAC are taken. The decoder
//! (symphonia 0.5) takes some length fields of a file at their word and sets
//! that much memory aside before it reads; a failed allocation ends the whole
//! program. So a file is only handed on when:
//!
//! - after any ID3v2 tags in front (checked to end inside the file, then cut
//!   off and never parsed) and the zero bytes some writers leave after them,
//!   it starts with `RIFF…WAVE`, `fLaC`, or three MP3 (MPEG Layer III) frame
//!   headers in a row, each where the one before it ends;
//! - every length in its structure fits in what is left of the file: RIFF
//!   chunks, FLAC metadata blocks and the comments and pictures in them;
//! - its sample rate (4–192 kHz) and channels (1–8) are within reach.
//!
//! The file then goes straight to the reader of that format: nothing searches
//! it for another format further on.

use axum::body::Bytes;

use crate::ambience_user::Refused;

/// The highest sample rate taken (the decoder's work grows with it).
pub(crate) const MAX_RATE: u32 = 192_000;
pub(crate) const MIN_RATE: u32 = 4_000;
pub(crate) const MAX_CHANNELS: usize = 8;
/// ID3v2 tags cut off in front.
const ID3_MAX_TAGS: usize = 4;
/// MP3 frames that must follow one another at the start.
const MP3_FRAMES: usize = 3;
const RIFF_MAX_CHUNKS: usize = 4096;
const FLAC_MAX_BLOCKS: usize = 4096;

/// The format found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Wav,
    Flac,
    Mp3,
}

const BAD: Refused = Refused::BadFile;

fn be16(b: &[u8], at: usize) -> Result<u16, Refused> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or(BAD)
}
fn be32(b: &[u8], at: usize) -> Result<u32, Refused> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or(BAD)
}
fn le16(b: &[u8], at: usize) -> Result<u16, Refused> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or(BAD)
}
fn le32(b: &[u8], at: usize) -> Result<u32, Refused> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or(BAD)
}

/// `n` bytes from `at` are inside `b`: the end, or BadFile.
fn take(b: &[u8], at: usize, n: u64) -> Result<usize, Refused> {
    let end = (at as u64).checked_add(n).ok_or(BAD)?;
    if end > b.len() as u64 {
        return Err(BAD);
    }
    Ok(end as usize)
}

fn rate_ok(rate: u32) -> bool {
    (MIN_RATE..=MAX_RATE).contains(&rate)
}

fn channels_ok(n: usize) -> bool {
    (1..=MAX_CHANNELS).contains(&n)
}

/// The file without the ID3v2 tags in front, and what it is. Format for a
/// file that is none of the three (M4A, Ogg, Opus, AAC …), BadFile for one
/// whose structure does not hold.
pub(crate) fn screen(file: Bytes) -> Result<(Bytes, Kind), Refused> {
    let file = strip_id3(file)?;
    let b = &file[..];
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        riff(b)?;
        Ok((file, Kind::Wav))
    } else if b.starts_with(b"fLaC") {
        flac(b)?;
        Ok((file, Kind::Flac))
    } else if mp3_frame(b, 0).is_some() {
        let end = mp3(b)?;
        Ok((file.slice(..end), Kind::Mp3))
    } else {
        Err(Refused::Format)
    }
}

/// Cuts ID3v2 tags (and the zero bytes after them) off the front; each tag
/// must end inside the file.
fn strip_id3(mut file: Bytes) -> Result<Bytes, Refused> {
    for _ in 0..ID3_MAX_TAGS {
        if !file.starts_with(b"ID3") {
            break;
        }
        let h = file.get(..10).ok_or(BAD)?;
        if h[3] == 0xFF || h[4] == 0xFF || h[6..10].iter().any(|v| v & 0x80 != 0) {
            return Err(BAD);
        }
        let size = h[6..10].iter().fold(0u64, |a, v| (a << 7) | u64::from(*v));
        let footer = if h[5] & 0x10 != 0 { 10 } else { 0 };
        let end = take(&file, 10, size + footer)?;
        let rest = file.slice(end..);
        let pad = rest.iter().take_while(|v| **v == 0).count();
        file = rest.slice(pad..);
    }
    Ok(file)
}

// ---------------------------------------------------------------- MP3

/// An MPEG Layer III frame header at `at`: the frame's length and what must
/// stay the same from frame to frame (version and sample rate).
fn mp3_frame(b: &[u8], at: usize) -> Option<(usize, u8)> {
    const BITRATE_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const BITRATE_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let h = b.get(at..at + 4)?;
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (h[1] >> 3) & 3; // 3: MPEG-1, 2: MPEG-2, 0: MPEG-2.5
    let layer = (h[1] >> 1) & 3; // 1: Layer III
    let bitrate = usize::from(h[2] >> 4);
    let rate = usize::from((h[2] >> 2) & 3);
    if version == 1 || layer != 1 || bitrate == 0 || bitrate == 15 || rate == 3 {
        return None;
    }
    // Emphasis 2 is reserved.
    if h[3] & 3 == 2 {
        return None;
    }
    let pad = u32::from((h[2] >> 1) & 1);
    let (kbps, hz, per) = match version {
        3 => (BITRATE_V1[bitrate], [44_100, 48_000, 32_000][rate], 144_000),
        2 => (BITRATE_V2[bitrate], [22_050, 24_000, 16_000][rate], 72_000),
        _ => (BITRATE_V2[bitrate], [11_025, 12_000, 8_000][rate], 72_000),
    };
    let len = (per * kbps / hz + pad) as usize;
    let mono = u8::from(h[3] >> 6 == 3);
    (len >= 4).then_some((len, (version << 3) | ((rate as u8) << 1) | mono))
}

/// The frames that follow one another from the start, each where the one
/// before ends with the same version, rate and mono or not: at least
/// [`MP3_FRAMES`] of them. Returns where they end; what comes after (an ID3v1
/// or APE tag, junk, another file) is left out, so the reader never searches
/// through it for a frame (each wrong guess there costs it a frame's worth of reading).
fn mp3(b: &[u8]) -> Result<usize, Refused> {
    let mut at = 0usize;
    let mut first = None;
    let mut frames = 0usize;
    while let Some((len, key)) = mp3_frame(b, at) {
        if *first.get_or_insert(key) != key || at + len > b.len() {
            break;
        }
        at += len;
        frames += 1;
    }
    if frames < MP3_FRAMES {
        return Err(BAD);
    }
    Ok(at)
}

// ---------------------------------------------------------------- WAV

fn riff(b: &[u8]) -> Result<(), Refused> {
    let mut at = 12usize;
    let mut fmt = false;
    for _ in 0..RIFF_MAX_CHUNKS {
        let id = b.get(at..at + 4).ok_or(BAD)?;
        let size = u64::from(le32(b, at + 4)?);
        let body = at + 8;
        if id == b"data" {
            // The sound runs to its end (or the file's): it is read a piece at a time.
            return if fmt { Ok(()) } else { Err(BAD) };
        }
        let end = take(b, body, size)?;
        match id {
            b"fmt " => {
                wav_fmt(&b[body..end])?;
                fmt = true;
            }
            b"LIST" => {
                let list = &b[body..end];
                let mut p = 4usize.min(list.len());
                while p + 8 <= list.len() {
                    let n = u64::from(le32(list, p + 4)?);
                    let e = take(list, p + 8, n)?;
                    p = e + (e & 1);
                }
            }
            _ => {}
        }
        at = end + (end & 1);
    }
    Err(BAD)
}

fn wav_fmt(f: &[u8]) -> Result<(), Refused> {
    if f.len() < 16 {
        return Err(BAD);
    }
    let channels = usize::from(le16(f, 2)?);
    let rate = le32(f, 4)?;
    let align = le16(f, 12)?;
    if !channels_ok(channels) || !rate_ok(rate) || align == 0 {
        return Err(BAD);
    }
    Ok(())
}

// ---------------------------------------------------------------- FLAC

/// A Vorbis comment block (little-endian lengths), and the cover pictures in it.
fn vorbis_comment(b: &[u8]) -> Result<(), Refused> {
    use base64::Engine as _;
    let vendor = u64::from(le32(b, 0)?);
    let mut at = take(b, 4, vendor)?;
    let count = u64::from(le32(b, at)?);
    at += 4;
    if count.saturating_mul(4) > (b.len() - at) as u64 {
        return Err(BAD);
    }
    for _ in 0..count {
        let n = u64::from(le32(b, at)?);
        let end = take(b, at + 4, n)?;
        let comment = &b[at + 4..end];
        if let Some(eq) = comment.iter().position(|c| *c == b'=') {
            if comment[..eq].eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE") {
                let pic = base64::engine::general_purpose::STANDARD.decode(&comment[eq + 1..]).map_err(|_| BAD)?;
                flac_picture(&pic)?;
            }
        }
        at = end;
    }
    Ok(())
}

/// A FLAC picture block (big-endian lengths).
fn flac_picture(b: &[u8]) -> Result<(), Refused> {
    let mime = u64::from(be32(b, 4)?);
    let at = take(b, 8, mime)?;
    let desc = u64::from(be32(b, at)?);
    let at = take(b, at + 4, desc)?;
    let data = u64::from(be32(b, at + 16)?);
    take(b, at + 20, data)?;
    Ok(())
}

/// One metadata block's body by its type.
fn flac_block(kind: u8, body: &[u8]) -> Result<(), Refused> {
    match kind {
        0 => {
            if body.len() < 18 {
                return Err(BAD);
            }
            let rate = (u32::from(body[10]) << 12) | (u32::from(body[11]) << 4) | (u32::from(body[12]) >> 4);
            if !rate_ok(rate) {
                return Err(BAD);
            }
            Ok(())
        }
        4 => vorbis_comment(body),
        6 => flac_picture(body),
        127 => Err(BAD),
        _ => Ok(()),
    }
}

fn flac(b: &[u8]) -> Result<(), Refused> {
    let mut at = 4usize;
    for i in 0..FLAC_MAX_BLOCKS {
        let head = *b.get(at).ok_or(BAD)?;
        let len = (u64::from(*b.get(at + 1).ok_or(BAD)?) << 16) | u64::from(be16(b, at + 2)?);
        let end = take(b, at + 4, len)?;
        let kind = head & 0x7F;
        if (i == 0) != (kind == 0) {
            return Err(BAD);
        }
        flac_block(kind, &b[at + 4..end])?;
        at = end;
        if head & 0x80 != 0 {
            return Ok(());
        }
    }
    Err(BAD)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn ok(b: &[u8]) -> Result<Kind, Refused> {
        screen(Bytes::copy_from_slice(b)).map(|(_, k)| k)
    }

    const MP3: &[u8] = include_bytes!("../tests/data/ambience/amb.mp3");
    const M4A: &[u8] = include_bytes!("../tests/data/ambience/amb.m4a");
    const OPUS: &[u8] = include_bytes!("../tests/data/ambience/amb.opus");
    const FLAC: &[u8] = include_bytes!("../tests/data/ambience/amb.flac");
    const VORBIS: &[u8] = include_bytes!("../tests/data/ambience/amb.ogg");

    fn wav(rate: u32, channels: u16) -> Vec<u8> {
        crate::calls::wav_from_pcm(&vec![0u8; 4000 * usize::from(channels)], rate, channels)
    }

    #[test]
    fn mp3_wav_and_flac_pass_and_everything_else_is_another_format() {
        assert_eq!(ok(MP3), Ok(Kind::Mp3));
        assert_eq!(ok(FLAC), Ok(Kind::Flac));
        assert_eq!(ok(&wav(48_000, 2)), Ok(Kind::Wav));
        for other in [M4A, OPUS, VORBIS, b"".as_slice(), b"hello", b"\xFF\xF1\x50\x80\x02\x1F\xFC", b"\xFF\xF9\x50\x80"] {
            assert_eq!(ok(other), Err(Refused::Format), "{:?}", &other[..other.len().min(8)]);
        }
    }

    pub(crate) fn id3(size: u32, frame_len: u32) -> Vec<u8> {
        let mut t = b"ID3\x03\x00\x00".to_vec();
        t.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7F) as u8));
        t.extend_from_slice(b"APIC");
        t.extend_from_slice(&frame_len.to_be_bytes());
        t.extend_from_slice(&[0, 0, 3]);
        t.resize(10 + size as usize, 0);
        t
    }

    #[test]
    fn id3_tags_in_front_are_cut_off_never_read() {
        // A frame that says it is 4 GB: never parsed, the tag is cut off whole,
        // and the zero bytes after it however many there are.
        let mut f = id3(64, u32::MAX);
        f.extend(vec![0u8; 10_000]);
        f.extend_from_slice(MP3);
        let (rest, kind) = screen(Bytes::from(f)).unwrap();
        let (alone, _) = screen(Bytes::from_static(MP3)).unwrap();
        assert_eq!((kind, &rest[..]), (Kind::Mp3, &alone[..]));
        assert!(MP3.starts_with(&rest) && rest.len() * 10 > MP3.len() * 9);
        // A tag longer than the file, or something else before the sound.
        let mut long = id3(64, 1);
        long[6..10].copy_from_slice(&[0x7F, 0x7F, 0x7F, 0x7F]);
        assert_eq!(ok(&long), Err(BAD));
        let mut junk = vec![1u8; 100];
        junk.extend(id3(64, u32::MAX));
        junk.extend_from_slice(MP3);
        assert_eq!(ok(&junk), Err(Refused::Format));
    }

    /// Only an MP3 frame header in front, another format behind it: refused,
    /// never searched for what comes later.
    #[test]
    fn one_mp3_header_in_front_of_another_format_is_not_an_mp3() {
        let (len, _) = mp3_frame(MP3, 0).expect("the sample starts with a frame");
        for behind in [M4A, VORBIS, &id3(64, u32::MAX)[..]] {
            let mut f = MP3[..4].to_vec();
            f.extend_from_slice(behind);
            assert_eq!(ok(&f), Err(BAD));
            // One whole frame, then the other format.
            let mut f = MP3[..len].to_vec();
            f.extend_from_slice(behind);
            assert_eq!(ok(&f), Err(BAD));
        }
        // Frames that change version or rate from one to the next.
        let mut f = MP3.to_vec();
        f[len + 2] ^= 0x04;
        assert_eq!(ok(&f), Err(BAD));
        // Whatever follows the frames (a tag, junk, another file) is left out.
        let (alone, _) = screen(Bytes::from_static(MP3)).unwrap();
        for behind in [M4A, VORBIS, b"TAG".as_slice()] {
            let f = [MP3, behind].concat();
            let (rest, kind) = screen(Bytes::from(f)).unwrap();
            assert_eq!((kind, rest.len()), (Kind::Mp3, alone.len()));
        }
        // Layer I / II and free-format headers are not MP3 here.
        assert_eq!(mp3_frame(&[0xFF, 0xFD, 0x90, 0x00], 0), None);
        assert_eq!(mp3_frame(&[0xFF, 0xFB, 0x00, 0x00], 0), None);
    }

    #[test]
    fn wav_chunks_rates_and_channels_are_checked() {
        assert_eq!(ok(&wav(768_000, 1)), Err(BAD));
        assert_eq!(ok(&wav(2_000, 1)), Err(BAD));
        assert_eq!(ok(&wav(16_000, 9)), Err(BAD));
        // A LIST chunk that says it is 4 GB.
        let mut f = wav(16_000, 1);
        let data = f.split_off(36);
        f.extend_from_slice(b"LIST");
        f.extend_from_slice(&u32::MAX.to_le_bytes());
        f.extend_from_slice(b"INFO");
        f.extend_from_slice(&data);
        assert_eq!(ok(&f), Err(BAD));
        // A sound chunk that says more than there is: read as far as it goes.
        let mut d = wav(16_000, 1);
        d[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(ok(&d), Ok(Kind::Wav));
    }

    /// The sample FLAC with `kind` / `body` as a block right after STREAMINFO;
    /// the rest of the file (its other blocks and the sound) kept.
    pub(crate) fn flac_with(kind: u8, body: &[u8]) -> Vec<u8> {
        let si_len = (usize::from(FLAC[5]) << 16) | (usize::from(FLAC[6]) << 8) | usize::from(FLAC[7]);
        let after = 8 + si_len;
        let mut f = FLAC[..4].to_vec();
        f.push(FLAC[4] & 0x7F);
        f.extend_from_slice(&FLAC[5..after]);
        let last = FLAC[4] & 0x80 != 0;
        f.push(if last { 0x80 | kind } else { kind });
        f.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        f.extend_from_slice(body);
        f.extend_from_slice(&FLAC[after..]);
        f
    }

    pub(crate) fn comment(entries: &[&[u8]], claimed: Option<u32>) -> Vec<u8> {
        let mut c = 3u32.to_le_bytes().to_vec();
        c.extend_from_slice(b"abc");
        c.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in entries {
            c.extend_from_slice(&claimed.unwrap_or(e.len() as u32).to_le_bytes());
            c.extend_from_slice(e);
        }
        c
    }

    /// A picture block: `mime_len` as written, then a small PNG-like image.
    pub(crate) fn picture(mime_len: u32) -> Vec<u8> {
        let mut p = 3u32.to_be_bytes().to_vec();
        p.extend_from_slice(&mime_len.to_be_bytes());
        p.extend_from_slice(b"image/png");
        p.extend_from_slice(&0u32.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 16, 0, 0, 0, 16, 0, 0, 0, 24, 0, 0, 0, 0]);
        let img = [0x89u8, b'P', b'N', b'G', 0, 0, 0, 0];
        p.extend_from_slice(&(img.len() as u32).to_be_bytes());
        p.extend_from_slice(&img);
        p
    }

    #[test]
    fn flac_comments_and_pictures_must_fit() {
        assert_eq!(ok(&flac_with(4, &comment(&[b"TITLE=rain"], None))), Ok(Kind::Flac));
        assert_eq!(ok(&flac_with(6, &picture(9))), Ok(Kind::Flac));
        assert_eq!(ok(&flac_with(4, &comment(&[b"TITLE=rain"], Some(u32::MAX)))), Err(BAD));
        assert_eq!(ok(&flac_with(6, &picture(0xFFFF_FFF0))), Err(BAD));
        // A picture inside a comment (base64).
        use base64::Engine as _;
        let pic = base64::engine::general_purpose::STANDARD.encode(picture(0xFFFF_FFF0));
        let entry = format!("METADATA_BLOCK_PICTURE={pic}");
        assert_eq!(ok(&flac_with(4, &comment(&[entry.as_bytes()], None))), Err(BAD));
        // A block longer than the file.
        let mut f = FLAC[..8].to_vec();
        f[5..8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
        assert_eq!(ok(&f), Err(BAD));
    }
}
