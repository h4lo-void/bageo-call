// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! FLAC for call recordings: lossless, so a recording sounds exactly like the
//! 16-bit PCM it was made from, at about half the size or less (the silence on
//! each side of a call takes almost nothing). Browsers play it (Chrome,
//! Firefox, Safari on macOS and iOS 11+, Android WebView) and seek in it with
//! the seek table written here.
//!
//! [`Writer`] encodes 16-bit mono a block at a time (fixed predictors and
//! partitioned Rice codes, like `flac -2`) and keeps nothing but the current
//! block. [`Reader`] decodes what [`Writer`] writes (constant, verbatim and fixed
//! subframes), for the download as WAV and the post-call transcription.

use std::io::{self, Read, Seek, SeekFrom, Write};

use anyhow::{bail, ensure, Context, Result};

/// Samples a frame (256 ms at 16 kHz).
const BLOCK: usize = 4096;
/// A seek point about every this many seconds.
const SEEK_EVERY_SECS: u64 = 10;
const STREAMINFO_LEN: usize = 34;
const SEEKPOINT_LEN: usize = 18;

/// Is `head` the start of a FLAC file?
pub fn is_flac(head: &[u8]) -> bool {
    head.starts_with(b"fLaC")
}

/// Encodes 16-bit mono PCM to a FLAC file written to `out` as it goes.
pub struct Writer<W: Write + Seek> {
    out: W,
    sample_rate: u32,
    block: Vec<i32>,
    frames: u64,
    samples: u64,
    /// File offset of STREAMINFO's body, of the seek table's first point and
    /// of the first frame.
    info_at: u64,
    table_at: u64,
    audio_at: u64,
    /// Seek points there is room for, one every `frames_per_point` frames.
    table_room: usize,
    frames_per_point: u64,
    points: Vec<(u64, u64, u16)>,
    /// Frame bytes written so far, smallest and largest frame.
    written: u64,
    min_frame: u32,
    max_frame: u32,
    bits: BitWriter,
    residual: Vec<i32>,
    odd: Option<u8>,
}

impl<W: Write + Seek> Writer<W> {
    /// `expected_samples` sizes the seek table; more or fewer may follow.
    pub fn new(mut out: W, sample_rate: u32, expected_samples: u64) -> io::Result<Self> {
        if sample_rate == 0 || sample_rate > 655_350 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "FLAC sample rate out of range"));
        }
        let frames = expected_samples.div_ceil(BLOCK as u64);
        let frames_per_point = (u64::from(sample_rate) * SEEK_EVERY_SECS / BLOCK as u64).max(1);
        let table_room = frames.div_ceil(frames_per_point) as usize;
        let start = out.stream_position()?;
        out.write_all(b"fLaC")?;
        out.write_all(&block_header(table_room == 0, 0, STREAMINFO_LEN))?;
        let info_at = start + 8;
        out.write_all(&[0u8; STREAMINFO_LEN])?;
        let mut table_at = info_at + STREAMINFO_LEN as u64;
        if table_room > 0 {
            out.write_all(&block_header(true, 3, table_room * SEEKPOINT_LEN))?;
            table_at += 4;
            let mut table = Vec::with_capacity(table_room * SEEKPOINT_LEN);
            for _ in 0..table_room {
                table.extend_from_slice(&placeholder_point());
            }
            out.write_all(&table)?;
        }
        let audio_at = table_at + (table_room * SEEKPOINT_LEN) as u64;
        let mut w = Self {
            out,
            sample_rate,
            block: Vec::with_capacity(BLOCK),
            frames: 0,
            samples: 0,
            info_at,
            table_at,
            audio_at,
            table_room,
            frames_per_point,
            points: Vec::with_capacity(table_room),
            written: 0,
            min_frame: u32::MAX,
            max_frame: 0,
            bits: BitWriter::default(),
            residual: Vec::with_capacity(BLOCK),
            odd: None,
        };
        w.write_info()?;
        Ok(w)
    }

    /// Append s16le samples (a byte split over two calls is joined).
    pub fn push_s16le(&mut self, mut pcm: &[u8]) -> io::Result<()> {
        if let Some(lo) = self.odd.take() {
            let Some((&hi, rest)) = pcm.split_first() else {
                self.odd = Some(lo);
                return Ok(());
            };
            self.push_sample(i16::from_le_bytes([lo, hi]))?;
            pcm = rest;
        }
        let mut it = pcm.chunks_exact(2);
        for c in &mut it {
            self.push_sample(i16::from_le_bytes([c[0], c[1]]))?;
        }
        if let [lo] = it.remainder() {
            self.odd = Some(*lo);
        }
        Ok(())
    }

    fn push_sample(&mut self, s: i16) -> io::Result<()> {
        self.block.push(i32::from(s));
        if self.block.len() == BLOCK {
            self.flush_block()?;
        }
        Ok(())
    }

    fn flush_block(&mut self) -> io::Result<()> {
        if self.block.is_empty() {
            return Ok(());
        }
        let block = std::mem::take(&mut self.block);
        encode_frame(&mut self.bits, &mut self.residual, &block, self.frames, self.sample_rate);
        let bytes = self.bits.bytes();
        if self.frames.is_multiple_of(self.frames_per_point) && self.points.len() < self.table_room {
            self.points.push((self.samples, self.written, block.len() as u16));
        }
        self.out.write_all(bytes)?;
        let len = bytes.len() as u32;
        self.min_frame = self.min_frame.min(len);
        self.max_frame = self.max_frame.max(len);
        self.written += u64::from(len);
        self.frames += 1;
        self.samples += block.len() as u64;
        self.block = block;
        self.block.clear();
        Ok(())
    }

    /// STREAMINFO as things stand (rewritten by [`Writer::finish`]).
    fn write_info(&mut self) -> io::Result<()> {
        let mut info = [0u8; STREAMINFO_LEN];
        info[0..2].copy_from_slice(&(BLOCK as u16).to_be_bytes());
        info[2..4].copy_from_slice(&(BLOCK as u16).to_be_bytes());
        let (min_f, max_f) = if self.frames == 0 { (0, 0) } else { (self.min_frame, self.max_frame) };
        info[4..7].copy_from_slice(&min_f.to_be_bytes()[1..]);
        info[7..10].copy_from_slice(&max_f.to_be_bytes()[1..]);
        let packed = (u64::from(self.sample_rate) << 44) | (15u64 << 36) | (self.samples & 0xF_FFFF_FFFF);
        info[10..18].copy_from_slice(&packed.to_be_bytes());
        let here = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(self.info_at))?;
        self.out.write_all(&info)?;
        self.out.seek(SeekFrom::Start(here))?;
        Ok(())
    }

    /// Samples taken so far.
    pub fn samples(&self) -> u64 {
        self.samples + self.block.len() as u64
    }

    /// Encode what is left, fill in STREAMINFO and the seek table.
    pub fn finish(mut self) -> io::Result<W> {
        self.flush_block()?;
        let end = self.out.stream_position()?;
        self.write_info()?;
        if self.table_room > 0 {
            let mut table = Vec::with_capacity(self.table_room * SEEKPOINT_LEN);
            for &(sample, offset, n) in &self.points {
                table.extend_from_slice(&sample.to_be_bytes());
                table.extend_from_slice(&offset.to_be_bytes());
                table.extend_from_slice(&n.to_be_bytes());
            }
            for _ in self.points.len()..self.table_room {
                table.extend_from_slice(&placeholder_point());
            }
            self.out.seek(SeekFrom::Start(self.table_at))?;
            self.out.write_all(&table)?;
        }
        self.out.seek(SeekFrom::Start(end))?;
        debug_assert_eq!(end, self.audio_at + self.written);
        self.out.flush()?;
        Ok(self.out)
    }
}

fn block_header(last: bool, kind: u8, len: usize) -> [u8; 4] {
    let l = (len as u32).to_be_bytes();
    [(u8::from(last) << 7) | kind, l[1], l[2], l[3]]
}

fn placeholder_point() -> [u8; SEEKPOINT_LEN] {
    let mut p = [0u8; SEEKPOINT_LEN];
    p[..8].copy_from_slice(&u64::MAX.to_be_bytes());
    p
}

/// The frame header's sample-rate code, and the rate written after the header when it needs one.
fn sample_rate_code(sr: u32) -> (u64, Option<(u64, u32)>) {
    match sr {
        88_200 => (1, None),
        176_400 => (2, None),
        192_000 => (3, None),
        8_000 => (4, None),
        16_000 => (5, None),
        22_050 => (6, None),
        24_000 => (7, None),
        32_000 => (8, None),
        44_100 => (9, None),
        48_000 => (10, None),
        96_000 => (11, None),
        _ if sr.is_multiple_of(1000) && sr / 1000 <= 255 => (12, Some((u64::from(sr / 1000), 8))),
        _ if sr <= 65_535 => (13, Some((u64::from(sr), 16))),
        _ if sr.is_multiple_of(10) && sr / 10 <= 65_535 => (14, Some((u64::from(sr / 10), 16))),
        _ => (0, None),
    }
}

/// One frame of `samples` (at most [`BLOCK`]) into `bw`.
fn encode_frame(bw: &mut BitWriter, residual: &mut Vec<i32>, samples: &[i32], frame_no: u64, sr: u32) {
    let n = samples.len();
    bw.clear();
    bw.put(0b11_1111_1111_1110, 14);
    bw.put(0, 2); // reserved, fixed block size
    let bs_extra = if n == BLOCK {
        bw.put(12, 4);
        None
    } else if n <= 256 {
        bw.put(6, 4);
        Some(((n - 1) as u64, 8))
    } else {
        bw.put(7, 4);
        Some(((n - 1) as u64, 16))
    };
    let (sr_code, sr_extra) = sample_rate_code(sr);
    bw.put(sr_code, 4);
    bw.put(0, 4); // mono
    bw.put(0b100, 3); // 16 bits a sample
    bw.put(0, 1);
    put_coded_number(bw, frame_no);
    if let Some((v, b)) = bs_extra {
        bw.put(v, b);
    }
    if let Some((v, b)) = sr_extra {
        bw.put(v, b);
    }
    let crc = crc8(bw.bytes());
    bw.put(u64::from(crc), 8);
    encode_subframe(bw, residual, samples);
    bw.align();
    let crc = crc16(bw.bytes());
    bw.put(u64::from(crc), 16);
}

/// The frame number as FLAC writes it (UTF-8 style, up to 36 bits).
fn put_coded_number(bw: &mut BitWriter, v: u64) {
    if v < 0x80 {
        bw.put(v, 8);
        return;
    }
    let (len, first_bits) = match v {
        _ if v < 0x800 => (2, 5),
        _ if v < 0x1_0000 => (3, 4),
        _ if v < 0x20_0000 => (4, 3),
        _ if v < 0x400_0000 => (5, 2),
        _ if v < 0x8000_0000 => (6, 1),
        _ => (7, 0),
    };
    let lead = (0xFF00u64 >> len) & 0xFF;
    bw.put(lead | (v >> (6 * (len - 1))) & ((1 << first_bits) - 1), 8);
    for i in (0..len - 1).rev() {
        bw.put(0x80 | ((v >> (6 * i)) & 0x3F), 8);
    }
}

fn encode_subframe(bw: &mut BitWriter, residual: &mut Vec<i32>, x: &[i32]) {
    let n = x.len();
    if x.iter().all(|&s| s == x[0]) {
        bw.put(0, 8); // CONSTANT
        bw.put((x[0] as u32 & 0xFFFF) as u64, 16);
        return;
    }
    let order = best_fixed_order(x);
    residual.clear();
    match order {
        0 => residual.extend_from_slice(x),
        1 => residual.extend(x.windows(2).map(|w| w[1] - w[0])),
        2 => residual.extend(x.windows(3).map(|w| w[2] - 2 * w[1] + w[0])),
        3 => residual.extend(x.windows(4).map(|w| w[3] - 3 * w[2] + 3 * w[1] - w[0])),
        _ => residual.extend(x.windows(5).map(|w| w[4] - 4 * w[3] + 6 * w[2] - 4 * w[1] + w[0])),
    }
    let plan = rice_plan(residual, n, order);
    let fixed_bits = 8 + 16 * order as u64 + plan.bits;
    if fixed_bits >= 8 + 16 * n as u64 {
        bw.put(0b0000_0010, 8); // VERBATIM
        for &s in x {
            bw.put((s as u32 & 0xFFFF) as u64, 16);
        }
        return;
    }
    bw.put(((0b00_1000 | order) << 1) as u64, 8);
    for &s in &x[..order] {
        bw.put((s as u32 & 0xFFFF) as u64, 16);
    }
    let wide = plan.params.iter().any(|&k| k > 14);
    bw.put(u64::from(wide), 2);
    bw.put(u64::from(plan.order), 4);
    let per = n >> plan.order;
    let mut at = 0usize;
    for (j, &k) in plan.params.iter().enumerate() {
        let count = if j == 0 { per - order } else { per };
        bw.put(u64::from(k), if wide { 5 } else { 4 });
        for &r in &residual[at..at + count] {
            bw.put_rice(fold(r), k);
        }
        at += count;
    }
}

/// The fixed predictor (order 0–4) with the smallest residual (libFLAC's rule).
fn best_fixed_order(x: &[i32]) -> usize {
    let n = x.len();
    if n <= 4 {
        return 0;
    }
    let mut sums = [0u64; 5];
    let (mut a, mut b, mut c, mut d) = (x[3], x[3] - x[2], x[3] - 2 * x[2] + x[1], x[3] - 3 * x[2] + 3 * x[1] - x[0]);
    for &s in &x[4..] {
        let e0 = s;
        let e1 = e0 - a;
        let e2 = e1 - b;
        let e3 = e2 - c;
        let e4 = e3 - d;
        sums[0] += u64::from(e0.unsigned_abs());
        sums[1] += u64::from(e1.unsigned_abs());
        sums[2] += u64::from(e2.unsigned_abs());
        sums[3] += u64::from(e3.unsigned_abs());
        sums[4] += u64::from(e4.unsigned_abs());
        (a, b, c, d) = (e0, e1, e2, e3);
    }
    (0..5).min_by_key(|&o| sums[o]).unwrap_or(0)
}

fn fold(r: i32) -> u32 {
    ((r << 1) ^ (r >> 31)) as u32
}

fn unfold(u: u32) -> i32 {
    ((u >> 1) as i32) ^ -((u & 1) as i32)
}

struct RicePlan {
    order: u32,
    params: Vec<u32>,
    bits: u64,
}

/// Partition order and Rice parameters for `residual` (a block of `n` samples
/// after an order-`pred` predictor) with the fewest estimated bits.
fn rice_plan(residual: &[i32], n: usize, pred: usize) -> RicePlan {
    let mut max_p = 0u32;
    while max_p < 8 && n.is_multiple_of(1 << (max_p + 1)) && (n >> (max_p + 1)) > pred {
        max_p += 1;
    }
    let parts = 1usize << max_p;
    let per = n >> max_p;
    let mut sums = vec![0u64; parts];
    let mut counts = vec![0u64; parts];
    let mut at = 0usize;
    for j in 0..parts {
        let count = if j == 0 { per - pred } else { per };
        sums[j] = residual[at..at + count].iter().map(|&r| u64::from(fold(r))).sum();
        counts[j] = count as u64;
        at += count;
    }
    let mut best: Option<RicePlan> = None;
    let mut p = max_p;
    loop {
        let mut bits = 6u64;
        let mut params = Vec::with_capacity(sums.len());
        for (&s, &c) in sums.iter().zip(&counts) {
            let (k, b) = best_param(s, c);
            params.push(k);
            bits += b;
        }
        bits += params.len() as u64 * if params.iter().any(|&k| k > 14) { 5 } else { 4 };
        if best.as_ref().is_none_or(|b| bits < b.bits) {
            best = Some(RicePlan { order: p, params, bits });
        }
        if p == 0 {
            break;
        }
        p -= 1;
        sums = sums.chunks(2).map(|c| c.iter().sum()).collect();
        counts = counts.chunks(2).map(|c| c.iter().sum()).collect();
    }
    best.unwrap_or(RicePlan { order: 0, params: vec![0], bits: u64::MAX })
}

/// Rice parameter for `count` folded residuals summing to `sum`, and its estimated bits.
fn best_param(sum: u64, count: u64) -> (u32, u64) {
    let cost = |k: u32| count * u64::from(k + 1) + (sum >> k);
    let mean = sum / count.max(1);
    let guess = if mean == 0 { 0 } else { 63 - mean.leading_zeros() };
    let mut best = (guess.min(30), cost(guess.min(30)));
    for k in [guess.saturating_sub(1), guess + 1] {
        let k = k.min(30);
        let c = cost(k);
        if c < best.1 {
            best = (k, c);
        }
    }
    best
}

#[derive(Default)]
struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    nbits: u32,
}

impl BitWriter {
    fn clear(&mut self) {
        self.buf.clear();
        self.acc = 0;
        self.nbits = 0;
    }

    /// The low `bits` (≤ 32) of `v`.
    fn put(&mut self, v: u64, bits: u32) {
        debug_assert!(bits <= 32);
        if bits == 0 {
            return;
        }
        self.acc = (self.acc << bits) | (v & ((1u64 << bits) - 1));
        self.nbits += bits;
        while self.nbits >= 8 {
            self.nbits -= 8;
            self.buf.push((self.acc >> self.nbits) as u8);
        }
    }

    fn put_rice(&mut self, u: u32, k: u32) {
        let mut q = u >> k;
        if q + 1 + k <= 32 {
            // The stop bit and the low bits in one go.
            self.put((1u64 << k) | (u64::from(u) & ((1u64 << k) - 1)), q + 1 + k);
            return;
        }
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q + 1);
        self.put(u64::from(u), k);
    }

    fn align(&mut self) {
        if self.nbits > 0 {
            self.put(0, 8 - self.nbits);
        }
    }

    /// The whole bytes written (all of them once aligned).
    fn bytes(&self) -> &[u8] {
        &self.buf
    }
}

const fn crc8_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut b = 0;
        while b < 8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
            b += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

const fn crc16_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut b = 0;
        while b < 8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
            b += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC8: [u8; 256] = crc8_table();
static CRC16: [u16; 256] = crc16_table();

fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |c, &b| CRC8[(c ^ b) as usize])
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |c, &b| (c << 8) ^ CRC16[((c >> 8) as u8 ^ b) as usize])
}

/// What STREAMINFO says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub samples: u64,
}

/// Decodes a FLAC file as [`Writer`] writes it: 16-bit mono, constant,
/// verbatim and fixed subframes. Anything else is refused, not guessed at.
pub struct Reader<R: Read> {
    input: R,
    info: Info,
    frame: Vec<u8>,
    left: u64,
    /// Where the first frame starts (from the start of the file), and the seek
    /// table's points (first sample, offset from that first frame).
    audio_at: u64,
    points: Vec<(u64, u64)>,
}

impl<R: Read> Reader<R> {
    pub fn new(mut input: R) -> Result<Self> {
        let mut magic = [0u8; 4];
        input.read_exact(&mut magic).context("FLAC header")?;
        ensure!(is_flac(&magic), "not a FLAC file");
        let mut info = None;
        let mut audio_at = 4u64;
        let mut points = Vec::new();
        loop {
            let mut h = [0u8; 4];
            input.read_exact(&mut h).context("FLAC metadata")?;
            let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as usize;
            let mut body = vec![0u8; len];
            input.read_exact(&mut body).context("FLAC metadata block")?;
            audio_at += 4 + len as u64;
            if h[0] & 0x7F == 3 {
                for p in body.chunks_exact(SEEKPOINT_LEN) {
                    let sample = u64::from_be_bytes(p[..8].try_into()?);
                    if sample != u64::MAX {
                        points.push((sample, u64::from_be_bytes(p[8..16].try_into()?)));
                    }
                }
            }
            if h[0] & 0x7F == 0 {
                ensure!(len >= STREAMINFO_LEN, "short STREAMINFO");
                let packed = u64::from_be_bytes(body[10..18].try_into()?);
                info = Some(Info {
                    sample_rate: (packed >> 44) as u32,
                    channels: ((packed >> 41) & 7) as u16 + 1,
                    bits: ((packed >> 36) & 31) as u16 + 1,
                    samples: packed & 0xF_FFFF_FFFF,
                });
            }
            if h[0] & 0x80 != 0 {
                break;
            }
        }
        let info = info.context("FLAC without STREAMINFO")?;
        ensure!(info.channels == 1 && info.bits == 16, "only 16-bit mono FLAC is read");
        ensure!(info.sample_rate > 0, "FLAC without a sample rate");
        points.sort_unstable();
        Ok(Self { input, info, frame: Vec::new(), left: info.samples, audio_at, points })
    }

    pub fn info(&self) -> Info {
        self.info
    }

    /// Append the next frame's samples (s16le) to `out`; false at the end.
    pub fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        if self.left == 0 {
            return Ok(false);
        }
        let mut head = [0u8; 2];
        match self.input.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        ensure!(head[0] == 0xFF && head[1] == 0xF8, "FLAC frame sync lost");
        self.frame.clear();
        self.frame.extend_from_slice(&head);
        let samples = decode_frame(&mut self.input, &mut self.frame)?;
        let n = (samples.len() as u64).min(self.left) as usize;
        for &s in &samples[..n] {
            out.extend_from_slice(&(s as i16).to_le_bytes());
        }
        self.left -= n as u64;
        Ok(true)
    }
}

impl<R: Read + Seek> Reader<R> {
    /// Go to the last seek point at or before `sample` (the start without one):
    /// the next frame read starts at the sample returned.
    pub fn seek_to(&mut self, sample: u64) -> Result<u64> {
        let (at, off) = self.points.iter().rev().find(|(s, _)| *s <= sample).copied().unwrap_or((0, 0));
        self.input.seek(SeekFrom::Start(self.audio_at + off))?;
        self.left = self.info.samples.saturating_sub(at);
        Ok(at)
    }
}

/// Reads bits from `input`, keeping every byte read in `seen` (for the CRCs).
struct BitReader<'a, R: Read> {
    input: &'a mut R,
    seen: &'a mut Vec<u8>,
    acc: u64,
    nbits: u32,
}

impl<R: Read> BitReader<'_, R> {
    fn byte(&mut self) -> Result<u8> {
        let mut b = [0u8; 1];
        self.input.read_exact(&mut b).context("FLAC frame cut short")?;
        self.seen.push(b[0]);
        Ok(b[0])
    }

    fn get(&mut self, bits: u32) -> Result<u32> {
        debug_assert!(bits <= 32);
        while self.nbits < bits {
            self.acc = (self.acc << 8) | u64::from(self.byte()?);
            self.nbits += 8;
        }
        self.nbits -= bits;
        Ok(((self.acc >> self.nbits) & ((1u64 << bits) - 1)) as u32)
    }

    fn get_signed(&mut self, bits: u32) -> Result<i32> {
        let v = self.get(bits)?;
        Ok(((v << (32 - bits)) as i32) >> (32 - bits))
    }

    /// Zero bits up to the next one bit (which is taken too).
    fn unary(&mut self) -> Result<u32> {
        let mut q = 0u32;
        loop {
            let window = self.acc & ((1u64 << self.nbits) - 1);
            if window == 0 {
                q += self.nbits;
                ensure!(q < 1 << 24, "FLAC Rice code too long");
                self.acc = u64::from(self.byte()?);
                self.nbits = 8;
                continue;
            }
            let zeros = self.nbits - (64 - window.leading_zeros());
            self.nbits -= zeros + 1;
            return Ok(q + zeros);
        }
    }
}

fn decode_frame<R: Read>(input: &mut R, seen: &mut Vec<u8>) -> Result<Vec<i32>> {
    let mut br = BitReader { input, seen, acc: 0, nbits: 0 };
    let codes = br.get(16)?;
    let (bs_code, sr_code) = (codes >> 12, (codes >> 8) & 15);
    ensure!((codes >> 4) & 15 == 0, "only mono FLAC frames are read");
    ensure!((codes >> 1) & 7 == 0b100 || (codes >> 1) & 7 == 0, "only 16-bit FLAC frames are read");
    let ones = (br.get(8)? as u8).leading_ones();
    ensure!(ones != 1 && ones <= 7, "bad FLAC frame number");
    for _ in 1..ones.max(1) {
        br.get(8)?;
    }
    let n = match bs_code {
        1 => 192,
        2..=5 => 576 << (bs_code - 2),
        6 => br.get(8)? as usize + 1,
        7 => br.get(16)? as usize + 1,
        8..=15 => 256 << (bs_code - 8),
        _ => bail!("bad FLAC block size"),
    };
    match sr_code {
        12 => {
            br.get(8)?;
        }
        13 | 14 => {
            br.get(16)?;
        }
        15 => bail!("bad FLAC sample rate"),
        _ => {}
    }
    let crc = crc8(&br.seen[..]);
    ensure!(br.get(8)? == u32::from(crc), "FLAC frame header CRC");
    ensure!(br.get(1)? == 0, "bad FLAC subframe");
    let kind = br.get(6)?;
    ensure!(br.get(1)? == 0, "FLAC wasted bits are not read");
    let mut x = Vec::with_capacity(n);
    match kind {
        0 => {
            let v = br.get_signed(16)?;
            x.resize(n, v);
        }
        1 => {
            for _ in 0..n {
                x.push(br.get_signed(16)?);
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            ensure!(order < n.max(1), "FLAC predictor longer than its block");
            for _ in 0..order {
                x.push(br.get_signed(16)?);
            }
            let method = br.get(2)?;
            ensure!(method <= 1, "bad FLAC residual coding");
            let pbits = if method == 0 { 4 } else { 5 };
            let escape = (1 << pbits) - 1;
            let p = br.get(4)?;
            let per = n >> p;
            ensure!(per << p == n && per > order, "bad FLAC partition order");
            for j in 0..(1usize << p) {
                let count = if j == 0 { per - order } else { per };
                let k = br.get(pbits)?;
                let mut res = Vec::with_capacity(count);
                if k == escape {
                    let raw = br.get(5)?;
                    for _ in 0..count {
                        res.push(if raw == 0 { 0 } else { br.get_signed(raw)? });
                    }
                } else {
                    for _ in 0..count {
                        let q = br.unary()?;
                        let low = br.get(k)?;
                        res.push(unfold((q << k) | low));
                    }
                }
                for r in res {
                    let i = x.len();
                    let p = match order {
                        0 => 0,
                        1 => x[i - 1],
                        2 => 2 * x[i - 1] - x[i - 2],
                        3 => 3 * x[i - 1] - 3 * x[i - 2] + x[i - 3],
                        _ => 4 * x[i - 1] - 6 * x[i - 2] + 4 * x[i - 3] - x[i - 4],
                    };
                    x.push(p + r);
                }
            }
        }
        _ => bail!("FLAC subframe type {kind} is not read"),
    }
    // The rest of the last byte is padding.
    br.nbits = 0;
    let crc = crc16(&br.seen[..]);
    let got = (br.get(8)? << 8) | br.get(8)?;
    ensure!(got == u32::from(crc), "FLAC frame CRC");
    ensure!(x.iter().all(|&s| (i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&s)), "FLAC sample out of range");
    Ok(x)
}

/// A whole FLAC file → (s16le PCM, sample rate).
pub fn decode(bytes: &[u8]) -> Result<(Vec<u8>, u32)> {
    let mut r = Reader::new(bytes)?;
    let info = r.info();
    let mut pcm = Vec::with_capacity((info.samples as usize).saturating_mul(2).min(1 << 30));
    while r.next_frame(&mut pcm)? {}
    Ok((pcm, info.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode(pcm: &[u8], sr: u32, expected: u64) -> Vec<u8> {
        let mut w = Writer::new(Cursor::new(Vec::new()), sr, expected).unwrap();
        // Uneven pieces, odd byte splits included.
        let mut at = 0;
        let mut step = 1;
        while at < pcm.len() {
            let e = (at + step).min(pcm.len());
            w.push_s16le(&pcm[at..e]).unwrap();
            at = e;
            step = (step * 7 + 3) % 9001 + 1;
        }
        w.finish().unwrap().into_inner()
    }

    fn noise(seed: &mut u64) -> i32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 33) as i32
    }

    /// Talk-like test signal: tones under a syllable envelope, silence, full-scale
    /// noise, a constant run and the extremes of 16 bits.
    fn test_pcm(samples: usize, seed: u64) -> Vec<u8> {
        let mut s = seed | 1;
        let mut out = Vec::with_capacity(samples * 2);
        for i in 0..samples {
            let t = i as f32 / 16_000.0;
            let seg = (i / 8_000) % 6;
            let v: i32 = match seg {
                0 => 0,
                1 => {
                    let env = (t * 5.0 * std::f32::consts::TAU).sin().abs();
                    ((t * 180.0 * std::f32::consts::TAU).sin() * 6000.0 * env
                        + (t * 900.0 * std::f32::consts::TAU).sin() * 1500.0 * env) as i32
                        + noise(&mut s) % 40
                }
                2 => noise(&mut s) as i16 as i32,
                3 => 1234,
                4 => if i % 2 == 0 { i16::MAX as i32 } else { i16::MIN as i32 },
                _ => noise(&mut s) % 3,
            };
            out.extend_from_slice(&(v.clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes());
        }
        out
    }

    #[test]
    fn round_trips_every_sample() {
        for (samples, expected) in [(0usize, 0u64), (1, 1), (15, 15), (300, 300), (4096, 4096), (4097, 1), (100_000, 100_000), (250_003, 999_999)] {
            let pcm = test_pcm(samples, samples as u64 + 7);
            let file = encode(&pcm, 16_000, expected);
            let (back, sr) = decode(&file).unwrap();
            assert_eq!(sr, 16_000);
            assert_eq!(back, pcm, "{samples} samples");
            if samples >= 100_000 {
                assert!(file.len() < pcm.len(), "{} >= {}", file.len(), pcm.len());
            }
        }
    }

    #[test]
    fn an_independent_decoder_reads_it_bit_for_bit() {
        for (sr, samples) in [(16_000u32, 333_333usize), (8_000, 4_096 * 3), (24_000, 5_000), (44_100, 9_999), (12_345, 4_100)] {
            let pcm = test_pcm(samples, u64::from(sr));
            let file = encode(&pcm, sr, samples as u64);
            let mut r = claxon::FlacReader::new(Cursor::new(&file)).unwrap();
            let info = r.streaminfo();
            assert_eq!((info.sample_rate, info.channels, info.bits_per_sample, info.samples), (sr, 1, 16, Some(samples as u64)));
            let back: Vec<u8> = r.samples().flat_map(|s| (s.unwrap() as i16).to_le_bytes()).collect();
            assert_eq!(back, pcm, "{sr} Hz");
        }
    }

    #[test]
    fn seek_points_land_on_frames() {
        let pcm = test_pcm(16_000 * 35, 3);
        let file = encode(&pcm, 16_000, 16_000 * 35);
        // STREAMINFO, then the seek table.
        assert_eq!(file[42] & 0x7F, 3);
        let len = u32::from_be_bytes([0, file[43], file[44], file[45]]) as usize;
        let audio = 46 + len;
        let mut points = 0;
        for p in file[46..audio].chunks(SEEKPOINT_LEN) {
            let sample = u64::from_be_bytes(p[..8].try_into().unwrap());
            if sample == u64::MAX {
                continue;
            }
            let off = u64::from_be_bytes(p[8..16].try_into().unwrap()) as usize;
            assert_eq!(&file[audio + off..audio + off + 2], &[0xFF, 0xF8]);
            assert_eq!(sample % BLOCK as u64, 0);
            points += 1;
        }
        assert_eq!(points, 4, "a point about every 10 s");
    }

    /// Writes `$BAGEO_FLAC_OUT.flac` and the samples in it (`.pcm`, s16le) to check
    /// with other decoders (macOS `afconvert`, which Safari's player shares).
    #[test]
    #[ignore]
    fn write_a_sample_for_other_decoders() {
        let out = std::env::var("BAGEO_FLAC_OUT").unwrap();
        let pcm = test_pcm(16_000 * 95 + 77, 9);
        std::fs::write(format!("{out}.flac"), encode(&pcm, 16_000, pcm.len() as u64 / 2)).unwrap();
        std::fs::write(format!("{out}.pcm"), &pcm).unwrap();
    }

    #[test]
    fn seeking_reads_on_from_the_samples_there() {
        let pcm = test_pcm(16_000 * 35 + 11, 5);
        let file = encode(&pcm, 16_000, pcm.len() as u64 / 2);
        let mut r = Reader::new(Cursor::new(&file)).unwrap();
        for want in [0u64, 1, 159_744, 160_000, 300_123, 560_010] {
            let at = r.seek_to(want).unwrap();
            assert!(at <= want && want - at < 40 * BLOCK as u64, "{want}: {at}");
            let mut out = Vec::new();
            while out.len() < (want - at + 1) as usize * 2 {
                assert!(r.next_frame(&mut out).unwrap(), "{want}");
            }
            let s = at as usize * 2;
            assert_eq!(&out[..], &pcm[s..s + out.len()], "{want}");
        }
    }

    #[test]
    fn silence_takes_almost_nothing() {
        let pcm = vec![0u8; 16_000 * 2 * 60];
        let file = encode(&pcm, 16_000, 16_000 * 60);
        assert!(file.len() < 3_000, "{}", file.len());
        assert_eq!(decode(&file).unwrap().0, pcm);
    }
}
