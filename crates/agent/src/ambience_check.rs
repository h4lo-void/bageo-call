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
//! What the reader then gets is made from what was checked: a WAV anew (a
//! standard `fmt ` chunk written here and the sound, nothing else), a FLAC as
//! `fLaC`, STREAMINFO and the frames, an MP3 cut where its frames end. It goes
//! straight to the reader of that format: nothing searches it for another
//! format further on.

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
        // A new file from what was checked: a standard fmt chunk made here and
        // the sound; every other chunk (LIST, JUNK, fact …) is left out.
        let (fmt, data) = riff(b)?;
        Ok((Bytes::from(fmt.rebuild(&b[data])), Kind::Wav))
    } else if b.starts_with(b"fLaC") {
        // Only STREAMINFO (marked last) and the frames go on: tags, pictures, seek
        // tables and the rest are checked here and never read by the reader.
        let (info, frames) = flac(b)?;
        let mut kept = Vec::with_capacity(8 + (info.end - info.start) + (b.len() - frames));
        kept.extend_from_slice(b"fLaC");
        kept.push(0x80);
        kept.extend_from_slice(&((info.end - info.start) as u32).to_be_bytes()[1..]);
        kept.extend_from_slice(&b[info]);
        kept.extend_from_slice(&b[frames..]);
        Ok((Bytes::from(kept), Kind::Flac))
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

/// The checked `fmt ` chunk and where the sound lies (as much of the `data`
/// chunk as the file holds, in whole blocks). Chunks before `data` other than
/// `fmt ` only have to fit; nothing of them is kept.
fn riff(b: &[u8]) -> Result<(WavFmt, std::ops::Range<usize>), Refused> {
    let mut at = 12usize;
    let mut fmt = None;
    for _ in 0..RIFF_MAX_CHUNKS {
        let id = b.get(at..at + 4).ok_or(BAD)?;
        let size = u64::from(le32(b, at + 4)?);
        let body = at + 8;
        if id == b"data" {
            let fmt: WavFmt = fmt.ok_or(BAD)?;
            // As much as is there (the size may say more), in whole blocks.
            let len = size.min((b.len() - body) as u64) as usize;
            let len = len - len % fmt.align;
            if len == 0 {
                return Err(BAD);
            }
            return Ok((fmt, body..body + len));
        }
        let end = take(b, body, size)?;
        if id == b"fmt " {
            if fmt.is_some() {
                return Err(BAD);
            }
            fmt = Some(wav_fmt(&b[body..end])?);
        }
        at = end + (end & 1);
    }
    Err(BAD)
}

const PCM: u16 = 0x0001;
const MS_ADPCM: u16 = 0x0002;
const FLOAT: u16 = 0x0003;
const ALAW: u16 = 0x0006;
const MULAW: u16 = 0x0007;
const IMA_ADPCM: u16 = 0x0011;
const EXTENSIBLE: u16 = 0xFFFE;
/// The coefficient pairs every MS ADPCM file uses (and the only ones taken).
const MS_COEFS: [(i16, i16); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

/// What a `fmt ` chunk says, checked; `code` is the real format (an
/// extensible chunk's sub-format).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WavFmt {
    code: u16,
    channels: usize,
    rate: u32,
    align: usize,
    bits: usize,
}

/// The `fmt ` chunk: the reader sizes its packets from the block size, so it
/// must be what the format and channels make it.
fn wav_fmt(f: &[u8]) -> Result<WavFmt, Refused> {
    if f.len() < 16 {
        return Err(BAD);
    }
    let mut code = le16(f, 0)?;
    let channels = usize::from(le16(f, 2)?);
    let rate = le32(f, 4)?;
    let align = usize::from(le16(f, 12)?);
    let bits = usize::from(le16(f, 14)?);
    if !channels_ok(channels) || !rate_ok(rate) || align == 0 {
        return Err(BAD);
    }
    if code == EXTENSIBLE {
        // The real format is the first two bytes of the sub-format GUID.
        if f.len() < 40 {
            return Err(BAD);
        }
        code = le16(f, 24)?;
    }
    let ok = match code {
        PCM => matches!(bits, 8 | 16 | 24 | 32) && align == channels * bits / 8,
        FLOAT => matches!(bits, 32 | 64) && align == channels * bits / 8,
        ALAW | MULAW => channels <= 2 && bits == 8 && align == channels,
        // The decoder takes mono and stereo only; each block holds its headers
        // (7 bytes a channel for MS, 4 for IMA) and at least one sample more.
        // MS ADPCM must use the usual coefficients: the new chunk carries those.
        MS_ADPCM => {
            channels <= 2
                && bits == 4
                && (7 * channels + 1..=8192).contains(&align)
                && le16(f, 20) == Ok(MS_COEFS.len() as u16)
                && MS_COEFS.iter().enumerate().all(|(i, (a, c))| {
                    le16(f, 22 + 4 * i) == Ok(*a as u16) && le16(f, 24 + 4 * i) == Ok(*c as u16)
                })
        }
        // IMA stereo comes in 8-byte groups after the headers.
        IMA_ADPCM => {
            channels <= 2 && bits == 4 && (4 * channels + 1..=8192).contains(&align) && (channels == 1 || (align - 8) % 8 == 0)
        }
        _ => false,
    };
    if !ok {
        return Err(BAD);
    }
    Ok(WavFmt { code, channels, rate, align, bits })
}

impl WavFmt {
    /// Samples a block holds, for the ADPCM formats.
    fn samples_per_block(&self) -> usize {
        match self.code {
            MS_ADPCM => (self.align - 7 * self.channels) * 2 / self.channels + 2,
            IMA_ADPCM => (self.align - 4 * self.channels) * 2 / self.channels + 1,
            _ => 1,
        }
    }

    /// The standard `fmt ` chunk of this format, at the length the reader reads:
    /// PCM 16 bytes; float, a-law and mu-law 18 (no extra bytes); more than two
    /// channels of PCM or float 40 (WAVE_FORMAT_EXTENSIBLE with the usual
    /// speaker layout); IMA ADPCM 20; MS ADPCM 50 with its coefficients.
    fn chunk(&self) -> Vec<u8> {
        let wide = self.channels > 2 && matches!(self.code, PCM | FLOAT);
        let tag = if wide { EXTENSIBLE } else { self.code };
        let spb = self.samples_per_block() as u64;
        let byte_rate = (u64::from(self.rate) * self.align as u64 / spb) as u32;
        let mut f = Vec::with_capacity(50);
        f.extend_from_slice(&tag.to_le_bytes());
        f.extend_from_slice(&(self.channels as u16).to_le_bytes());
        f.extend_from_slice(&self.rate.to_le_bytes());
        f.extend_from_slice(&byte_rate.to_le_bytes());
        f.extend_from_slice(&(self.align as u16).to_le_bytes());
        f.extend_from_slice(&(self.bits as u16).to_le_bytes());
        match (wide, self.code) {
            (true, _) => {
                // Front left, right, centre, LFE, back left, right, side left, right.
                const MASKS: [u32; 9] = [0, 0x4, 0x3, 0x7, 0x33, 0x37, 0x3F, 0x13F, 0x63F];
                f.extend_from_slice(&22u16.to_le_bytes());
                f.extend_from_slice(&(self.bits as u16).to_le_bytes());
                f.extend_from_slice(&MASKS[self.channels].to_le_bytes());
                f.extend_from_slice(&self.code.to_le_bytes());
                f.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
            }
            (false, PCM) => {}
            (false, IMA_ADPCM) => {
                f.extend_from_slice(&2u16.to_le_bytes());
                f.extend_from_slice(&(spb as u16).to_le_bytes());
            }
            (false, MS_ADPCM) => {
                f.extend_from_slice(&32u16.to_le_bytes());
                f.extend_from_slice(&(spb as u16).to_le_bytes());
                f.extend_from_slice(&(MS_COEFS.len() as u16).to_le_bytes());
                for (a, c) in MS_COEFS {
                    f.extend_from_slice(&a.to_le_bytes());
                    f.extend_from_slice(&c.to_le_bytes());
                }
            }
            _ => f.extend_from_slice(&0u16.to_le_bytes()),
        }
        f
    }

    /// A whole new WAV: RIFF, this format's standard `fmt ` chunk, the sound.
    fn rebuild(&self, sound: &[u8]) -> Vec<u8> {
        let fmt = self.chunk();
        let pad = sound.len() & 1;
        let riff_len = 4 + 8 + fmt.len() + 8 + sound.len() + pad;
        let mut w = Vec::with_capacity(8 + riff_len);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(riff_len as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        w.extend_from_slice(&fmt);
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(sound.len() as u32).to_le_bytes());
        w.extend_from_slice(sound);
        if pad == 1 {
            w.push(0);
        }
        w
    }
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
            if body.len() != 34 {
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

/// The blocks checked; returns where STREAMINFO's body lies and where the frames start.
fn flac(b: &[u8]) -> Result<(std::ops::Range<usize>, usize), Refused> {
    let mut at = 4usize;
    let mut info = 0..0;
    for i in 0..FLAC_MAX_BLOCKS {
        let head = *b.get(at).ok_or(BAD)?;
        let len = (u64::from(*b.get(at + 1).ok_or(BAD)?) << 16) | u64::from(be16(b, at + 2)?);
        let end = take(b, at + 4, len)?;
        let kind = head & 0x7F;
        if (i == 0) != (kind == 0) {
            return Err(BAD);
        }
        flac_block(kind, &b[at + 4..end])?;
        if i == 0 {
            info = at + 4..end;
        }
        at = end;
        if head & 0x80 != 0 {
            return Ok((info, at));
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

    /// A WAV of `code` (and, for 0xFFFE, `sub` as its real format) with 4 KB of data.
    fn fmt_wav(code: u16, channels: u16, align: u16, bits: u16, sub: Option<u16>) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&code.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&16_000u32.to_le_bytes());
        fmt.extend_from_slice(&(16_000u32 * u32::from(align)).to_le_bytes());
        fmt.extend_from_slice(&align.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        if let Some(sub) = sub {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&bits.to_le_bytes());
            fmt.extend_from_slice(&[0; 4]);
            fmt.extend_from_slice(&sub.to_le_bytes());
            fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        } else if code == 0x0011 {
            fmt.extend_from_slice(&2u16.to_le_bytes());
            fmt.extend_from_slice(&505u16.to_le_bytes());
        } else if code == 0x0002 {
            fmt.extend_from_slice(&ms_extra(500));
        }
        let mut f = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        f.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        f.extend_from_slice(&fmt);
        f.extend_from_slice(b"data");
        f.extend_from_slice(&4096u32.to_le_bytes());
        f.extend(vec![0u8; 4096]);
        f
    }

    #[test]
    fn wav_block_sizes_must_be_what_the_format_makes_them() {
        // Plain, float, extensible and a-law / mu-law: channels × bits ÷ 8.
        assert_eq!(ok(&fmt_wav(0x0001, 2, 4, 16, None)), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0x0001, 2, 65_535, 16, None)), Err(BAD));
        assert_eq!(ok(&fmt_wav(0x0001, 1, 2, 12, None)), Err(BAD));
        assert_eq!(ok(&fmt_wav(0x0003, 2, 8, 32, None)), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0x0003, 2, 4, 32, None)), Err(BAD));
        assert_eq!(ok(&fmt_wav(0xFFFE, 6, 18, 24, Some(0x0001))), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0xFFFE, 6, 60_000, 24, Some(0x0001))), Err(BAD));
        assert_eq!(ok(&fmt_wav(0xFFFE, 2, 4, 16, Some(0x0011))), Err(BAD));
        assert_eq!(ok(&fmt_wav(0x0007, 1, 1, 8, None)), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0x0055, 1, 1, 0, None)), Err(BAD));
        // ADPCM: mono or stereo, 4 bits, a block that holds its headers, at most 8 KB.
        assert_eq!(ok(&fmt_wav(0x0011, 1, 512, 4, None)), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0x0011, 2, 1024, 4, None)), Ok(Kind::Wav));
        assert_eq!(ok(&fmt_wav(0x0002, 1, 256, 4, None)), Ok(Kind::Wav));
        for (code, channels, align) in [
            (0x0011, 3, 1024),
            (0x0011, 4, 1024),
            (0x0002, 8, 2048),
            (0x0011, 1, 9_000),
            (0x0011, 1, 4),
            (0x0011, 2, 13),
            (0x0002, 1, 6),
            (0x0002, 2, 60_000),
        ] {
            let f = fmt_wav(code, channels, align, 4, None);
            assert_eq!(ok(&f), Err(BAD), "{code:#06x} {channels} ch block {align}");
            // Refused before the decoder could get to it: no panic, no overflow.
            assert_eq!(crate::ambience_user::make_bed(Bytes::from(f)), Err(BAD));
        }
    }

    /// MS ADPCM's extra fmt bytes: their size, samples a block, the usual coefficients.
    fn ms_extra(spb: u16) -> Vec<u8> {
        let mut e = 32u16.to_le_bytes().to_vec();
        e.extend_from_slice(&spb.to_le_bytes());
        e.extend_from_slice(&7u16.to_le_bytes());
        for (a, c) in MS_COEFS {
            e.extend_from_slice(&a.to_le_bytes());
            e.extend_from_slice(&c.to_le_bytes());
        }
        e
    }

    /// The first 16 bytes of a fmt chunk.
    fn fmt16(code: u16, channels: u16, rate: u32, align: u16, bits: u16) -> Vec<u8> {
        let mut f = code.to_le_bytes().to_vec();
        f.extend_from_slice(&channels.to_le_bytes());
        f.extend_from_slice(&rate.to_le_bytes());
        f.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
        f.extend_from_slice(&align.to_le_bytes());
        f.extend_from_slice(&bits.to_le_bytes());
        f
    }

    /// RIFF with `fmt` as its fmt chunk, `between` (whole chunks) after it, then the sound.
    fn riff_of(fmt: &[u8], between: &[u8], data: &[u8]) -> Vec<u8> {
        let mut w = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        w.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        w.extend_from_slice(fmt);
        w.extend_from_slice(between);
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(data);
        let len = (w.len() - 8) as u32;
        w[4..8].copy_from_slice(&len.to_le_bytes());
        w
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = id.to_vec();
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(body);
        if body.len() % 2 == 1 {
            c.push(0);
        }
        c
    }

    /// 12 s of room-like 16-bit samples, `channels` interleaved.
    fn noise16(channels: usize) -> Vec<i16> {
        let n = 16_000 * 12;
        let (mut s, mut lp) = (99u32, 0f64);
        let mut out = Vec::with_capacity(n * channels);
        for i in 0..n {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            lp += 0.3 * (f64::from((s >> 16) as i16) - lp);
            let v = lp * 0.4 + 3000.0 * (i as f64 * 0.17).sin();
            for c in 0..channels {
                out.push((v * (1.0 - 0.1 * c as f64)) as i16);
            }
        }
        out
    }

    /// MS ADPCM blocks of `align` bytes for mono samples (predictor 0 throughout).
    fn ms_adpcm_mono(x: &[i16], align: usize) -> Vec<u8> {
        const ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
        let spb = (align - 7) * 2 + 2;
        let mut out = Vec::new();
        for block in x.chunks_exact(spb) {
            let mut delta = 16i32;
            let (s2, mut s1) = (i32::from(block[0]), i32::from(block[1]));
            out.push(0);
            out.extend_from_slice(&(delta as i16).to_le_bytes());
            out.extend_from_slice(&(s1 as i16).to_le_bytes());
            out.extend_from_slice(&(s2 as i16).to_le_bytes());
            let mut nibbles = Vec::with_capacity(spb - 2);
            for &v in &block[2..] {
                let pred = s1;
                let nib = ((i32::from(v) - pred) as f64 / f64::from(delta)).round().clamp(-8.0, 7.0) as i32;
                let new = (pred + nib * delta).clamp(-32_768, 32_767);
                s1 = new;
                delta = (delta * ADAPT[(nib & 0xF) as usize] / 256).max(16);
                nibbles.push((nib & 0xF) as u8);
            }
            for pair in nibbles.chunks(2) {
                out.push((pair[0] << 4) | pair.get(1).copied().unwrap_or(0));
            }
        }
        out
    }

    /// The new file is the format's standard fmt chunk and the sound, nothing else.
    fn standard(kept: &[u8], fmt_len: u32) {
        assert_eq!(&kept[12..16], b"fmt ");
        assert_eq!(le32(kept, 16), Ok(fmt_len));
        let data = 20 + fmt_len as usize;
        assert_eq!(&kept[data..data + 4], b"data");
        for hidden in [b"LIST".as_slice(), b"JUNK", b"INFO"] {
            assert!(!kept[..data + 8].windows(4).any(|w| w == hidden), "{hidden:?} kept");
        }
    }

    /// fmt chunks longer than the reader reads them, with a fmt or LIST hidden
    /// where it would then look (in the chunk's tail and in a JUNK chunk): the
    /// reader gets a new file with a standard fmt chunk, never the rest.
    #[test]
    fn wav_fmt_chunks_of_another_length_are_made_anew() {
        let pcm: Vec<u8> = noise16(2).iter().flat_map(|s| s.to_le_bytes()).collect();
        let mono: Vec<i16> = noise16(1);
        let hidden_fmt = chunk(b"fmt ", &[fmt16(0x0011, 3, 16_000, 1024, 4), vec![2, 0, 0xF9, 0x07]].concat());
        let hidden_list = [b"LIST".as_slice(), &u32::MAX.to_le_bytes(), b"INFO"].concat();
        let junk = chunk(b"JUNK", &[hidden_fmt.clone(), hidden_list.clone()].concat());
        let tail = [hidden_list.clone(), vec![0; 4]].concat();
        // WAVE_FORMAT_EXTENSIBLE in 48 bytes (stereo PCM: a plain 16-byte chunk now).
        let mut ext = fmt16(0xFFFE, 2, 16_000, 4, 16);
        ext.extend_from_slice(&22u16.to_le_bytes());
        ext.extend_from_slice(&16u16.to_le_bytes());
        ext.extend_from_slice(&3u32.to_le_bytes());
        ext.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        ext.extend_from_slice(&tail[..8]);
        // IMA ADPCM in 28 bytes.
        let ima_file = crate::adpcm::encode_wav(&mono.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>(), 16_000);
        let ima_data = &ima_file[ima_file.windows(4).position(|w| w == b"data").unwrap() + 8..];
        let ima = [fmt16(0x0011, 1, 16_000, 512, 4), vec![2, 0, 0xF9, 0x03], tail[..8].to_vec()].concat();
        // A-law with 8 extra bytes.
        let alaw_data: Vec<u8> = (0..16_000u32 * 12 * 2).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8 ^ 0x55).collect();
        let alaw = [fmt16(0x0006, 2, 16_000, 2, 8), 8u16.to_le_bytes().to_vec(), tail[..8].to_vec()].concat();
        // MS ADPCM with 40 extra bytes.
        let ms_data = ms_adpcm_mono(&mono, 256);
        let mut ms_extra40 = ms_extra(500);
        ms_extra40[..2].copy_from_slice(&40u16.to_le_bytes());
        let ms = [fmt16(0x0002, 1, 16_000, 256, 4), ms_extra40, tail[..8].to_vec()].concat();
        for (name, fmt, data, std_len) in [
            ("extensible 48", ext, pcm.clone(), 16u32),
            ("IMA 28", ima, ima_data.to_vec(), 20),
            ("a-law cbSize 8", alaw, alaw_data, 18),
            ("MS ADPCM cbSize 40", ms, ms_data, 50),
        ] {
            let f = riff_of(&fmt, &junk, &data);
            let (kept, kind) = screen(Bytes::from(f.clone())).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(kind, Kind::Wav);
            standard(&kept, std_len);
            let bed = crate::ambience_user::make_bed(Bytes::from(f)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(bed.len() > 16_000 * 9, "{name}: {}", bed.len());
        }
    }

    /// Everyday WAVs still become beds, among them six channels with a speaker
    /// mask of bit 31 alone (made anew with the usual layout) and float.
    #[test]
    fn everyday_wavs_still_pass() {
        let six = noise16(6);
        let pcm24: Vec<u8> = six.iter().flat_map(|s| { let v = i32::from(*s) << 8; [v as u8, (v >> 8) as u8, (v >> 16) as u8] }).collect();
        let mut wavex = fmt16(0xFFFE, 6, 16_000, 18, 24);
        wavex.extend_from_slice(&22u16.to_le_bytes());
        wavex.extend_from_slice(&24u16.to_le_bytes());
        wavex.extend_from_slice(&0x8000_0000u32.to_le_bytes());
        wavex.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        let f = riff_of(&wavex, &chunk(b"LIST", b"INFOISFT\x04\0\0\0test"), &pcm24);
        let (kept, _) = screen(Bytes::from(f.clone())).unwrap();
        standard(&kept, 40);
        assert_eq!(le32(&kept, 20 + 20), Ok(0x3F), "the usual 5.1 layout");
        assert!(crate::ambience_user::make_bed(Bytes::from(f)).is_ok());
        let float: Vec<u8> = noise16(1).iter().flat_map(|s| (f32::from(*s) / 32_768.0).to_le_bytes()).collect();
        let f = riff_of(&[fmt16(0x0003, 1, 16_000, 4, 32), vec![0, 0]].concat(), &[], &float);
        assert!(crate::ambience_user::make_bed(Bytes::from(f)).is_ok());
        let mono: Vec<u8> = noise16(1).iter().flat_map(|s| s.to_le_bytes()).collect();
        let ima = crate::adpcm::encode_wav(&mono, 16_000);
        assert!(crate::ambience_user::make_bed(Bytes::from(ima)).is_ok());
        let ms = riff_of(&[fmt16(0x0002, 1, 16_000, 256, 4), ms_extra(500)].concat(), &[], &ms_adpcm_mono(&noise16(1), 256));
        assert!(crate::ambience_user::make_bed(Bytes::from(ms)).is_ok());
        // MS ADPCM with coefficients of its own: refused (the new chunk carries the usual ones).
        let mut own = ms_extra(500);
        own[6..8].copy_from_slice(&300i16.to_le_bytes());
        let f = riff_of(&[fmt16(0x0002, 1, 16_000, 256, 4), own].concat(), &[], &ms_adpcm_mono(&noise16(1), 256));
        assert_eq!(ok(&f), Err(BAD));
    }

    /// A seek table sorted from the last point to the first makes the reader
    /// sort it point by point (a long time for 100,000s of points): the table
    /// never reaches it, nor does any block but STREAMINFO.
    #[test]
    fn flac_blocks_but_streaminfo_are_cut_off() {
        let points = 200_000u64;
        let table: Vec<u8> = (0..points)
            .rev()
            .flat_map(|i| [(i * 4096).to_be_bytes().as_slice(), &(i * 100).to_be_bytes(), &4096u16.to_be_bytes()].concat())
            .collect();
        let f = flac_with(3, &table);
        let (kept, kind) = screen(Bytes::from(f.clone())).unwrap();
        assert_eq!(kind, Kind::Flac);
        assert_eq!(&kept[..8], b"fLaC\x80\x00\x00\x22");
        assert_eq!(kept.len(), 8 + 34 + (FLAC.len() - frames_start(FLAC)));
        let started = std::time::Instant::now();
        let bed = crate::ambience_user::make_bed(Bytes::from(f)).unwrap();
        assert!(bed.len() > 16_000 * 8);
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    }

    /// Where the sample FLAC's frames start (after its last metadata block).
    fn frames_start(b: &[u8]) -> usize {
        let mut at = 4;
        loop {
            let len = (usize::from(b[at + 1]) << 16) | (usize::from(b[at + 2]) << 8) | usize::from(b[at + 3]);
            let last = b[at] & 0x80 != 0;
            at += 4 + len;
            if last {
                return at;
            }
        }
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
