// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Background sound (ambience): a looped room ambience — office, home or
//! street — under the AI's voice, so the caller hears a place, not a studio.
//!
//! Phones whose capture returns our own playback (Pixel 7/7a) only get the bed
//! while the AI talks (the uplink is masked then) and it fades out after each
//! phrase, like a phone's noise suppression; otherwise Gemini would hear the
//! bed as the caller. Echo-free phones (Pixel 9, per the call's echo check)
//! keep it running through the pauses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use tracing::{info, warn};

/// Bed files `ambience_<kind>.wav` in the assets dir: 150 Hz–7 kHz, end
/// crossfaded into the start, RMS normalized to [`BED_REF_DBFS`]. The first
/// three are everyday places; the rest are more unusual ones.
pub const KINDS: [&str; 12] = [
    "office",
    "home",
    "street",
    "hospital",
    "ambulance",
    "typhoon",
    "storm",
    "construction",
    "mrt",
    "nightmarket",
    "firecrackers",
    "car",
];
pub(crate) const BED_REF_DBFS: f32 = -30.0;
/// A pause in the AI's voice for the voice-following bed (≈ −47 dBFS).
const GATE_RMS: f32 = 150.0;
/// Voice-following bed falls over this after the voice stops.
const GATE_RELEASE_MS: f32 = 250.0;
/// The always-on bed fades in over this when it starts.
const FADE_IN_MS: f32 = 400.0;

/// A bed the owner uploaded ([`crate::ambience_user`]): `user-` and 16 hex digits.
pub fn is_user_kind(kind: &str) -> bool {
    kind.len() == 21 && kind.starts_with("user-") && kind[5..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn valid_kind(kind: &str) -> bool {
    KINDS.contains(&kind) || is_user_kind(kind)
}

/// Where the settings page's preview starts in a bed: just before its signature
/// sound (the loop drops the first 2 s). An uploaded bed from its start.
pub fn preview_start_s(kind: &str) -> usize {
    match kind {
        "hospital" => 46,     // "ding-dong" chime at ~50 s
        "ambulance" => 14,    // the close pass peaks at ~22 s
        "firecrackers" => 59, // a string goes off at ~62 s
        "car" => 14,          // indicator from ~16 s
        k if is_user_kind(k) => 0,
        _ => 20,
    }
}

/// Bed RMS for the level setting 1 low / 2 medium / 3 high (AI voice ≈ −16 dBFS).
pub fn level_dbfs(level: u32) -> f32 {
    match level {
        1 => -50.0,
        3 => -38.0,
        _ => -44.0,
    }
}

pub fn level_gain(level: u32) -> f32 {
    10f32.powf((level_dbfs(level) - BED_REF_DBFS) / 20.0)
}

/// Beds decoded once at start-up (16 kHz mono samples), and the owner's
/// uploaded ones, read when they are used.
#[derive(Default)]
pub struct AmbienceLibrary {
    beds: HashMap<&'static str, Arc<Vec<i16>>>,
    sample_rate: u32,
    user: Option<crate::ambience_user::Shelf>,
}

impl AmbienceLibrary {
    /// With the beds the owner uploads, kept in `dir`.
    pub fn with_user_dir(mut self, dir: PathBuf) -> Self {
        self.user = Some(crate::ambience_user::Shelf::open(dir, self.sample_rate));
        self
    }

    pub fn user(&self) -> Option<&crate::ambience_user::Shelf> {
        self.user.as_ref()
    }

    pub fn load(dir: &Path, sample_rate: u32) -> Self {
        let mut beds = HashMap::new();
        for kind in KINDS {
            let path = dir.join(format!("ambience_{kind}.wav"));
            if !path.is_file() {
                continue;
            }
            match read_bed(&path, sample_rate) {
                Ok(pcm) if pcm.len() >= sample_rate as usize * 2 * 5 => {
                    let samples: Vec<i16> = pcm
                        .chunks_exact(2)
                        .map(|b| i16::from_le_bytes([b[0], b[1]]))
                        .collect();
                    info!(
                        "ambience bed loaded kind={kind} secs={}",
                        samples.len() / sample_rate.max(1) as usize
                    );
                    beds.insert(kind, Arc::new(samples));
                }
                Ok(_) => warn!("ambience bed too short kind={kind} path={}", path.display()),
                Err(e) => warn!("ambience bed unavailable kind={kind}: {e:#}"),
            }
        }
        Self { beds, sample_rate, user: None }
    }

    pub fn get(&self, kind: &str) -> Option<Arc<Vec<i16>>> {
        if is_user_kind(kind) {
            return self.user.as_ref()?.pcm(kind);
        }
        self.beds.get(kind).cloned()
    }

    pub fn loaded(&self) -> Vec<&'static str> {
        KINDS
            .iter()
            .copied()
            .filter(|k| self.beds.contains_key(k))
            .collect()
    }
}

/// One bed file as s16le mono at `sample_rate`. Beds ship as IMA ADPCM WAV;
/// plain 16-bit PCM WAV still works. Anything else goes to the generic decoder.
pub(crate) fn read_bed(path: &Path, sample_rate: u32) -> Result<Vec<u8>> {
    if let Ok((rate, pcm)) = std::fs::read(path)
        .map_err(anyhow::Error::from)
        .and_then(|file| crate::adpcm::decode_wav(&file))
    {
        return Ok(if rate == sample_rate {
            pcm
        } else {
            crate::hold_music::resample_s16le_mono_pub(&pcm, rate, sample_rate)
        });
    }
    crate::hold_music::decode_audio_to_pcm16(path, sample_rate)
}

fn rms_s16le(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = pcm
        .chunks_exact(2)
        .map(|b| {
            let s = f64::from(i16::from_le_bytes([b[0], b[1]]));
            s * s
        })
        .sum();
    (sum / n as f64).sqrt() as f32
}

/// One call's bed: loop position and envelope carry across frames, so the room
/// sounds continuous under speech, in pauses and across segments.
pub struct AmbienceMixer {
    bed: Arc<Vec<i16>>,
    pos: usize,
    gain: f32,
    env: f32,
    sample_rate: u32,
}

impl AmbienceMixer {
    pub fn new(bed: Arc<Vec<i16>>, gain: f32, start: usize, sample_rate: u32) -> Self {
        let pos = if bed.is_empty() { 0 } else { start % bed.len() };
        Self {
            bed,
            pos,
            gain,
            env: 0.0,
            sample_rate: sample_rate.max(8000),
        }
    }

    pub fn env(&self) -> f32 {
        self.env
    }

    fn frame_ms(&self, bytes: usize) -> f32 {
        (bytes / 2) as f32 * 1000.0 / self.sample_rate as f32
    }

    /// Envelope at the end of a `ms` frame heading for `target` (rise over `rise_ms`).
    fn step(&self, target: f32, ms: f32, rise_ms: f32) -> f32 {
        if target > self.env {
            (self.env + ms / rise_ms.max(1.0)).min(target)
        } else {
            (self.env - ms / GATE_RELEASE_MS).max(target)
        }
    }

    /// Add the bed into s16le `pcm`, envelope ramping from its current value to `to`.
    fn add(&mut self, pcm: &mut [u8], to: f32) {
        let n = pcm.len() / 2;
        if n == 0 || self.bed.is_empty() {
            self.env = to;
            return;
        }
        let from = self.env;
        for i in 0..n {
            let e = from + (to - from) * (i as f32 + 1.0) / n as f32;
            let b = f32::from(self.bed[self.pos]) * self.gain * e;
            self.pos += 1;
            if self.pos >= self.bed.len() {
                self.pos = 0;
            }
            let s = f32::from(i16::from_le_bytes([pcm[2 * i], pcm[2 * i + 1]])) + b;
            let v = s.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            pcm[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        self.env = to;
    }

    /// Bed under one frame of the AI's voice. `continuous` (echo-free phone): the
    /// bed stays at full level; otherwise it follows the voice — up within the
    /// frame when the AI speaks, down over ~250 ms in its pauses.
    pub fn mix_under(&mut self, pcm: &mut [u8], continuous: bool) {
        let ms = self.frame_ms(pcm.len());
        let (target, rise) = if continuous {
            (1.0, FADE_IN_MS)
        } else if rms_s16le(pcm) >= GATE_RMS {
            (1.0, ms)
        } else {
            (0.0, ms)
        };
        let to = self.step(target, ms, rise);
        self.add(pcm, to);
    }

    /// Bed-only frame of `bytes` (no voice): 1.0 keeps the room going in a pause,
    /// 0.0 fades it out.
    pub fn bed_frame(&mut self, bytes: usize, target: f32) -> Vec<u8> {
        let mut pcm = vec![0u8; bytes & !1];
        let ms = self.frame_ms(pcm.len());
        let to = self.step(target, ms, FADE_IN_MS);
        self.add(&mut pcm, to);
        pcm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: i16, samples: usize) -> Vec<u8> {
        (0..samples)
            .flat_map(|i| (if i % 2 == 0 { amp } else { -amp }).to_le_bytes())
            .collect()
    }

    fn bed(amp: i16) -> Arc<Vec<i16>> {
        Arc::new((0..16_000).map(|i| if i % 2 == 0 { amp } else { -amp }).collect())
    }

    #[test]
    fn levels_sit_well_under_the_voice() {
        assert!((level_gain(2) - 0.2).abs() < 0.01); // -44 dBFS from the -30 reference
        assert!(level_gain(1) < level_gain(2) && level_gain(2) < level_gain(3));
        assert_eq!(level_dbfs(0), level_dbfs(2));
        assert!(valid_kind("office") && !valid_kind("cafe"));
        assert!(valid_kind("hospital") && valid_kind("ambulance") && !valid_kind("../office"));
    }

    #[test]
    fn every_kind_has_its_bed_in_the_repo() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for kind in KINDS {
            assert!(dir.join(format!("ambience_{kind}.wav")).is_file(), "{kind}");
        }
        let lib = AmbienceLibrary::load(&dir, 16_000);
        assert_eq!(lib.loaded(), KINDS.to_vec());
    }

    #[test]
    fn voice_following_bed_opens_with_speech_and_fades_in_pauses() {
        let mut m = AmbienceMixer::new(bed(1000), 1.0, 0, 16_000);
        let mut speech = tone(5000, 640);
        m.mix_under(&mut speech, false);
        assert_eq!(m.env(), 1.0);
        assert!(rms_s16le(&speech) > 5000.0);
        // Pause: down over ~250 ms (6–7 frames of 40 ms), not at once.
        let mut quiet = vec![0u8; 1280];
        m.mix_under(&mut quiet, false);
        assert!(m.env() > 0.8 && m.env() < 1.0);
        assert!(rms_s16le(&quiet) > 100.0);
        for _ in 0..7 {
            let mut q = vec![0u8; 1280];
            m.mix_under(&mut q, false);
        }
        assert_eq!(m.env(), 0.0);
        let mut q = vec![0u8; 1280];
        m.mix_under(&mut q, false);
        assert_eq!(rms_s16le(&q), 0.0);
    }

    #[test]
    fn continuous_bed_fades_in_and_keeps_running_in_pauses() {
        let mut m = AmbienceMixer::new(bed(1000), 0.5, 123, 16_000);
        let first = m.bed_frame(1280, 1.0);
        assert!(m.env() > 0.0 && m.env() < 0.2);
        assert!(rms_s16le(&first) < 60.0);
        for _ in 0..10 {
            m.bed_frame(1280, 1.0);
        }
        assert_eq!(m.env(), 1.0);
        let steady = m.bed_frame(1280, 1.0);
        assert!((rms_s16le(&steady) - 500.0).abs() < 5.0);
        // Under speech it stays at full level whatever the voice does.
        let mut quiet = vec![0u8; 1280];
        m.mix_under(&mut quiet, true);
        assert_eq!(m.env(), 1.0);
        // Loops past the end of the bed without a gap.
        for _ in 0..30 {
            assert!(rms_s16le(&m.bed_frame(1280, 1.0)) > 400.0);
        }
    }

    /// Room-tone-like test signal: low-passed pseudo-random noise with a slow swell.
    fn noisy_bed(samples: usize) -> Vec<i16> {
        let (mut seed, mut lp) = (12_345u32, 0f64);
        (0..samples)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let white = f64::from((seed >> 16) as i16);
                lp += 0.3 * (white - lp);
                let swell = 0.6 + 0.4 * (i as f64 / 16_000.0 * 0.7).sin();
                (lp * 0.2 * swell) as i16
            })
            .collect()
    }

    fn snr_db(src: &[i16], back: &[i16]) -> f64 {
        let (sig, err) = src.iter().zip(back).fold((0f64, 0f64), |(s, e), (a, b)| {
            (s + f64::from(*a).powi(2), e + (f64::from(*a) - f64::from(*b)).powi(2))
        });
        10.0 * (sig / err.max(1.0)).log10()
    }

    fn s16(pcm: &[u8]) -> Vec<i16> {
        pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    #[test]
    fn beds_load_from_adpcm_and_from_plain_pcm() {
        let src = noisy_bed(16_000 * 8 + 123); // not a whole number of ADPCM blocks
        let pcm: Vec<u8> = src.iter().flat_map(|s| s.to_le_bytes()).collect();
        let dir = std::env::temp_dir().join(format!("bageo-ambience-fmt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (plain, packed) = (dir.join("ambience_office.wav"), dir.join("ambience_home.wav"));
        std::fs::write(&plain, crate::calls::wav_from_pcm(&pcm, 16_000, 1)).unwrap();
        let adpcm = crate::adpcm::encode_wav(&pcm, 16_000);
        std::fs::write(&packed, &adpcm).unwrap();
        let lib = AmbienceLibrary::load(&dir, 16_000);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(lib.loaded(), vec!["office", "home"]);
        let (a, b) = (lib.get("office").unwrap(), lib.get("home").unwrap());
        assert_eq!(a.len(), src.len());
        assert_eq!(b.len(), src.len(), "same number of samples after ADPCM");
        assert_eq!(*a, src, "plain PCM is read back untouched");
        let snr = snr_db(&src, &b);
        println!("ADPCM bed: {} -> {} bytes, SNR {snr:.1} dB", pcm.len(), adpcm.len());
        assert!(snr > 20.0, "SNR {snr:.1} dB");
        assert!(adpcm.len() * 3 < pcm.len());
    }

    /// One-off converter, run by hand: turns the plain-PCM beds in `BED_SRC_DIR`
    /// into IMA ADPCM WAV files of the same names in `BED_OUT_DIR`.
    /// `cargo test -p agent convert_beds_to_adpcm -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn convert_beds_to_adpcm() {
        let src_dir = std::path::PathBuf::from(std::env::var("BED_SRC_DIR").expect("BED_SRC_DIR"));
        let out_dir = std::path::PathBuf::from(std::env::var("BED_OUT_DIR").expect("BED_OUT_DIR"));
        std::fs::create_dir_all(&out_dir).unwrap();
        let (mut before, mut after) = (0usize, 0usize);
        for kind in KINDS {
            let name = format!("ambience_{kind}.wav");
            let file = std::fs::read(src_dir.join(&name)).unwrap();
            let (rate, pcm) = crate::adpcm::decode_wav(&file).unwrap();
            assert_eq!(rate, 16_000, "{name}");
            let packed = crate::adpcm::encode_wav(&pcm, rate);
            let (rate2, back) = crate::adpcm::decode_wav(&packed).unwrap();
            assert_eq!((rate2, back.len()), (rate, pcm.len()), "{name}: same sample count");
            let (src, back) = (s16(&pcm), s16(&back));
            let rms_err = (src.iter().zip(&back).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum::<f64>()
                / src.len() as f64)
                .sqrt();
            println!(
                "{name}: {} -> {} bytes, {} samples, SNR {:.1} dB, RMS error {rms_err:.1}",
                file.len(),
                packed.len(),
                src.len(),
                snr_db(&src, &back)
            );
            std::fs::write(out_dir.join(&name), &packed).unwrap();
            before += file.len();
            after += packed.len();
        }
        println!("total: {before} -> {after} bytes");
    }
}
