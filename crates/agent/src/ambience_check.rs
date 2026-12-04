// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A look at an uploaded sound file before the decoder reads it
//! ([`crate::ambience_user`]). The decoder (symphonia 0.5) takes several length
//! fields of a file at their word and sets that much memory aside before it
//! reads (tags, cover pictures, MP4 sample tables, Vorbis codebooks); a failed
//! allocation ends the whole program. So a file is only handed on when:
//!
//! - it starts with the signature of a format taken here (WAV, FLAC, Ogg with
//!   Opus or FLAC in it, MP4 / M4A, MP3 or AAC frames). ID3v2 tags in front are
//!   cut off, never read;
//! - every length in its structure fits in what is left of the file: RIFF
//!   chunks, FLAC metadata blocks and the comments and pictures in them, Ogg
//!   comment headers, MP4 boxes, their entry tables and the AAC descriptors;
//! - its sample rate (4–192 kHz) and channels (1–8) are within reach.
//!
//! Ogg Vorbis and Apple Lossless are not taken: their setup data sizes the
//! decoder's tables from the file and cannot be checked short of decoding it.

use axum::body::Bytes;

use crate::ambience_user::Refused;

/// The highest sample rate taken (the decoder's work grows with it).
pub(crate) const MAX_RATE: u32 = 192_000;
pub(crate) const MIN_RATE: u32 = 4_000;
pub(crate) const MAX_CHANNELS: usize = 8;
/// ID3v2 tags cut off in front, and the zero bytes some writers leave after one.
const ID3_MAX_TAGS: usize = 4;
const ID3_PAD_MAX: usize = 4096;
const RIFF_MAX_CHUNKS: usize = 4096;
const FLAC_MAX_BLOCKS: usize = 4096;
const OGG_MAX_STREAMS: usize = 16;
const MP4_MAX_BOXES: usize = 200_000;
const MP4_MAX_DEPTH: usize = 16;

/// The container found, as an extension for the decoder's probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Wav,
    Flac,
    Ogg,
    Mp4,
    Mp3,
    Adts,
}

impl Kind {
    pub(crate) fn ext(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Mp4 => "m4a",
            Self::Mp3 => "mp3",
            Self::Adts => "aac",
        }
    }
}

const BAD: Refused = Refused::BadFile;

fn be16(b: &[u8], at: usize) -> Result<u16, Refused> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or(BAD)
}
fn be32(b: &[u8], at: usize) -> Result<u32, Refused> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or(BAD)
}
fn be64(b: &[u8], at: usize) -> Result<u64, Refused> {
    b.get(at..at + 8).map(|s| u64::from_be_bytes(s.try_into().unwrap_or([0; 8]))).ok_or(BAD)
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

/// The file without the ID3v2 tags in front, and what it is; BadFile for
/// anything else or anything out of bounds.
pub(crate) fn screen(file: Bytes) -> Result<(Bytes, Kind), Refused> {
    let file = strip_id3(file)?;
    let b = &file[..];
    let kind = if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        riff(b)?;
        Kind::Wav
    } else if b.starts_with(b"fLaC") {
        flac(b)?;
        Kind::Flac
    } else if b.starts_with(b"OggS") {
        ogg(b)?;
        Kind::Ogg
    } else if b.len() >= 8 && &b[4..8] == b"ftyp" {
        mp4(b)?;
        Kind::Mp4
    } else if b.len() >= 4 && b[0] == 0xFF && b[1] & 0xF6 == 0xF0 {
        // ADTS: sync 0xFFF and layer 00.
        Kind::Adts
    } else if b.len() >= 4 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0 && b[1] & 0x06 != 0 {
        Kind::Mp3
    } else {
        return Err(BAD);
    };
    Ok((file, kind))
}

/// Cuts ID3v2 tags (and the zero padding after them) off the front.
fn strip_id3(mut file: Bytes) -> Result<Bytes, Refused> {
    for _ in 0..ID3_MAX_TAGS {
        if !file.starts_with(b"ID3") {
            break;
        }
        let h = file.get(..10).ok_or(BAD)?;
        if h[6..10].iter().any(|v| v & 0x80 != 0) {
            return Err(BAD);
        }
        let size = h[6..10].iter().fold(0u64, |a, v| (a << 7) | u64::from(*v));
        let footer = if h[5] & 0x10 != 0 { 10 } else { 0 };
        let end = take(&file, 10, size + footer)?;
        let mut rest = file.slice(end..);
        let pad = rest.iter().take(ID3_PAD_MAX).take_while(|v| **v == 0).count();
        rest = rest.slice(pad..);
        file = rest;
    }
    Ok(file)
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

// ---------------------------------------------------------------- FLAC and comments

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

// ---------------------------------------------------------------- Ogg

enum Stream {
    Opus,
    /// Header packets still to look at (0: until the one marked last).
    Flac(u32),
    Done,
}

struct Logical {
    serial: u32,
    packets: u32,
    packet: Vec<u8>,
    stream: Option<Stream>,
}

/// One whole packet of a stream: its first says what it is, the next ones
/// (comments, FLAC metadata) are checked.
fn ogg_packet(s: &mut Logical, p: &[u8]) -> Result<(), Refused> {
    let n = s.packets;
    s.packets += 1;
    match (&mut s.stream, n) {
        (None, 0) => {
            if p.starts_with(b"OpusHead") {
                // Mono or stereo, one stream (channel mapping 0).
                let ch = usize::from(*p.get(9).ok_or(BAD)?);
                if !(1..=2).contains(&ch) || *p.get(18).ok_or(BAD)? != 0 {
                    return Err(BAD);
                }
                s.stream = Some(Stream::Opus);
            } else if p.len() >= 13 && p[0] == 0x7F && &p[1..5] == b"FLAC" && &p[9..13] == b"fLaC" {
                let headers = u32::from(be16(p, 7)?);
                let body = p.get(13..).ok_or(BAD)?;
                let len = (u64::from(*body.get(1).ok_or(BAD)?) << 16) | u64::from(be16(body, 2)?);
                let end = take(body, 4, len)?;
                if body[0] & 0x7F != 0 {
                    return Err(BAD);
                }
                flac_block(0, &body[4..end])?;
                s.stream = Some(if body[0] & 0x80 != 0 { Stream::Done } else { Stream::Flac(headers) });
            } else {
                // Vorbis, Speex, video…: not taken.
                return Err(BAD);
            }
        }
        (Some(Stream::Opus), 1) => {
            if !p.starts_with(b"OpusTags") {
                return Err(BAD);
            }
            vorbis_comment(&p[8..])?;
            s.stream = Some(Stream::Done);
        }
        (Some(Stream::Flac(left)), _) => {
            let head = *p.first().ok_or(BAD)?;
            let len = (u64::from(*p.get(1).ok_or(BAD)?) << 16) | u64::from(be16(p, 2)?);
            let end = take(p, 4, len)?;
            flac_block(head & 0x7F, &p[4..end])?;
            let last = head & 0x80 != 0 || *left == 1;
            if last {
                s.stream = Some(Stream::Done);
            } else if *left > 1 {
                *left -= 1;
            }
        }
        _ => {}
    }
    Ok(())
}

fn ogg(b: &[u8]) -> Result<(), Refused> {
    let mut streams: Vec<Logical> = Vec::new();
    let mut at = 0usize;
    while at + 27 <= b.len() {
        if &b[at..at + 4] != b"OggS" || b[at + 4] != 0 {
            return Err(BAD);
        }
        let bos = b[at + 5] & 0x02 != 0;
        let serial = le32(b, at + 14)?;
        let nsegs = usize::from(b[at + 26]);
        let table = b.get(at + 27..at + 27 + nsegs).ok_or(BAD)?;
        let body = at + 27 + nsegs;
        let size: usize = table.iter().map(|v| usize::from(*v)).sum();
        // A last page cut short is left to the decoder.
        let Some(page) = b.get(body..body + size) else { break };
        if bos && !streams.iter().any(|s| s.serial == serial) {
            if streams.len() >= OGG_MAX_STREAMS {
                return Err(BAD);
            }
            streams.push(Logical { serial, packets: 0, packet: Vec::new(), stream: None });
        }
        if let Some(s) = streams.iter_mut().find(|s| s.serial == serial) {
            if !matches!(s.stream, Some(Stream::Done)) {
                let mut p = 0usize;
                for lace in table {
                    let lace = usize::from(*lace);
                    s.packet.extend_from_slice(&page[p..p + lace]);
                    p += lace;
                    if lace < 255 {
                        let packet = std::mem::take(&mut s.packet);
                        ogg_packet(s, &packet)?;
                        if matches!(s.stream, Some(Stream::Done)) {
                            break;
                        }
                    }
                }
            }
        }
        at = body + size;
    }
    if streams.is_empty() || streams.iter().any(|s| s.stream.is_none()) {
        return Err(BAD);
    }
    Ok(())
}

// ---------------------------------------------------------------- MP4

/// Boxes whose children are boxes (after `skip` bytes of their own).
fn mp4_container(kind: &[u8]) -> Option<usize> {
    match kind {
        b"moov" | b"trak" | b"edts" | b"mdia" | b"minf" | b"dinf" | b"stbl" | b"udta" | b"mvex" | b"moof" | b"traf"
        | b"mfra" | b"sinf" | b"schi" | b"wave" => Some(0),
        _ => None,
    }
}

/// An entry table: `count` entries of `each` bytes from `from` in the body.
fn table(body: &[u8], count_at: usize, from: usize, each: u64) -> Result<(), Refused> {
    let count = u64::from(be32(body, count_at)?);
    take(body, from, count.checked_mul(each).ok_or(BAD)?)?;
    Ok(())
}

/// ES descriptors: each length within the one around it.
fn esds_descriptors(b: &[u8], depth: usize) -> Result<(), Refused> {
    if depth > 8 {
        return Err(BAD);
    }
    let mut at = 0usize;
    while at < b.len() {
        let tag = b[at];
        let mut len = 0u64;
        let mut i = at + 1;
        for n in 0..4 {
            let v = *b.get(i).ok_or(BAD)?;
            i += 1;
            len = (len << 7) | u64::from(v & 0x7F);
            if v & 0x80 == 0 {
                break;
            }
            if n == 3 {
                return Err(BAD);
            }
        }
        let end = take(b, i, len)?;
        let inner = &b[i..end];
        match tag {
            // ES_Descriptor: ES id, flags and what they say come before the ones inside.
            0x03 => {
                let flags = *inner.get(2).ok_or(BAD)?;
                let mut p = 3usize;
                if flags & 0x80 != 0 {
                    p += 2;
                }
                if flags & 0x40 != 0 {
                    p += 1 + usize::from(*inner.get(p).ok_or(BAD)?);
                }
                if flags & 0x20 != 0 {
                    p += 2;
                }
                esds_descriptors(inner.get(p..).ok_or(BAD)?, depth + 1)?;
            }
            // DecoderConfigDescriptor: 13 bytes, then DecoderSpecificInfo.
            0x04 => esds_descriptors(inner.get(13..).ok_or(BAD)?, depth + 1)?,
            _ => {}
        }
        at = end;
    }
    Ok(())
}

/// An audio sample entry (`mp4a` …): its fields, then its own boxes.
fn mp4_sample_entry(kind: &[u8], body: &[u8], depth: usize, boxes: &mut usize) -> Result<(), Refused> {
    if kind == b"alac" {
        return Err(BAD);
    }
    if body.len() < 28 {
        return Ok(());
    }
    let version = be16(body, 8)?;
    let channels = usize::from(be16(body, 16)?);
    let rate = be32(body, 24)? >> 16;
    let skip = match version {
        0 => 28,
        1 => 44,
        2 => 64,
        _ => return Err(BAD),
    };
    if version < 2 && (!channels_ok(channels) || (rate != 0 && !rate_ok(rate))) {
        return Err(BAD);
    }
    mp4_boxes(body.get(skip..).ok_or(BAD)?, depth + 1, boxes)
}

fn mp4_box(kind: &[u8], body: &[u8], depth: usize, boxes: &mut usize) -> Result<(), Refused> {
    let v1 = body.first().is_some_and(|v| *v == 1);
    match kind {
        b"stts" | b"ctts" => table(body, 4, 8, 8),
        b"stsc" => table(body, 4, 8, 12),
        b"stco" | b"stss" => table(body, 4, 8, 4),
        b"co64" => table(body, 4, 8, 8),
        b"elst" => table(body, 4, 8, if v1 { 20 } else { 12 }),
        b"stsz" => {
            if be32(body, 4)? == 0 {
                table(body, 8, 12, 4)
            } else {
                be32(body, 8).map(|_| ())
            }
        }
        b"stz2" => {
            let bits = u64::from(*body.get(7).ok_or(BAD)?);
            let count = u64::from(be32(body, 8)?);
            take(body, 12, count.checked_mul(bits).ok_or(BAD)?.div_ceil(8))?;
            Ok(())
        }
        b"sidx" => {
            let at = if v1 { 30 } else { 22 };
            let count = u64::from(be16(body, at)?);
            take(body, at + 2, count * 12)?;
            Ok(())
        }
        b"trun" => {
            let flags = be32(body, 0)? & 0x00FF_FFFF;
            let mut from = 8usize;
            if flags & 0x1 != 0 {
                from += 4;
            }
            if flags & 0x4 != 0 {
                from += 4;
            }
            let each = 4 * u64::from((flags & 0xF00).count_ones());
            table(body, 4, from, each)
        }
        b"dref" => {
            table(body, 4, 8, 8)?;
            mp4_boxes(body.get(8..).ok_or(BAD)?, depth + 1, boxes)
        }
        b"stsd" => {
            table(body, 4, 8, 8)?;
            let entries = body.get(8..).ok_or(BAD)?;
            let mut at = 0usize;
            while at + 8 <= entries.len() {
                let (k, b, end) = mp4_header(entries, at)?;
                mp4_sample_entry(k, b, depth + 1, boxes)?;
                at = end;
            }
            Ok(())
        }
        b"esds" => esds_descriptors(body.get(4..).ok_or(BAD)?, 0),
        b"meta" => {
            // A full box in MP4, a plain one in QuickTime.
            let skip = if body.get(..4) == Some(&[0, 0, 0, 0]) { 4 } else { 0 };
            mp4_boxes(&body[skip..], depth + 1, boxes)
        }
        // Tag items, each holding its own boxes (`data`, `mean`, `name`).
        b"ilst" => {
            let mut at = 0usize;
            while at + 8 <= body.len() {
                let (_, item, end) = mp4_header(body, at)?;
                mp4_boxes(item, depth + 2, boxes)?;
                at = end;
            }
            Ok(())
        }
        b"data" | b"mean" | b"name" => {
            if body.len() < if kind == b"data" { 8 } else { 4 } {
                return Err(BAD);
            }
            Ok(())
        }
        _ => match mp4_container(kind) {
            Some(skip) => mp4_boxes(body.get(skip..).ok_or(BAD)?, depth + 1, boxes),
            None => Ok(()),
        },
    }
}

/// The box at `at`: its type, body and end.
fn mp4_header(b: &[u8], at: usize) -> Result<(&[u8], &[u8], usize), Refused> {
    let size = u64::from(be32(b, at)?);
    let kind = b.get(at + 4..at + 8).ok_or(BAD)?;
    let (head, size) = match size {
        0 => (8u64, (b.len() - at) as u64),
        1 => (16, be64(b, at + 8)?),
        n => (8, n),
    };
    if size < head {
        return Err(BAD);
    }
    let end = take(b, at, size)?;
    Ok((kind, &b[at + head as usize..end], end))
}

fn mp4_boxes(b: &[u8], depth: usize, boxes: &mut usize) -> Result<(), Refused> {
    if depth > MP4_MAX_DEPTH {
        return Err(BAD);
    }
    let mut at = 0usize;
    while at + 8 <= b.len() {
        *boxes += 1;
        if *boxes > MP4_MAX_BOXES {
            return Err(BAD);
        }
        let (kind, body, end) = mp4_header(b, at)?;
        if kind != b"mdat" && kind != b"free" && kind != b"skip" {
            mp4_box(kind, body, depth, boxes)?;
        }
        at = end;
    }
    Ok(())
}

fn mp4(b: &[u8]) -> Result<(), Refused> {
    let mut boxes = 0usize;
    mp4_boxes(b, 0, &mut boxes)
}

#[cfg(test)]
mod tests {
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
    fn the_formats_taken_pass_and_vorbis_does_not() {
        assert_eq!(ok(MP3), Ok(Kind::Mp3));
        assert_eq!(ok(M4A), Ok(Kind::Mp4));
        assert_eq!(ok(OPUS), Ok(Kind::Ogg));
        assert_eq!(ok(FLAC), Ok(Kind::Flac));
        assert_eq!(ok(&wav(48_000, 2)), Ok(Kind::Wav));
        assert_eq!(ok(VORBIS), Err(BAD));
        assert_eq!(ok(b""), Err(BAD));
        assert_eq!(ok(b"hello"), Err(BAD));
    }

    fn id3(size: u32, frame_len: u32) -> Vec<u8> {
        let mut t = b"ID3\x03\x00\x00".to_vec();
        t.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7F) as u8));
        t.extend_from_slice(b"TIT2");
        t.extend_from_slice(&frame_len.to_be_bytes());
        t.extend_from_slice(&[0, 0, 3]);
        t.resize(10 + size as usize, 0);
        t
    }

    #[test]
    fn id3_tags_in_front_are_cut_off_never_read() {
        // A frame that says it is 4 GB: never parsed, the tag is cut off whole.
        let mut f = id3(64, u32::MAX);
        f.extend_from_slice(MP3);
        let (rest, kind) = screen(Bytes::from(f)).unwrap();
        assert_eq!((kind, &rest[..]), (Kind::Mp3, MP3));
        // A tag longer than the file, or something before the sound: refused.
        let mut long = id3(64, 1);
        long[6..10].copy_from_slice(&[0x7F, 0x7F, 0x7F, 0x7F]);
        assert_eq!(ok(&long), Err(BAD));
        let mut junk = vec![1u8; 100];
        junk.extend(id3(64, u32::MAX));
        junk.extend_from_slice(MP3);
        assert_eq!(ok(&junk), Err(BAD));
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

    /// FLAC with one more block after STREAMINFO.
    fn flac_with(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut f = FLAC[..4].to_vec();
        let si_len = (usize::from(FLAC[5]) << 16) | (usize::from(FLAC[6]) << 8) | usize::from(FLAC[7]);
        f.push(0);
        f.extend_from_slice(&FLAC[5..8 + si_len]);
        f.push(0x80 | kind);
        f.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        f.extend_from_slice(body);
        f
    }

    fn comment(entries: &[&[u8]], claimed: Option<u32>) -> Vec<u8> {
        let mut c = 3u32.to_le_bytes().to_vec();
        c.extend_from_slice(b"abc");
        c.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in entries {
            c.extend_from_slice(&claimed.unwrap_or(e.len() as u32).to_le_bytes());
            c.extend_from_slice(e);
        }
        c
    }

    fn picture(mime_len: u32) -> Vec<u8> {
        let mut p = 3u32.to_be_bytes().to_vec();
        p.extend_from_slice(&mime_len.to_be_bytes());
        p.extend_from_slice(b"image/png");
        p
    }

    #[test]
    fn flac_comments_and_pictures_must_fit() {
        assert_eq!(ok(&flac_with(4, &comment(&[b"TITLE=rain"], None))), Ok(Kind::Flac));
        assert_eq!(ok(&flac_with(4, &comment(&[b"TITLE=rain"], Some(u32::MAX)))), Err(BAD));
        assert_eq!(ok(&flac_with(6, &picture(0xFFFF_FFF0))), Err(BAD));
        // A picture inside a comment (base64), as Ogg files carry it.
        use base64::Engine as _;
        let pic = base64::engine::general_purpose::STANDARD.encode(picture(0xFFFF_FFF0));
        let entry = format!("METADATA_BLOCK_PICTURE={pic}");
        assert_eq!(ok(&flac_with(4, &comment(&[entry.as_bytes()], None))), Err(BAD));
        // A block longer than the file.
        let mut f = flac_with(4, &comment(&[b"A=b"], None));
        let at = f.len() - comment(&[b"A=b"], None).len() - 3;
        f[at..at + 3].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
        assert_eq!(ok(&f), Err(BAD));
    }

    /// An Ogg page of one stream (checksum left at zero: never reaches the decoder).
    fn page(serial: u32, bos: bool, packet: &[u8]) -> Vec<u8> {
        let mut p = b"OggS\0".to_vec();
        p.push(if bos { 2 } else { 0 });
        p.extend_from_slice(&[0; 8]);
        p.extend_from_slice(&serial.to_le_bytes());
        p.extend_from_slice(&[0; 8]);
        let mut lacing: Vec<u8> = vec![255; packet.len() / 255];
        lacing.push((packet.len() % 255) as u8);
        p.push(lacing.len() as u8);
        p.extend_from_slice(&lacing);
        p.extend_from_slice(packet);
        p
    }

    fn opus_head(channels: u8, family: u8) -> Vec<u8> {
        let mut h = b"OpusHead\x01".to_vec();
        h.push(channels);
        h.extend_from_slice(&[0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0]);
        h.push(family);
        h
    }

    #[test]
    fn ogg_opus_comments_must_fit_and_only_opus_or_flac_is_taken() {
        let tags = |claimed| [b"OpusTags".as_slice(), &comment(&[b"TITLE=x"], claimed)].concat();
        let good = [page(7, true, &opus_head(2, 0)), page(7, false, &tags(None))].concat();
        assert_eq!(ok(&good), Ok(Kind::Ogg));
        let bad = [page(7, true, &opus_head(2, 0)), page(7, false, &tags(Some(0xFFFF_FFF0)))].concat();
        assert_eq!(ok(&bad), Err(BAD));
        // Several Opus streams in one (surround), or more than two channels.
        assert_eq!(ok(&[page(7, true, &opus_head(6, 1)), page(7, false, &tags(None))].concat()), Err(BAD));
        // A stream of another kind next to the Opus one.
        let speex = [page(7, true, &opus_head(1, 0)), page(9, true, b"Speex   "), page(7, false, &tags(None))].concat();
        assert_eq!(ok(&speex), Err(BAD));
        // A comment header longer than one lace (255 bytes) is put together first.
        let long_entry = [b"TITLE=".as_slice(), &[b'x'; 600]].concat();
        let long = [b"OpusTags".as_slice(), &comment(&[&long_entry], None)].concat();
        assert_eq!(ok(&[page(7, true, &opus_head(1, 0)), page(7, false, &long)].concat()), Ok(Kind::Ogg));
        let long_bad = [b"OpusTags".as_slice(), &comment(&[&long_entry], Some(10_000))].concat();
        assert_eq!(ok(&[page(7, true, &opus_head(1, 0)), page(7, false, &long_bad)].concat()), Err(BAD));
    }

    /// The fixture M4A with one box's 32-bit field at `field` (from the type) set to `v`.
    fn m4a_with(kind: &[u8; 4], field: usize, v: u32) -> Vec<u8> {
        let mut f = M4A.to_vec();
        let at = f.windows(4).position(|w| w == kind).unwrap_or_else(|| panic!("{kind:?}"));
        f[at + 4 + field..at + 8 + field].copy_from_slice(&v.to_be_bytes());
        f
    }

    #[test]
    fn mp4_tables_descriptors_and_boxes_must_fit() {
        // stsz: sample_size 0 (field 4), sample_count (field 8).
        assert_eq!(ok(&m4a_with(b"stsz", 8, 0x7FFF_FFFF)), Err(BAD));
        assert_eq!(ok(&m4a_with(b"stco", 4, 0x7FFF_FFFF)), Err(BAD));
        assert_eq!(ok(&m4a_with(b"stts", 4, 0x2000_0000)), Err(BAD));
        assert_eq!(ok(&m4a_with(b"stsc", 4, 0x1000_0000)), Err(BAD));
        // A box longer than the one around it.
        let mut f = M4A.to_vec();
        let at = f.windows(4).position(|w| w == b"stbl").unwrap() - 4;
        f[at..at + 4].copy_from_slice(&0x7FFF_FFF0u32.to_be_bytes());
        assert_eq!(ok(&f), Err(BAD));
        // An AAC descriptor that says it is far longer than its box.
        let mut f = M4A.to_vec();
        let at = f.windows(4).position(|w| w == b"esds").unwrap() + 8;
        assert_eq!(f[at], 0x03);
        f[at + 1..at + 5].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0x7F]);
        assert_eq!(ok(&f), Err(BAD));
        // A sample rate or channel count out of reach in the sample entry.
        let at = M4A.windows(4).position(|w| w == b"mp4a").unwrap() + 4;
        let mut f = M4A.to_vec();
        f[at + 24..at + 28].copy_from_slice(&(2_000u32 << 16).to_be_bytes());
        assert_eq!(ok(&f), Err(BAD));
        let mut f = M4A.to_vec();
        f[at + 16..at + 18].copy_from_slice(&64u16.to_be_bytes());
        assert_eq!(ok(&f), Err(BAD));
    }
}
