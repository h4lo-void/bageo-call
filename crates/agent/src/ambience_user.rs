// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Background sounds the owner uploads (console: "Upload a sound"). Any common
//! audio file becomes a bed like the built-in ones ([`crate::ambience`]) and is
//! listed in the background menu under the name the owner gave it.
//!
//! The rules, each with its test below:
//! - The body's size is checked before it is read in ([`MAX_UPLOAD_BYTES`]):
//!   the declared length first, then every chunk as it arrives.
//! - Only MP3, WAV and FLAC, looked at before they are decoded
//!   ([`crate::ambience_check`]): the format's signature, every length inside
//!   the file, 4–192 kHz, 1–8 channels; anything else is refused as another
//!   format.
//! - Decoded in pure Rust by the reader of that format alone (symphonia, no
//!   probing), mixed down to mono and resampled to 16 kHz while it decodes;
//!   decoding stops as soon as the file runs past [`MAX_SECS`], so a small file
//!   that unpacks to hours never fills memory, and past [`DECODE_LIMIT`] or
//!   [`MAX_PACKETS`] packets, so no file holds the upload for long.
//! - Made like the built-in beds: 150 Hz–7 kHz, its end crossfaded into its
//!   start (a loop without a seam), RMS at −30 dBFS, kept as IMA ADPCM WAV.
//!   Shorter than [`MIN_SECS`], longer than [`MAX_SECS`], silent or unreadable
//!   files are refused with their own code.
//! - Kept in `<data>/ambience/` as `user-<id>.wav` and `user-<id>.json` (the
//!   name, kept as text and never part of a path), owner-only files. At most
//!   [`MAX_BEDS`]. Read from disk when used; the last two used stay in memory.
//! - Not in backups or exports: a setting that names a bed that is not here
//!   reads as off.
//! - One upload or deletion at a time (a body that has not arrived within
//!   [`UPLOAD_TIMEOUT`] lets go of it); the console password for all of it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{info, warn};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::ambience::{is_user_kind, AmbienceLibrary};
use crate::calls_http::{api_error, token_ok_parts, unauthorized, CallsState, TokenQuery};
use crate::settings_store::SettingsStore;

/// Largest file an upload takes.
pub const MAX_UPLOAD_BYTES: usize = 20 << 20;
/// Uploaded beds kept at once.
pub const MAX_BEDS: usize = 10;
/// Shortest and longest sound taken, in seconds.
pub const MIN_SECS: f64 = 10.0;
pub const MAX_SECS: f64 = 600.0;
/// Codec delay and padding: a file of exactly 10 s or 10 min still counts.
const SLACK_SECS: f64 = 0.5;
/// A name: letters as written (grapheme clusters), and bytes.
const NAME_MAX: usize = 40;
const NAME_MAX_BYTES: usize = 1000;
/// The rate beds are kept at.
const RATE: u32 = 16_000;
/// The end of a bed fades into its start over this.
const LOOP_FADE_SECS: f64 = 2.0;
/// Quieter than this (RMS, after the band-pass) counts as silence.
const SILENT_DBFS: f64 = -70.0;
/// Broken packets skipped before the file counts as unreadable.
const BAD_PACKETS_MAX: usize = 32;
/// Packets read in all (of every track, empty ones too): 10 minutes of MP3
/// at 8 kHz (frames of 72 ms) is about 8,300; FLAC and WAV take fewer.
const MAX_PACKETS: usize = 400_000;
/// The longest one decode may take; a 10-minute file at 192 kHz takes a few seconds.
const DECODE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
/// Decoded beds kept in memory.
const CACHED: usize = 2;
const META_MAX_BYTES: u64 = 4096;
/// The whole body has to arrive within this.
const UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// Why an upload or a deletion did not happen: `code` is what the console
/// translates (`err_<code>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    TooBig,
    BadFile,
    TooShort,
    TooLong,
    Silent,
    Full,
    Name,
    NameTaken,
    Busy,
    SaveFailed,
    TooSlow,
    Format,
}

impl Refused {
    pub fn code(self) -> &'static str {
        match self {
            Self::TooBig => "amb_too_big",
            Self::BadFile => "amb_bad_file",
            Self::TooShort => "amb_too_short",
            Self::TooLong => "amb_too_long",
            Self::Silent => "amb_silent",
            Self::Full => "amb_full",
            Self::Name => "amb_name",
            Self::NameTaken => "amb_name_taken",
            Self::Busy => "amb_busy",
            Self::SaveFailed => "amb_save_failed",
            Self::TooSlow => "amb_too_slow",
            Self::Format => "amb_format",
        }
    }

    fn status(self) -> StatusCode {
        match self {
            Self::TooBig => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Full | Self::NameTaken | Self::Busy => StatusCode::CONFLICT,
            Self::SaveFailed => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::TooBig => "the file is larger than 20 MB",
            Self::BadFile => "the file is not audio Bageo can read",
            Self::TooShort => "the sound is shorter than 10 seconds",
            Self::TooLong => "the sound is longer than 10 minutes",
            Self::Silent => "the sound is silent",
            Self::Full => "10 background sounds are kept already",
            Self::Name => "the name is empty, too long or has hidden characters",
            Self::NameTaken => "a background sound has this name already",
            Self::Busy => "another upload or deletion is running",
            Self::SaveFailed => "the sound could not be saved",
            Self::TooSlow => "the file takes too long to read",
            Self::Format => "only MP3, WAV and FLAC files are taken",
        }
    }
}

// ---------------------------------------------------------------- names

/// Characters that do not show or that turn the text around (direction
/// marks, zero-width space, BOM, noncharacters). ZWJ and ZWNJ stay: emoji
/// and several scripts are written with them.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{FDD0}'..='\u{FDEF}'
                | '\u{FFFE}'
                | '\u{FFFF}'
        )
}

/// The name as kept: spaces (any kind, line breaks too) squeezed to one, at
/// most [`NAME_MAX`] letters as written. Never used in a path.
pub fn clean_name(raw: &str) -> Result<String, Refused> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.len() > NAME_MAX_BYTES || name.graphemes(true).count() > NAME_MAX || name.chars().any(hidden) {
        return Err(Refused::Name);
    }
    Ok(name)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

// ---------------------------------------------------------------- sound

/// Windowed-sinc resampler that takes the decoded audio a packet at a time.
struct Resampler {
    /// Source samples per output sample.
    step: f64,
    /// Next output sample, in source samples from `buf[0]`.
    pos: f64,
    buf: Vec<f32>,
    half: usize,
    table: Vec<f32>,
    out: Vec<f32>,
}

const TABLE_RES: usize = 64;
const ZERO_CROSSINGS: f64 = 8.0;

impl Resampler {
    fn new(src: u32, dst: u32) -> Self {
        // Cut at 7.2 kHz for 16 kHz out (below the source's own half rate too).
        let cutoff = 0.45 * f64::from(src.min(dst));
        let c = cutoff / f64::from(src);
        let half = ((ZERO_CROSSINGS / (2.0 * c)).ceil() as usize).max(1);
        let table = (0..=half * TABLE_RES + 1)
            .map(|i| {
                let x = i as f64 / TABLE_RES as f64;
                if x >= half as f64 {
                    return 0.0;
                }
                let arg = std::f64::consts::PI * 2.0 * c * x;
                let sinc = if x == 0.0 { 1.0 } else { arg.sin() / arg };
                // Blackman window over -half..half.
                let w = 0.42 + 0.5 * (std::f64::consts::PI * x / half as f64).cos() + 0.08 * (2.0 * std::f64::consts::PI * x / half as f64).cos();
                (2.0 * c * sinc * w) as f32
            })
            .collect();
        Self {
            step: f64::from(src) / f64::from(dst),
            pos: half as f64,
            buf: vec![0.0; half],
            half,
            table,
            out: Vec::new(),
        }
    }

    fn kernel(&self, d: f64) -> f32 {
        let at = d * TABLE_RES as f64;
        let i = at as usize;
        if i + 1 >= self.table.len() {
            return 0.0;
        }
        let f = (at - i as f64) as f32;
        self.table[i] + (self.table[i + 1] - self.table[i]) * f
    }

    fn push(&mut self, x: &[f32]) {
        self.buf.extend_from_slice(x);
        loop {
            let center = self.pos.floor() as usize;
            if center + self.half >= self.buf.len() {
                break;
            }
            let mut acc = 0f32;
            for k in center + 1 - self.half..=center + self.half {
                acc += self.buf[k] * self.kernel((k as f64 - self.pos).abs());
            }
            self.out.push(acc);
            self.pos += self.step;
        }
        let done = (self.pos.floor() as usize).saturating_sub(self.half);
        if done > 1 << 16 {
            self.buf.drain(..done);
            self.pos -= done as f64;
        }
    }

    fn finish(mut self) -> Vec<f32> {
        let tail = vec![0.0; self.half + 1];
        self.push(&tail);
        self.out
    }
}

/// The decoded file going in: mixed to mono and resampled as it comes.
#[derive(Default)]
struct Sink {
    rs: Option<Resampler>,
    rate: u32,
    frames: u64,
    mono: Vec<f32>,
}

impl Sink {
    fn push(&mut self, interleaved: &[f32], channels: usize, rate: u32) -> Result<(), Refused> {
        use crate::ambience_check::{MAX_CHANNELS, MAX_RATE, MIN_RATE};
        if !(1..=MAX_CHANNELS).contains(&channels) || !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return Err(Refused::BadFile);
        }
        if self.rate == 0 {
            self.rate = rate;
        } else if self.rate != rate {
            return Err(Refused::BadFile);
        }
        self.mono.clear();
        self.mono.extend(interleaved.chunks_exact(channels).map(|f| {
            let s = f.iter().map(|v| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 }).sum::<f32>();
            s / channels as f32
        }));
        self.frames += self.mono.len() as u64;
        if self.frames as f64 > (MAX_SECS + SLACK_SECS) * f64::from(rate) {
            return Err(Refused::TooLong);
        }
        let rs = self.rs.get_or_insert_with(|| Resampler::new(rate, RATE));
        rs.push(&self.mono);
        Ok(())
    }

    fn finish(self) -> Result<Vec<f32>, Refused> {
        self.rs.map(Resampler::finish).ok_or(Refused::BadFile)
    }
}

/// How much work one file may take: a time limit for the whole decode and a
/// number of packets (those of other tracks and empty ones count too).
#[derive(Clone, Copy)]
struct Limits {
    until: std::time::Instant,
    packets: usize,
}

impl Limits {
    fn upload() -> Self {
        Self { until: std::time::Instant::now() + DECODE_LIMIT, packets: MAX_PACKETS }
    }
}

/// The file as mono samples (−1…1) at [`RATE`]: checked first
/// ([`crate::ambience_check`]), then read by the reader of its format alone
/// (no probing, so nothing in it is taken for another format) within `limits`.
fn decode(file: Bytes, limits: Limits) -> Result<Vec<f32>, Refused> {
    use crate::ambience_check::{Kind, MAX_CHANNELS, MAX_RATE, MIN_RATE};
    use symphonia::core::audio::{SampleBuffer, SignalSpec};
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::{FormatOptions, FormatReader};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::default::formats::{FlacReader, MpaReader, WavReader};

    let (file, kind) = crate::ambience_check::screen(file)?;
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(file)), MediaSourceStreamOptions::default());
    let opts = FormatOptions::default();
    let mut format: Box<dyn FormatReader> = match kind {
        Kind::Mp3 => Box::new(MpaReader::try_new(mss, &opts).map_err(|_| Refused::BadFile)?),
        Kind::Wav => Box::new(WavReader::try_new(mss, &opts).map_err(|_| Refused::BadFile)?),
        Kind::Flac => Box::new(FlacReader::try_new(mss, &opts).map_err(|_| Refused::BadFile)?),
    };
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or(Refused::BadFile)?;
    let (track_id, params) = (track.id, track.codec_params.clone());
    // What the track says about itself, before a decoder sets anything aside for it.
    let channels = params.channels.map(|c| c.count());
    if params.sample_rate.is_some_and(|r| !(MIN_RATE..=MAX_RATE).contains(&r))
        || channels.is_some_and(|c| !(1..=MAX_CHANNELS).contains(&c))
        || params.max_frames_per_packet.is_some_and(|n| n > 1 << 20)
    {
        return Err(Refused::BadFile);
    }
    let mut dec = symphonia::default::get_codecs().make(&params, &DecoderOptions::default()).map_err(|_| Refused::BadFile)?;
    let mut buf: Option<(SignalSpec, usize, SampleBuffer<f32>)> = None;
    let mut sink = Sink::default();
    let mut bad = 0usize;
    let mut packets = 0usize;
    loop {
        packets += 1;
        if packets > limits.packets || std::time::Instant::now() > limits.until {
            return Err(Refused::TooSlow);
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(_) => {
                bad += 1;
                if bad > BAD_PACKETS_MAX {
                    return Err(Refused::BadFile);
                }
                continue;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match dec.decode(&packet) {
            Ok(audio) => {
                let spec = *audio.spec();
                let cap = audio.capacity();
                if !buf.as_ref().is_some_and(|(s, c, _)| *s == spec && *c >= cap) {
                    buf = Some((spec, cap, SampleBuffer::<f32>::new(cap as u64, spec)));
                }
                match buf.as_mut() {
                    Some((_, _, b)) => {
                        b.copy_interleaved_ref(audio);
                        sink.push(b.samples(), spec.channels.count(), spec.rate).map(|_| true)
                    }
                    None => Ok(false),
                }
            }
            Err(SymError::DecodeError(_)) => Ok(false),
            Err(SymError::ResetRequired) => break,
            Err(_) => return Err(Refused::BadFile),
        };
        if !decoded? {
            bad += 1;
            if bad > BAD_PACKETS_MAX {
                return Err(Refused::BadFile);
            }
        }
    }
    sink.finish()
}

/// One second-order section (RBJ cookbook), transposed direct form II.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(high: bool, freq: f64, q: f64, rate: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b = if high {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        } else {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        };
        Self {
            b: [b[0] / a0, b[1] / a0, b[2] / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// 150 Hz–7 kHz, fourth-order Butterworth on each side, as the built-in beds.
fn band_pass(mut x: Vec<f32>) -> Vec<f32> {
    let rate = f64::from(RATE);
    let mut stages = [
        Biquad::new(true, 150.0, 0.5412, rate),
        Biquad::new(true, 150.0, 1.3066, rate),
        Biquad::new(false, 7_000.0, 0.5412, rate),
        Biquad::new(false, 7_000.0, 1.3066, rate),
    ];
    for v in &mut x {
        let mut s = f64::from(*v);
        for st in &mut stages {
            s = st.run(s);
        }
        *v = s as f32;
    }
    x
}

/// The bed loops without a seam: its first `fade` samples are left out and
/// faded in under its last ones (equal power), so its end runs on into its start.
fn seamless_loop(x: Vec<f32>, fade: usize) -> Vec<f32> {
    let n = x.len();
    let f = fade.min(n / 4);
    if f == 0 {
        return x;
    }
    let mut out = x[f..].to_vec();
    let l = out.len();
    for i in 0..f {
        let th = (i as f64 + 0.5) / f as f64 * std::f64::consts::FRAC_PI_2;
        out[l - f + i] = (f64::from(x[n - f + i]) * th.cos() + f64::from(x[i]) * th.sin()) as f32;
    }
    out
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// RMS at the built-in beds' level, as 16-bit samples; Silent when there is nothing to raise.
fn at_bed_level(x: &[f32]) -> Result<Vec<i16>, Refused> {
    let level = rms(x);
    if level <= 10f64.powf(SILENT_DBFS / 20.0) {
        return Err(Refused::Silent);
    }
    let gain = 10f64.powf(f64::from(crate::ambience::BED_REF_DBFS) / 20.0) / level * 32_767.0;
    Ok(x.iter().map(|v| (f64::from(*v) * gain).round().clamp(-32_768.0, 32_767.0) as i16).collect())
}

/// An uploaded file as a bed: 16 kHz mono samples, ready to loop. What the
/// file is comes from its own bytes; the name's extension is not needed.
pub fn make_bed(file: Bytes) -> Result<Vec<i16>, Refused> {
    bed_within(file, Limits::upload())
}

fn bed_within(file: Bytes, limits: Limits) -> Result<Vec<i16>, Refused> {
    let mono = decode(file, limits)?;
    let secs = mono.len() as f64 / f64::from(RATE);
    if secs + SLACK_SECS < MIN_SECS {
        return Err(Refused::TooShort);
    }
    if secs > MAX_SECS + SLACK_SECS {
        return Err(Refused::TooLong);
    }
    let fade = (LOOP_FADE_SECS * f64::from(RATE)) as usize;
    at_bed_level(&seamless_loop(band_pass(mono), fade))
}

// ---------------------------------------------------------------- the shelf

/// One uploaded bed, as the menu lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UserBed {
    pub id: String,
    pub name: String,
    pub secs: u32,
    #[serde(skip)]
    added: u64,
}

/// `user-<id>.json`.
#[derive(Serialize, Deserialize)]
struct Meta {
    name: String,
    secs: u32,
    #[serde(default)]
    added: u64,
}

/// Where uploaded beds are kept: `<data>/ambience/`.
pub fn user_dir() -> PathBuf {
    crate::packs_store::data_dir().join("ambience")
}

/// The uploaded beds of one data folder.
pub struct Shelf {
    dir: PathBuf,
    sample_rate: u32,
    beds: RwLock<Vec<UserBed>>,
    cache: Mutex<Vec<(String, Arc<Vec<i16>>)>>,
    busy: AtomicBool,
}

fn new_id() -> String {
    format!("user-{}", &uuid::Uuid::new_v4().simple().to_string()[..16])
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A regular file (not a link), at most `max` bytes when given.
fn plain_file(path: &Path, max: Option<u64>) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && max.is_none_or(|n| m.len() <= n))
}

/// The beds in `dir`: a `user-<id>.json` with a good name next to its WAV.
/// Temporary files a crash left are removed.
fn read_shelf(dir: &Path) -> Vec<UserBed> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut beds = Vec::new();
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        if file.starts_with('.') && file.ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        let Some(id) = file.strip_suffix(".json").filter(|id| is_user_kind(id)) else { continue };
        if !plain_file(&entry.path(), Some(META_MAX_BYTES)) || !plain_file(&dir.join(format!("{id}.wav")), None) {
            warn!("ambience: uploaded background {id} is incomplete; left out");
            continue;
        }
        let meta = std::fs::read(entry.path()).ok().and_then(|b| serde_json::from_slice::<Meta>(&b).ok());
        let Some((meta, name)) = meta.and_then(|m| clean_name(&m.name).ok().map(|n| (m, n))) else {
            warn!("ambience: uploaded background {id} has no readable name; left out");
            continue;
        };
        beds.push(UserBed { id: id.to_string(), name, secs: meta.secs, added: meta.added });
    }
    beds.sort_by(|a, b| a.added.cmp(&b.added).then_with(|| a.id.cmp(&b.id)));
    beds.truncate(MAX_BEDS);
    beds
}

impl Shelf {
    pub fn open(dir: PathBuf, sample_rate: u32) -> Self {
        let beds = read_shelf(&dir);
        if !beds.is_empty() {
            info!("ambience: {} uploaded background(s) in {}", beds.len(), dir.display());
        }
        Self {
            dir,
            sample_rate: sample_rate.max(8000),
            beds: RwLock::new(beds),
            cache: Mutex::new(Vec::new()),
            busy: AtomicBool::new(false),
        }
    }

    pub fn list(&self) -> Vec<UserBed> {
        self.beds.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn has(&self, id: &str) -> bool {
        self.beds.read().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b.id == id)
    }

    fn wav_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.wav"))
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// The bed `id` at the calls' rate: from memory, else read from its file.
    pub fn pcm(&self, id: &str) -> Option<Arc<Vec<i16>>> {
        if !is_user_kind(id) || !self.has(id) {
            return None;
        }
        {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(at) = cache.iter().position(|(k, _)| k == id) {
                let hit = cache.remove(at);
                let pcm = hit.1.clone();
                cache.insert(0, hit);
                return Some(pcm);
            }
        }
        let path = self.wav_path(id);
        let pcm = match crate::ambience::read_bed(&path, self.sample_rate) {
            Ok(b) if b.len() >= self.sample_rate as usize * 2 * 5 => b,
            Ok(_) => {
                warn!("ambience: uploaded background {id} is too short; off");
                return None;
            }
            Err(e) => {
                warn!("ambience: uploaded background {id} unreadable: {e:#}");
                return None;
            }
        };
        let samples: Arc<Vec<i16>> = Arc::new(pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect());
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|(k, _)| k != id);
        cache.insert(0, (id.to_string(), samples.clone()));
        cache.truncate(CACHED);
        Some(samples)
    }

    /// Full when [`MAX_BEDS`] are kept; NameTaken when one has this name.
    pub fn room_for(&self, name: &str) -> Result<(), Refused> {
        let beds = self.beds.read().unwrap_or_else(|e| e.into_inner());
        if beds.len() >= MAX_BEDS {
            return Err(Refused::Full);
        }
        if beds.iter().any(|b| same_name(&b.name, name)) {
            return Err(Refused::NameTaken);
        }
        Ok(())
    }

    /// Makes `file` a bed named `name` and keeps it. Call holding [`Busy`].
    pub fn add(&self, name: &str, file: Bytes) -> Result<UserBed, Refused> {
        let name = clean_name(name)?;
        self.room_for(&name)?;
        let bed = make_bed(file)?;
        let secs = (bed.len() / RATE as usize) as u32;
        let pcm: Vec<u8> = bed.iter().flat_map(|s| s.to_le_bytes()).collect();
        drop(bed);
        let wav = crate::adpcm::encode_wav(&pcm, RATE);
        drop(pcm);
        let id = new_id();
        let added = now_ms();
        let meta = serde_json::to_vec(&Meta { name: name.clone(), secs, added }).map_err(|_| Refused::SaveFailed)?;
        let (wav_path, meta_path) = (self.wav_path(&id), self.meta_path(&id));
        let saved = crate::private_file::write_atomic(&wav_path, &self.dir.join(format!(".{id}.wav.tmp")), &wav)
            .and_then(|_| crate::private_file::write_atomic(&meta_path, &self.dir.join(format!(".{id}.json.tmp")), &meta));
        if let Err(e) = saved {
            warn!("ambience: uploaded background not saved in {}: {e}", self.dir.display());
            let _ = std::fs::remove_file(&wav_path);
            let _ = std::fs::remove_file(&meta_path);
            return Err(Refused::SaveFailed);
        }
        let bed = UserBed { id: id.clone(), name, secs, added };
        self.beds.write().unwrap_or_else(|e| e.into_inner()).push(bed.clone());
        // Read back as a call reads it: ready in memory for the preview.
        if self.pcm(&id).is_none() {
            let _ = self.remove(&id);
            return Err(Refused::SaveFailed);
        }
        info!("ambience: uploaded background {id} added ({secs} s)");
        Ok(bed)
    }

    /// Deletes the bed `id`: false when there is none. Call holding [`Busy`].
    pub fn remove(&self, id: &str) -> Result<bool, Refused> {
        if !is_user_kind(id) || !self.has(id) {
            return Ok(false);
        }
        for path in [self.meta_path(id), self.wav_path(id)] {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    warn!("ambience: uploaded background {id} not deleted: {e}");
                    return Err(Refused::SaveFailed);
                }
            }
        }
        self.beds.write().unwrap_or_else(|e| e.into_inner()).retain(|b| b.id != id);
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).retain(|(k, _)| k != id);
        info!("ambience: uploaded background {id} deleted");
        Ok(true)
    }
}

/// The one upload or deletion running; let go when dropped.
pub struct Busy(Arc<AmbienceLibrary>);

impl Drop for Busy {
    fn drop(&mut self) {
        if let Some(s) = self.0.user() {
            s.busy.store(false, Ordering::SeqCst);
        }
    }
}

pub fn take_busy(lib: &Arc<AmbienceLibrary>) -> Option<Busy> {
    let shelf = lib.user()?;
    (!shelf.busy.swap(true, Ordering::SeqCst)).then(|| Busy(lib.clone()))
}

// ---------------------------------------------------------------- settings

/// What the settings answer says about uploaded beds: `ambience_user` (id,
/// name, seconds) and `ambience_user_max`; an `ambience_kind` naming one that
/// is not here reads as off.
pub fn describe(lib: Option<&AmbienceLibrary>, settings: &mut Value) {
    let beds = lib.and_then(AmbienceLibrary::user).map(Shelf::list).unwrap_or_default();
    let Some(m) = settings.as_object_mut() else { return };
    let gone = m.get("ambience_kind").and_then(Value::as_str).is_some_and(|k| is_user_kind(k) && !beds.iter().any(|b| b.id == k));
    if gone {
        m.insert("ambience_kind".into(), json!("off"));
    }
    m.insert("ambience_user".into(), json!(beds));
    m.insert("ambience_user_max".into(), json!(MAX_BEDS));
}

/// At start-up: a setting naming an uploaded bed that is not here (a restored
/// backup, a deleted file) goes back to off; the one in use is read in now.
pub fn settle_setting(store: &SettingsStore, lib: &AmbienceLibrary) {
    let kind = store.snapshot().ambience_kind.clone();
    if !is_user_kind(&kind) {
        return;
    }
    if lib.get(&kind).is_some() {
        return;
    }
    info!("ambience: the chosen uploaded background {kind} is not here; background sound off");
    if let Err(e) = store.apply_patch(&json!({"ambience_kind": "off"})) {
        warn!("ambience: background sound not set to off: {e:#}");
    }
}

// ---------------------------------------------------------------- HTTP

fn refused(r: Refused) -> Response {
    api_error(r.status(), r.code(), r.text())
}

fn answer(state: &CallsState, extra: Value) -> Response {
    let beds = state.ambience.user().map(Shelf::list).unwrap_or_default();
    let mut body = json!({"ok": true, "beds": beds, "max": MAX_BEDS, "settings": state.settings_store.masked_json()});
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    Json(body).into_response()
}

/// The body is the sound file itself; a form or a no-cors fetch from another
/// page cannot send these types.
fn audio_request(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .is_some_and(|v| v == "application/octet-stream" || (v.starts_with("audio/") && v.len() > 6))
}

fn declared_len(headers: &HeaderMap) -> Option<u64> {
    headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok())
}

/// The body, at most `max` bytes: TooBig as soon as it passes that, None when it broke off.
async fn read_capped(body: Body, max: usize) -> Result<Bytes, Option<Refused>> {
    let mut stream = body.into_data_stream();
    let mut buf = bytes::BytesMut::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| None)?;
        if chunk.len() > max - buf.len() {
            return Err(Some(Refused::TooBig));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

#[derive(Deserialize)]
struct UploadQuery {
    token: Option<String>,
    name: Option<String>,
}

/// GET /api/ambience: the uploaded beds.
async fn list(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    answer(&state, json!({}))
}

/// POST /api/ambience/upload?name=… (the sound file as the body).
async fn upload(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<UploadQuery>, body: Body) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !audio_request(&headers) {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/octet-stream or audio/*");
    }
    let Some(shelf) = state.ambience.user() else {
        return refused(Refused::SaveFailed);
    };
    if declared_len(&headers).is_some_and(|n| n > MAX_UPLOAD_BYTES as u64) {
        return refused(Refused::TooBig);
    }
    let name = match clean_name(q.name.as_deref().unwrap_or("")) {
        Ok(n) => n,
        Err(r) => return refused(r),
    };
    if let Err(r) = shelf.room_for(&name) {
        return refused(r);
    }
    let Some(busy) = take_busy(&state.ambience) else {
        return refused(Refused::Busy);
    };
    // A sender that stalls does not hold the one place for long.
    let file = match tokio::time::timeout(UPLOAD_TIMEOUT, read_capped(body, MAX_UPLOAD_BYTES)).await {
        Ok(Ok(f)) => f,
        Ok(Err(Some(r))) => return refused(r),
        Ok(Err(None)) | Err(_) => return api_error(StatusCode::BAD_REQUEST, "bad_request", "the upload broke off or took too long"),
    };
    let lib = state.ambience.clone();
    // A file that makes a decoder panic ends as unreadable, not as a dead request.
    let made = tokio::task::spawn_blocking(move || {
        let _busy = busy;
        lib.user().map_or(Err(Refused::SaveFailed), |s| s.add(&name, file))
    })
    .await
    .unwrap_or(Err(Refused::BadFile));
    match made {
        Ok(bed) => answer(&state, json!({"id": bed.id, "name": bed.name})),
        Err(r) => {
            info!("ambience: upload refused ({})", r.code());
            refused(r)
        }
    }
}

#[derive(Deserialize)]
struct DeleteRequest {
    id: String,
}

/// POST /api/ambience/delete {"id"}: delete an uploaded bed; the setting goes
/// back to off when it was the one in use.
async fn delete(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !crate::pack_update::json_request(&headers) {
        return crate::pack_update::json_required();
    }
    let Ok(req) = serde_json::from_slice::<DeleteRequest>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "expected {\"id\": \"user-…\"}");
    };
    let id = req.id.trim().to_ascii_lowercase();
    if state.ambience.user().is_none() {
        return api_error(StatusCode::NOT_FOUND, "not_found", "no such background sound");
    }
    let Some(busy) = take_busy(&state.ambience) else {
        return refused(Refused::Busy);
    };
    let lib = state.ambience.clone();
    let gone_id = id.clone();
    let gone = tokio::task::spawn_blocking(move || {
        let _busy = busy;
        lib.user().map_or(Ok(false), |s| s.remove(&gone_id))
    })
    .await
    .unwrap_or(Err(Refused::SaveFailed));
    match gone {
        Ok(true) => {}
        Ok(false) => return api_error(StatusCode::NOT_FOUND, "not_found", "no such background sound"),
        Err(r) => return refused(r),
    }
    if state.settings_store.snapshot().ambience_kind == id {
        if let Err(e) = state.settings_store.apply_patch(&json!({"ambience_kind": "off"})) {
            warn!("ambience: background sound not set to off: {e:#}");
        }
    }
    answer(&state, json!({"removed": id}))
}

pub fn router() -> Router<CallsState> {
    Router::new()
        .route("/api/ambience", get(list))
        .route("/api/ambience/upload", post(upload))
        .route("/api/ambience/delete", post(delete))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedded::{dispatch_local, LocalRequest, LocalResponse};

    const SR: f64 = 16_000.0;
    /// −30 dBFS RMS as 16-bit samples, the built-in beds' level.
    const REF_RMS: f64 = 1036.2;

    fn tmp(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bageo-amb-{tag}-{}", uuid::Uuid::new_v4().simple()))
    }

    /// Room-like test sound: smoothed noise under two tones and a slow swell,
    /// `channels` interleaved, as 16-bit samples.
    fn room(secs: f64, rate: u32, channels: usize, seed: u32) -> Vec<i16> {
        let n = (secs * f64::from(rate)) as usize;
        let (mut s, mut lp) = (seed.max(1), 0f64);
        let mut out = Vec::with_capacity(n * channels);
        for i in 0..n {
            let t = i as f64 / f64::from(rate);
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            lp += 0.3 * (f64::from((s >> 16) as i16) / 32_768.0 - lp);
            let swell = 0.6 + 0.4 * (2.0 * std::f64::consts::PI * 0.3 * t).sin();
            let tone = (2.0 * std::f64::consts::PI * 440.0 * t).sin() + 0.5 * (2.0 * std::f64::consts::PI * 1250.0 * t).sin();
            let v = (0.3 * lp * swell + 0.05 * tone) * 32_767.0;
            for c in 0..channels {
                out.push((v * if c == 0 { 1.0 } else { 0.8 }) as i16);
            }
        }
        out
    }

    fn wav(samples: &[i16], rate: u32, channels: u16) -> Bytes {
        let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        Bytes::from(crate::calls::wav_from_pcm(&pcm, rate, channels))
    }

    fn rms16(x: &[i16]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    /// Strength of `freq` in `x` (Goertzel), per sample.
    fn tone_level(x: &[i16], freq: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * freq / SR;
        let coeff = 2.0 * w.cos();
        let (mut s1, mut s2) = (0f64, 0f64);
        for v in x {
            let s0 = f64::from(*v) + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt() / x.len() as f64
    }

    #[test]
    fn a_wav_becomes_a_seamless_loop_at_the_built_in_level() {
        // 48 kHz stereo in, 16 kHz mono out, the first 2 s faded in under the end.
        let bed = make_bed(wav(&room(15.0, 48_000, 2, 3), 48_000, 2)).unwrap();
        let secs = bed.len() as f64 / SR;
        assert!((secs - 13.0).abs() < 0.05, "{secs} s");
        let level = rms16(&bed);
        assert!((level - REF_RMS).abs() < 12.0, "RMS {level}");
        // The step from the last sample back to the first is no bigger than the steps inside.
        let max_step = bed.windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0])).abs()).max().unwrap();
        let wrap = (i32::from(bed[0]) - i32::from(bed[bed.len() - 1])).abs();
        assert!(wrap <= max_step, "seam {wrap} > {max_step}");
        // The way calls read it: as a bed of the library at 16 kHz.
        let lib = AmbienceLibrary::load(Path::new("/nonexistent"), 16_000);
        assert!(lib.get("user-0123456789abcdef").is_none());
    }

    #[test]
    fn the_loop_runs_its_end_on_into_its_start() {
        let x: Vec<f32> = (0..16_000 * 12).map(|i| (i as f32 * std::f32::consts::TAU * 3.3 / 16_000.0).sin() * 0.5).collect();
        let fade = 32_000;
        let y = seamless_loop(x.clone(), fade);
        assert_eq!(y.len(), x.len() - fade);
        assert_eq!(y[0], x[fade]);
        assert!((y[y.len() - 1] - x[fade - 1]).abs() < 1e-3);
        // A 3.3 Hz sine moves at most ~0.00065 a sample: no jump anywhere, the wrap included.
        let steepest = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
        assert!(steepest < 0.002 && (y[0] - y[y.len() - 1]).abs() < 0.002, "{steepest}");
        // Cut without the fade, the same sound jumps where it wraps.
        assert!((x[0] - x[x.len() - 1]).abs() > 0.05);
    }

    #[test]
    fn hum_and_high_whistles_go_and_the_room_stays() {
        let rate = 48_000u32;
        let x: Vec<i16> = (0..rate as usize * 12)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let s = |f: f64| (2.0 * std::f64::consts::PI * f * t).sin();
                (0.25 * (s(60.0) + s(1_000.0) + s(12_000.0)) * 32_767.0) as i16
            })
            .collect();
        let bed = make_bed(wav(&x, rate, 1)).unwrap();
        let keep = tone_level(&bed, 1_000.0);
        // 60 Hz hum under the 150 Hz edge; 12 kHz would fold to 4 kHz without the resampler's filter.
        assert!(tone_level(&bed, 60.0) < keep * 0.05, "hum {} vs {keep}", tone_level(&bed, 60.0));
        assert!(tone_level(&bed, 4_000.0) < keep * 0.01, "fold {} vs {keep}", tone_level(&bed, 4_000.0));
    }

    #[test]
    fn mp3_and_flac_files_become_beds_and_other_formats_are_refused() {
        use crate::ambience_check::tests::{comment, flac_with, id3, picture};
        const MP3: &[u8] = include_bytes!("../tests/data/ambience/amb.mp3");
        // An MP3 with a cover picture in its ID3 tag and zero padding after it.
        let mut covered = id3(70_000, 69_000);
        covered.extend(vec![0u8; 6_000]);
        covered.extend_from_slice(MP3);
        // A FLAC with a cover picture block, and one with a comment.
        let flac_cover = flac_with(6, &picture(9));
        let flac_tags = flac_with(4, &comment(&[b"TITLE=rain"], None));
        // tests/data/ambience/make_samples.py: the FLAC one is tones at 330 and 990 Hz,
        // the MP3 one (VBR, with a Xing header) 440 Hz over noise.
        let files: [(&str, Vec<u8>, f64); 5] = [
            ("mp3 (VBR)", MP3.to_vec(), 440.0),
            ("mp3 with cover", covered, 440.0),
            ("flac", include_bytes!("../tests/data/ambience/amb.flac").to_vec(), 330.0),
            ("flac with cover", flac_cover, 330.0),
            ("flac with comment", flac_tags, 330.0),
        ];
        assert!(MP3[..512].windows(4).any(|w| w == b"Xing"), "the sample MP3 is VBR");
        for (ext, file, tone) in files {
            let file = Bytes::from(file);
            let bed = make_bed(file.clone()).unwrap_or_else(|e| panic!("{ext}: {e:?}"));
            let secs = bed.len() as f64 / SR;
            // 11 s with 2 s under the end; codecs add a little.
            assert!((8.8..9.4).contains(&secs), "{ext}: {secs} s");
            let level = rms16(&bed);
            println!("{ext}: {} bytes -> {secs:.2} s bed, RMS {level:.1}", file.len());
            assert!((level - REF_RMS).abs() < 12.0, "{ext}: RMS {level}");
            assert!(tone_level(&bed, tone) > 4.0 * tone_level(&bed, 3_000.0), "{ext}: the {tone} Hz tone is gone");
        }
        // M4A (AAC), Ogg Vorbis and Ogg Opus: another format, never decoded.
        let m4a: &[u8] = include_bytes!("../tests/data/ambience/amb.m4a");
        let ogg: &[u8] = include_bytes!("../tests/data/ambience/amb.ogg");
        let opus: &[u8] = include_bytes!("../tests/data/ambience/amb.opus");
        for other in [m4a, ogg, opus] {
            assert_eq!(make_bed(Bytes::from_static(other)), Err(Refused::Format));
        }
        // Three MP3 frames with another format behind them: only the frames are
        // read (too short), the rest is never searched for an M4A or Ogg file.
        let mut at = 0;
        for _ in 0..3 {
            let len = mp3_frame_len(MP3, at);
            at += len;
        }
        for behind in [m4a, ogg, opus] {
            let f = [&MP3[..at], behind].concat();
            assert_eq!(make_bed(Bytes::from(f)), Err(Refused::TooShort));
        }
        // 2 MB of bytes that each look like the start of a 44.1 kHz frame (whose
        // next frame never lines up) after the sound: the reader would read a
        // frame's worth at every one of them; they are cut off before it starts.
        let junk: Vec<u8> = b"\xFF\xFB\x90\x44".repeat(512 * 1024);
        let f = Bytes::from([MP3, &junk].concat());
        let started = std::time::Instant::now();
        let bed = make_bed(f).unwrap();
        assert!((bed.len() as f64 / SR - 9.09).abs() < 0.05, "{}", bed.len());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }

    /// The length of the MP3 frame at `at` (MPEG-2 Layer III, as the sample is).
    fn mp3_frame_len(b: &[u8], at: usize) -> usize {
        let h = &b[at..at + 4];
        assert_eq!((h[0], h[1] & 0xE6), (0xFF, 0xE2), "MPEG Layer III at {at}");
        let v1 = (h[1] >> 3) & 3 == 3;
        let kbps = if v1 { [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320] } else { [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160] }[usize::from(h[2] >> 4)];
        let hz = match (h[1] >> 3) & 3 {
            3 => [44_100, 48_000, 32_000],
            2 => [22_050, 24_000, 16_000],
            _ => [11_025, 12_000, 8_000],
        }[usize::from((h[2] >> 2) & 3)];
        ((if v1 { 144_000 } else { 72_000 }) * kbps / hz + u32::from((h[2] >> 1) & 1)) as usize
    }

    /// The time limit and the packet count stop a file however it is made,
    /// and the upload's one place is let go with the answer.
    #[test]
    fn decoding_stops_at_its_time_and_packet_limits() {
        let file = wav(&room(12.0, 48_000, 2, 9), 48_000, 2);
        let past = Limits { until: std::time::Instant::now(), packets: MAX_PACKETS };
        assert_eq!(bed_within(file.clone(), past), Err(Refused::TooSlow));
        let few = Limits { until: std::time::Instant::now() + DECODE_LIMIT, packets: 3 };
        assert_eq!(bed_within(file.clone(), few), Err(Refused::TooSlow));
        // Packets of the sound alone are counted the same way: an MP3 has hundreds.
        let mp3 = Bytes::from_static(include_bytes!("../tests/data/ambience/amb.mp3"));
        assert_eq!(bed_within(mp3.clone(), few), Err(Refused::TooSlow));
        assert!(bed_within(mp3, Limits::upload()).is_ok());
        // Rates beyond 192 kHz and more than 8 channels are refused before any work.
        let (fast, wide) = (wav(&room(12.0, 384_000, 1, 1), 384_000, 1), wav(&vec![0i16; 16_000 * 12 * 12], 16_000, 12));
        let started = std::time::Instant::now();
        assert_eq!(make_bed(fast), Err(Refused::BadFile));
        assert_eq!(make_bed(wide), Err(Refused::BadFile));
        assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
        // A refused upload lets go of the one place.
        let dir = tmp("busy");
        let lib = Arc::new(AmbienceLibrary::load(&dir, 16_000).with_user_dir(dir.clone()));
        let busy = take_busy(&lib).unwrap();
        assert!(take_busy(&lib).is_none());
        let shelf = lib.user().unwrap();
        assert_eq!(shelf.add("x", wav(&room(12.0, 384_000, 1, 1), 384_000, 1)), Err(Refused::BadFile));
        drop(busy);
        assert!(take_busy(&lib).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn short_long_silent_and_broken_files_are_refused() {
        assert_eq!(make_bed(wav(&room(5.0, 16_000, 1, 1), 16_000, 1)), Err(Refused::TooShort));
        assert_eq!(make_bed(wav(&vec![0i16; 16_000 * 15], 16_000, 1)), Err(Refused::Silent));
        // A 1 kHz buzz far under anything heard (about −84 dBFS) is silence too.
        let buzz: Vec<i16> = (0..16_000 * 15).map(|i| if (i / 8) % 2 == 0 { 2 } else { -2 }).collect();
        assert_eq!(make_bed(wav(&buzz, 16_000, 1)), Err(Refused::Silent));
        assert_eq!(make_bed(Bytes::new()), Err(Refused::Format));
        let junk: Vec<u8> = (0..100_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        assert_eq!(make_bed(Bytes::from(junk)), Err(Refused::Format));
        // The start of an MP3 only: too little sound, or not a file at all.
        let cut = Bytes::from_static(&include_bytes!("../tests/data/ambience/amb.mp3")[..400]);
        assert!(matches!(make_bed(cut), Err(Refused::BadFile | Refused::TooShort)));
        // A WAV that says it holds much more than it does: never read past its end.
        let mut lying = wav(&room(5.0, 16_000, 1, 2), 16_000, 1).to_vec();
        lying[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(make_bed(Bytes::from(lying)), Err(Refused::BadFile | Refused::TooShort)));
        // Exactly 10 s is taken.
        assert!(make_bed(wav(&room(10.0, 8_000, 1, 4), 8_000, 1)).is_ok());
    }

    /// A file that unpacks to more than 10 minutes stops decoding at the limit
    /// (16-bit WAV here; IMA ADPCM packs four times as much in the same size).
    #[test]
    fn decoding_stops_past_ten_minutes() {
        // The length limit alone: a busy test machine can take longer than the
        // upload's decode time ([`DECODE_LIMIT`], tested on its own above), so
        // these decodes get an hour.
        let roomy = || Limits { until: std::time::Instant::now() + std::time::Duration::from_secs(3600), packets: MAX_PACKETS };
        let long = room(MAX_SECS + 5.0, 8_000, 1, 5);
        assert_eq!(bed_within(wav(&long, 8_000, 1), roomy()), Err(Refused::TooLong));
        let pcm: Vec<u8> = long.iter().flat_map(|s| s.to_le_bytes()).collect();
        let packed = crate::adpcm::encode_wav(&pcm, 8_000);
        assert!(packed.len() * 3 < pcm.len());
        assert_eq!(bed_within(Bytes::from(packed), roomy()), Err(Refused::TooLong));
        let ten_min = room(MAX_SECS, 8_000, 1, 6);
        assert!(bed_within(wav(&ten_min, 8_000, 1), roomy()).is_ok());
    }

    #[test]
    fn names_are_kept_as_text_in_every_script() {
        assert_eq!(clean_name("  Rainy \t day\n").unwrap(), "Rainy day");
        for ok in [
            "雨天的咖啡店",
            "カフェの雨音",
            "비 오는 날",
            "Дождь",
            "Βροχή",
            "صوت المطر",
            "קול גשם",
            "बारिश की आवाज़",
            "เสียงฝนตก",
            "ສຽງຝົນ",
            "សំឡេងភ្លៀង",
            "မိုးသံ",
            "🌧️ 👨‍👩‍👧 rain",
            "Cafe\u{301} ../../etc/passwd",
            "می‌خواهم",
        ] {
            assert_eq!(clean_name(ok).as_deref(), Ok(ok), "{ok}");
        }
        // 40 letters as written, whatever their bytes: Devanagari clusters, emoji families.
        assert!(clean_name(&"कि".repeat(40)).is_ok());
        assert!(clean_name(&"कि".repeat(41)).is_err());
        assert!(clean_name(&"👨‍👩‍👧".repeat(40)).is_ok());
        assert!(clean_name(&"雨".repeat(41)).is_err());
        for bad in ["", "   ", "a\u{202E}b", "a\u{200F}b", "a\u{0}b", "a\u{7}b", "\u{FEFF}x", "a\u{2066}b", "a\u{200B}b"] {
            assert_eq!(clean_name(bad), Err(Refused::Name), "{bad:?}");
        }
        assert!(same_name("Café", "CAFÉ") && !same_name("Cafe", "Café"));
    }

    fn shelf_in(dir: &Path) -> Shelf {
        Shelf::open(dir.to_path_buf(), 16_000)
    }

    #[test]
    fn beds_are_kept_listed_read_back_and_deleted() {
        let dir = tmp("shelf");
        let shelf = shelf_in(&dir);
        assert!(shelf.list().is_empty());
        let bed = shelf.add(" Rain ../../x ", wav(&room(11.0, 8_000, 1, 7), 8_000, 1)).unwrap();
        assert!(is_user_kind(&bed.id) && bed.name == "Rain ../../x" && bed.secs == 9, "{bed:?}");
        // Only files named by the id: the name is text inside them.
        let mut files: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, vec![format!("{}.json", bed.id), format!("{}.wav", bed.id)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(dir.clone()), 0o700);
            assert_eq!(mode(dir.join(format!("{}.wav", bed.id))), 0o600);
            assert_eq!(mode(dir.join(format!("{}.json", bed.id))), 0o600);
        }
        let pcm = shelf.pcm(&bed.id).unwrap();
        assert!((pcm.len() as f64 / SR - 9.0).abs() < 0.1, "{}", pcm.len());
        assert!((rms16(&pcm) - REF_RMS).abs() < 40.0, "kept as ADPCM: {}", rms16(&pcm));
        // As the library hands it to a call.
        let lib = AmbienceLibrary::load(&dir, 16_000).with_user_dir(dir.clone());
        assert_eq!(lib.get(&bed.id).map(|p| p.len()), Some(pcm.len()));
        assert!(crate::ambience::valid_kind(&bed.id) && crate::ambience::preview_start_s(&bed.id) == 0);
        // The same name again, in other letters' case: refused.
        assert_eq!(shelf.add("RAIN ../../X", wav(&room(11.0, 8_000, 1, 8), 8_000, 1)), Err(Refused::NameTaken));
        // Read again at the next start.
        assert_eq!(shelf_in(&dir).list(), shelf.list());
        // Leftovers of a crash go; a file that is only half there is left out.
        std::fs::write(dir.join(".user-0123456789abcdef.wav.tmp"), b"x").unwrap();
        std::fs::write(dir.join("user-0123456789abcdef.json"), br#"{"name":"half","secs":9}"#).unwrap();
        std::fs::write(dir.join("user-zz.json"), br#"{"name":"bad id","secs":9}"#).unwrap();
        assert_eq!(shelf_in(&dir).list(), shelf.list());
        assert!(!dir.join(".user-0123456789abcdef.wav.tmp").exists());
        // Deleted: the files go, the next time finds nothing.
        assert_eq!(shelf.remove(&bed.id), Ok(true));
        assert_eq!(shelf.remove(&bed.id), Ok(false));
        assert_eq!(shelf.remove("../../etc/passwd"), Ok(false));
        assert!(shelf.pcm(&bed.id).is_none() && !dir.join(format!("{}.wav", bed.id)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn at_most_ten_beds() {
        let dir = tmp("full");
        let shelf = shelf_in(&dir);
        for i in 0..MAX_BEDS {
            shelf.add(&format!("Room {i}"), wav(&room(10.5, 8_000, 1, 20 + i as u32), 8_000, 1)).unwrap();
        }
        assert_eq!(shelf.list().len(), MAX_BEDS);
        assert_eq!(shelf.room_for("One more"), Err(Refused::Full));
        assert_eq!(shelf.add("One more", wav(&room(10.5, 8_000, 1, 99), 8_000, 1)), Err(Refused::Full));
        let first = shelf.list()[0].clone();
        assert_eq!(first.name, "Room 0");
        shelf.remove(&first.id).unwrap();
        assert!(shelf.room_for("One more").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct Console {
        state: CallsState,
        password: String,
    }

    impl Console {
        fn new(root: &Path) -> Self {
            let mut state = crate::calls_http::tests::quick_state(root);
            let password = format!("amb-{}", uuid::Uuid::new_v4().simple());
            state.settings.calls_ui_token = password.clone();
            state.ambience = Arc::new(AmbienceLibrary::load(root, 16_000).with_user_dir(root.join("ambience")));
            state.settings_store.attach_ambience(state.ambience.clone());
            Self { state, password }
        }

        async fn send(&self, signed_in: bool, method: &str, target: &str, kind: &str, body: Vec<u8>) -> (u16, Value, Vec<u8>) {
            let token = if signed_in { crate::settings_store::active_ui_token(&self.password) } else { String::new() };
            let headers = if kind.is_empty() { vec![] } else { vec![("content-type".to_string(), kind.to_string())] };
            let r: LocalResponse = dispatch_local(
                crate::calls_http::router(self.state.clone()),
                &token,
                LocalRequest { method: method.into(), target: target.into(), headers, body },
            )
            .await;
            let v = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
            (r.status, v, r.body)
        }
    }

    #[tokio::test]
    async fn the_console_uploads_lists_previews_and_deletes_with_its_password_only() {
        let root = tmp("http");
        std::fs::create_dir_all(&root).unwrap();
        let c = Console::new(&root);
        let file = wav(&room(12.0, 22_050, 2, 11), 22_050, 2).to_vec();
        let up = "/api/ambience/upload?name=%E9%9B%A8%E5%A4%A9&ext=wav";

        // Not signed in: nothing listed, taken, played or deleted.
        assert_eq!(c.send(false, "GET", "/api/ambience", "", vec![]).await.0, 401);
        assert_eq!(c.send(false, "POST", up, "application/octet-stream", file.clone()).await.0, 401);
        assert_eq!(c.send(false, "POST", "/api/ambience/delete", "application/json", br#"{"id":"user-0123456789abcdef"}"#.to_vec()).await.0, 401);
        // A form from another page cannot send it.
        let (s, v, _) = c.send(true, "POST", up, "text/plain", file.clone()).await;
        assert_eq!((s, v["code"].as_str()), (400, Some("bad_request")));
        let (s, v, _) = c.send(true, "POST", up, "multipart/form-data; boundary=x", file.clone()).await;
        assert_eq!((s, v["code"].as_str()), (400, Some("bad_request")));
        // Too big: refused from its length, before it is read.
        let (s, v, _) = c.send(true, "POST", up, "application/octet-stream", vec![0u8; MAX_UPLOAD_BYTES + 1]).await;
        assert_eq!((s, v["code"].as_str()), (413, Some("amb_too_big")));
        // No name, a bad one.
        let (s, v, _) = c.send(true, "POST", "/api/ambience/upload", "application/octet-stream", file.clone()).await;
        assert_eq!((s, v["code"].as_str()), (400, Some("amb_name")));
        // One at a time.
        let busy = take_busy(&c.state.ambience).unwrap();
        let (s, v, _) = c.send(true, "POST", up, "audio/wav", file.clone()).await;
        assert_eq!((s, v["code"].as_str()), (409, Some("amb_busy")));
        assert!(take_busy(&c.state.ambience).is_none());
        drop(busy);
        // Not audio.
        let (s, v, _) = c.send(true, "POST", up, "application/octet-stream", b"hello, not a sound".to_vec()).await;
        assert_eq!((s, v["code"].as_str()), (400, Some("amb_format")));

        // Taken: listed by its name in the menu data, ready to try.
        let (s, v, _) = c.send(true, "POST", up, "audio/wav", file.clone()).await;
        assert_eq!(s, 200, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        assert!(is_user_kind(&id));
        assert_eq!(v["settings"]["ambience_user"][0]["name"], "雨天");
        assert_eq!(v["settings"]["ambience_user"][0]["id"], id.as_str());
        assert_eq!(v["settings"]["ambience_user_max"], MAX_BEDS);
        assert_eq!(v["settings"]["ambience_kinds"], json!(crate::ambience::KINDS));
        let (s, v, _) = c.send(true, "POST", up, "audio/wav", file.clone()).await;
        assert_eq!((s, v["code"].as_str()), (409, Some("amb_name_taken")));
        let preview = format!("/api/preview?voice=none&ambience={id}&level=2");
        let (s, _, body) = c.send(true, "GET", &preview, "", vec![]).await;
        assert_eq!(s, 200);
        assert_eq!(&body[..4], b"RIFF");
        assert_eq!(c.send(false, "GET", &preview, "", vec![]).await.0, 401);

        // Chosen, then deleted: the setting goes back to off and the preview has nothing to play.
        let rt = c.state.settings_store.apply_patch(&json!({"ambience_kind": id})).unwrap();
        assert_eq!(rt.ambience_kind, id);
        let (s, v, _) = c.send(true, "POST", "/api/ambience/delete", "application/json", json!({"id": id}).to_string().into_bytes()).await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(c.state.settings_store.snapshot().ambience_kind, "off");
        assert_eq!(v["settings"]["ambience_kind"], "off");
        assert_eq!(v["settings"]["ambience_user"], json!([]));
        let (s, v, _) = c.send(true, "GET", &preview, "", vec![]).await;
        assert_eq!((s, v["code"].as_str()), (404, Some("background_missing")));
        let (s, _, _) = c.send(true, "POST", "/api/ambience/delete", "application/json", json!({"id": id}).to_string().into_bytes()).await;
        assert_eq!(s, 404);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A setting that names an uploaded bed that is not here (restored from a
    /// backup made elsewhere) reads as off, and is set to off at start-up.
    #[test]
    fn a_setting_for_a_bed_that_is_not_here_is_off() {
        let root = tmp("gone");
        std::fs::create_dir_all(&root).unwrap();
        let c = Console::new(&root);
        let store = &c.state.settings_store;
        let rt = store.apply_patch(&json!({"ambience_kind": "user-0123456789abcdef"})).unwrap();
        assert_eq!(rt.ambience_kind, "user-0123456789abcdef");
        assert_eq!(store.masked_json()["ambience_kind"], "off");
        assert_eq!(store.apply_patch(&json!({"ambience_kind": "user-../../x"})).unwrap().ambience_kind, "off");
        store.apply_patch(&json!({"ambience_kind": "user-0123456789abcdef"})).unwrap();
        settle_setting(store, &c.state.ambience);
        assert_eq!(store.snapshot().ambience_kind, "off");
        // A built-in one is left alone.
        store.apply_patch(&json!({"ambience_kind": "office"})).unwrap();
        settle_setting(store, &c.state.ambience);
        assert_eq!(store.snapshot().ambience_kind, "office");
        let _ = std::fs::remove_dir_all(&root);
    }
}
