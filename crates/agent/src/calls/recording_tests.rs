// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Streamed recording: the spooled tracks and the piecewise seal give what the
//! whole-track version gave, sample for sample ([`legacy`] is that version as it
//! was); spool folders are cleaned up; FLAC files decode to the same samples.

use super::tests::{seal_at, tone_s16le, test_call, Sealed};
use super::*;

/// The recording code as it was before streamed recording (whole tracks in
/// memory, one seal over them), kept verbatim as the reference.
mod legacy {
    use super::super::{pcm_rms_s16le, stream_start};

    pub fn ensure_len(buf: &mut Vec<u8>, len: usize, cap: usize) {
        let target = len.min(cap);
        if buf.len() < target {
            buf.resize(target, 0);
        }
    }

    pub fn place_stream(buf: &mut Vec<u8>, pcm: &[u8], sample_rate: u32, now: usize, cap: usize, cursor: &mut usize) {
        if pcm.is_empty() {
            return;
        }
        let n = pcm.len() & !1;
        if n == 0 {
            return;
        }
        let start = stream_start(n, now, sample_rate, *cursor).min(cap);
        let end = start.saturating_add(n).min(cap);
        if start >= cap || start >= end {
            return;
        }
        ensure_len(buf, end, cap);
        buf[start..end].copy_from_slice(&pcm[..end - start]);
        *cursor = end;
    }

    pub fn truncate_stream(buf: &mut [u8], cursor: &mut usize, pos: usize) {
        if *cursor <= pos {
            return;
        }
        let end = (*cursor).min(buf.len());
        if pos < end {
            buf[pos..end].fill(0);
        }
        *cursor = pos;
    }

    const ECHO_FLOOR_GAIN: f32 = 0.0;

    pub fn suppress_echo_s16le(remote: &[u8], tts: &[u8], sample_rate: u32) -> Vec<u8> {
        let f = (sample_rate as usize / 100).max(1); // samples per 10 ms frame
        let rs: Vec<f32> = remote
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32)
            .collect();
        let ts: Vec<f32> = tts
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32)
            .collect();
        let n = rs.len().min(ts.len()) / f;
        if n < 20 {
            return remote.to_vec();
        }
        let energy = |x: &[f32], i: usize| -> f32 {
            let s = &x[i * f..(i + 1) * f];
            s.iter().map(|v| v * v).sum::<f32>() / f as f32
        };
        let er: Vec<f32> = (0..n).map(|i| energy(&rs, i)).collect();
        let et: Vec<f32> = (0..n).map(|i| energy(&ts, i)).collect();
        if et.iter().all(|e| *e < 300.0 * 300.0) {
            return remote.to_vec(); // no system audio played → nothing to remove
        }

        // 1) delay (frames) by envelope correlation.
        let lr: Vec<f32> = er.iter().map(|e| (e + 1e3).ln()).collect();
        let lt: Vec<f32> = et.iter().map(|e| (e + 1e3).ln()).collect();
        let corr = |a: &[f32], b: &[f32]| -> f32 {
            let m = a.len() as f32;
            let (ma, mb) = (a.iter().sum::<f32>() / m, b.iter().sum::<f32>() / m);
            let (mut num, mut va, mut vb) = (0f32, 0f32, 0f32);
            for (x, y) in a.iter().zip(b) {
                num += (x - ma) * (y - mb);
                va += (x - ma) * (x - ma);
                vb += (y - mb) * (y - mb);
            }
            if va <= 1e-9 || vb <= 1e-9 {
                -2.0
            } else {
                num / (va.sqrt() * vb.sqrt())
            }
        };
        let mut delay = 20usize;
        let mut best = -2f32;
        for k in 0..=40usize.min(n - 1) {
            let c = corr(&lt[..n - k], &lr[k..]);
            if c > best {
                best = c;
                delay = k;
            }
        }

        // 2) echo path gain (median ratio over frames where the delayed reference is loud).
        let mut ratios: Vec<f32> = (delay..n)
            .filter(|&i| et[i - delay] > 300.0 * 300.0)
            .map(|i| er[i] / et[i - delay].max(1.0))
            .collect();
        let path_gain = if ratios.len() > 20 {
            ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            ratios[ratios.len() / 2].clamp(0.05, 4.0)
        } else {
            1.0
        };

        // 3) per-frame gain from expected echo (delayed reference smeared −2..+6 frames).
        let mut target = vec![1f32; n];
        for (i, t) in target.iter_mut().enumerate() {
            let mut ref_e = 0f32;
            for k in -6i64..=10 {
                let j = i as i64 - delay as i64 - k;
                if j >= 0 && (j as usize) < n {
                    ref_e = ref_e.max(et[j as usize]);
                }
            }
            let expected = ref_e * path_gain;
            if expected > 120.0 * 120.0 {
                let ratio = er[i] / expected.max(1.0);
                let open = ((ratio - 4.0) / 8.0).clamp(0.0, 1.0);
                *t = ECHO_FLOOR_GAIN + (1.0 - ECHO_FLOOR_GAIN) * open;
            }
        }
        let mut out = Vec::with_capacity(remote.len());
        let mut cur = 1f32;
        let mut prev = 1f32;
        for i in 0..n {
            cur = if target[i] < cur {
                target[i]
            } else {
                cur + (target[i] - cur) * 0.25
            };
            for s in 0..f {
                let g = prev + (cur - prev) * (s as f32 / f as f32);
                let v = (rs[i * f + s] * g).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
            prev = cur;
        }
        out.extend_from_slice(&remote[(n * f * 2).min(remote.len())..]);
        out
    }

    pub fn normalize_caller_s16le(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
        let f = ((sample_rate as usize / 50).max(1)) * 2; // 20 ms frames (bytes)
        let mut speech: Vec<f32> = pcm
            .chunks(f)
            .filter(|c| c.len() == f)
            .map(pcm_rms_s16le)
            .filter(|r| *r >= 40.0)
            .collect();
        if speech.len() < 10 {
            return pcm.to_vec();
        }
        speech.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p80 = speech[speech.len() * 8 / 10].max(1.0);
        let gain = (3200.0 / p80).clamp(1.0, 16.0);
        if gain < 1.2 {
            return pcm.to_vec();
        }
        let mut out = Vec::with_capacity(pcm.len());
        for c in pcm.chunks_exact(2) {
            let v = (i16::from_le_bytes([c[0], c[1]]) as f32 * gain)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        peak_limit_down_s16le(&mut out, 0.89);
        out
    }

    pub fn mix_s16le_add(dst: &mut [u8], src: &[u8]) {
        let n = dst.len().min(src.len()) & !1;
        for i in (0..n).step_by(2) {
            let a = i16::from_le_bytes([dst[i], dst[i + 1]]) as i32;
            let b = i16::from_le_bytes([src[i], src[i + 1]]) as i32;
            let sum = (a + b).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            let bytes = sum.to_le_bytes();
            dst[i] = bytes[0];
            dst[i + 1] = bytes[1];
        }
    }

    pub fn peak_limit_down_s16le(pcm: &mut [u8], target_peak: f32) -> f32 {
        let n = pcm.len() & !1;
        if n < 2 {
            return 1.0;
        }
        let mut peak = 0i32;
        for i in (0..n).step_by(2) {
            let a = (i16::from_le_bytes([pcm[i], pcm[i + 1]]) as i32).abs();
            if a > peak {
                peak = a;
            }
        }
        if peak < 64 {
            return 1.0;
        }
        let target = target_peak.clamp(0.05, 0.99) * i16::MAX as f32;
        if peak as f32 <= target {
            return 1.0;
        }
        let gain = target / peak as f32;
        for i in (0..n).step_by(2) {
            let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f32 * gain;
            let out = s.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
            let b = out.to_le_bytes();
            pcm[i] = b[0];
            pcm[i + 1] = b[1];
        }
        gain
    }

    pub fn build_listen_mix_opts(remote: &[u8], tts: &[u8], sample_rate: u32, duck: bool) -> Vec<u8> {
        let n = remote.len().max(tts.len()) & !1;
        if n < 2 {
            return Vec::new();
        }
        let win = ((sample_rate.max(1) as usize / 50) * 2).max(2); // 20 ms
        let mut out = vec![0u8; n];
        let mut i = 0usize;
        while i < n {
            let e = (i + win).min(n);
            let t_slice = if i < tts.len() { &tts[i..e.min(tts.len())] } else { &[] };
            let r_slice = if i < remote.len() { &remote[i..e.min(remote.len())] } else { &[] };
            let t_rms = if t_slice.len() >= 4 { pcm_rms_s16le(t_slice) } else { 0.0 };
            let duck = if duck && t_rms >= 400.0 { 0.12 } else { 1.0 };
            let span = e - i;
            let mut off = 0usize;
            while off + 1 < span {
                let t = if off + 1 < t_slice.len() {
                    i16::from_le_bytes([t_slice[off], t_slice[off + 1]]) as i32
                } else {
                    0
                };
                let r = if off + 1 < r_slice.len() {
                    i16::from_le_bytes([r_slice[off], r_slice[off + 1]]) as i32
                } else {
                    0
                };
                let mixed = t + ((r as f32) * duck).round() as i32;
                let v = mixed.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                let b = v.to_le_bytes();
                out[i + off] = b[0];
                out[i + off + 1] = b[1];
                off += 2;
            }
            i = e;
        }
        peak_limit_down_s16le(&mut out, 0.89);
        out
    }

    /// The tracks of a call as the old `ActiveCall` held them.
    #[derive(Clone, Default)]
    pub struct Old {
        pub sample_rate: u32,
        pub cap: usize,
        pub record_tts: bool,
        pub echo_free: Option<bool>,
        pub remote_mix: Vec<u8>,
        pub tts_mix: Vec<u8>,
        pub bed_mix: Vec<u8>,
        pub mix: Vec<u8>,
        pub ai_remote_pcm: Vec<u8>,
        pub ai_seg_start: Option<usize>,
        pub ai_seg_end: Option<usize>,
    }

    impl Old {
        /// `seal_timeline` with the clock at `elapsed` (bytes).
        pub fn seal_timeline(&mut self, elapsed: usize) {
            let cap = self.cap;
            let end = elapsed.min(cap);
            ensure_len(&mut self.remote_mix, end, cap);
            if self.record_tts {
                ensure_len(&mut self.tts_mix, end, cap);
            }
            let echo_free = self.echo_free == Some(true);
            if !self.tts_mix.is_empty() && !echo_free {
                self.remote_mix = suppress_echo_s16le(&self.remote_mix, &self.tts_mix, self.sample_rate);
            }
            self.remote_mix = normalize_caller_s16le(&self.remote_mix, self.sample_rate);
            if let Some(start) = self.ai_seg_start {
                let end = self.ai_seg_end.unwrap_or(self.remote_mix.len()).min(self.remote_mix.len());
                if start < end {
                    self.ai_remote_pcm = self.remote_mix[start & !1..end & !1].to_vec();
                }
            }
            if self.record_tts && !self.bed_mix.is_empty() {
                let n = self.bed_mix.len().min(cap) & !1;
                ensure_len(&mut self.tts_mix, n, cap);
                let n = n.min(self.tts_mix.len());
                mix_s16le_add(&mut self.tts_mix[..n], &self.bed_mix[..n]);
            }
            self.bed_mix = Vec::new();
            let mix_tts: &[u8] = if self.record_tts { &self.tts_mix } else { &[] };
            self.mix = build_listen_mix_opts(&self.remote_mix, mix_tts, self.sample_rate, !echo_free);
            if self.mix.len() > cap {
                self.mix.truncate(cap & !1);
            }
            peak_limit_down_s16le(&mut self.remote_mix, 0.89);
            peak_limit_down_s16le(&mut self.tts_mix, 0.89);
            peak_limit_down_s16le(&mut self.mix, 0.89);
            if !self.record_tts {
                self.tts_mix = Vec::new();
            }
        }

        /// What `finalize` wrote: the mix, `_tts`, `_remote` and `_ai` (empty: no file).
        pub fn files(&self) -> [Vec<u8>; 4] {
            let sr = self.sample_rate as usize;
            [
                self.mix.clone(),
                if self.record_tts { self.tts_mix.clone() } else { Vec::new() },
                self.remote_mix.clone(),
                if self.ai_remote_pcm.len() >= sr { self.ai_remote_pcm.clone() } else { Vec::new() },
            ]
        }
    }
}

fn temp_root(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("bageo-rec-{tag}-{}", Uuid::new_v4().simple()))
}

/// xorshift: the same "random" audio on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn noise(&mut self, amp: i32) -> i32 {
        (self.below(2 * amp as u64 + 1) as i32) - amp
    }
}

/// Talk-like audio: voiced syllables at `level` RMS-ish in turns of a few
/// seconds, with pauses (16 kHz, `secs` long).
fn talk(rng: &mut Rng, secs: f32, level: f32, on_from: f32) -> Vec<i16> {
    let n = (secs * 16_000.0) as usize;
    let mut out = vec![0i16; n];
    let mut t = (on_from * 16_000.0) as usize;
    while t < n {
        let len = 16_000 + rng.below(48_000) as usize;
        let f0 = 110.0 + rng.below(160) as f32;
        for (k, o) in out[t..(t + len).min(n)].iter_mut().enumerate() {
            let x = k as f32 / 16_000.0;
            let env = (x * 4.0 * std::f32::consts::TAU).sin().abs();
            let v = ((x * f0 * std::f32::consts::TAU).sin() + 0.4 * (x * f0 * 3.1 * std::f32::consts::TAU).sin()) * level * env * 1.4;
            *o = (v as i32 + rng.noise(3)).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
        t += len + 16_000 + rng.below(64_000) as usize;
    }
    out
}

fn bytes(s: &[i16]) -> Vec<u8> {
    s.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One test call's tracks and settings, as both versions take them.
#[derive(Clone)]
struct Case {
    name: &'static str,
    remote: Vec<u8>,
    tts: Vec<u8>,
    bed: Vec<u8>,
    record_tts: bool,
    echo_free: Option<bool>,
    ai: (Option<usize>, Option<usize>),
    cap: usize,
    end: usize,
}

fn cases() -> Vec<Case> {
    let sec = 32_000usize;
    let mut rng = Rng(0x5eed_1234_9876_abcd);
    let mut out = Vec::new();
    // A call on a phone that returns our audio: the caller quiet (about −40 dBFS),
    // the AI's echo at full level 200 ms later, a noise floor.
    let ai = talk(&mut rng, 95.0, 9000.0, 1.0);
    let caller = talk(&mut rng, 95.0, 300.0, 3.0);
    let mut remote = caller.clone();
    for i in 0..remote.len() {
        let echo = if i >= 3200 { ai[i - 3200] as i32 * 11 / 10 } else { 0 };
        remote[i] = (remote[i] as i32 + echo + rng.noise(2)).clamp(-32768, 32767) as i16;
    }
    let (remote, ai_b) = (bytes(&remote), bytes(&ai));
    out.push(Case {
        name: "echo",
        remote: remote[..90 * sec].to_vec(),
        tts: ai_b[..80 * sec + 6].to_vec(),
        bed: Vec::new(),
        record_tts: true,
        echo_free: None,
        ai: (Some(5 * sec + 6), Some(80 * sec + 1)),
        cap: 16_000 * 2 * 60 * 60,
        end: 91 * sec + 2,
    });
    // Echo-free phone with room noise in the AI's pauses; the AI's last reply sent
    // ahead of the clock and the room noise running past it; the AI part open.
    let bed: Vec<i16> = (0..(93 * 16_000)).map(|_| rng.noise(150) as i16).collect();
    out.push(Case {
        name: "echo-free+bed",
        remote: bytes(&caller)[..85 * sec].to_vec(),
        tts: ai_b[..92 * sec].to_vec(),
        bed: bytes(&bed),
        record_tts: true,
        echo_free: Some(true),
        ai: (Some(2 * sec), None),
        cap: 16_000 * 2 * 60 * 60,
        end: 88 * sec,
    });
    // The AI track not recorded: it is the echo reference only.
    out.push(Case { name: "no-tts", record_tts: false, ..out[0].clone() });
    // A loud caller (the peak limits all at work) and full-scale AI.
    let loud: Vec<u8> = bytes(&talk(&mut rng, 40.0, 30000.0, 0.5));
    let mut shout = bytes(&talk(&mut rng, 40.0, 2500.0, 0.0));
    shout[1000..1002].copy_from_slice(&i16::MIN.to_le_bytes());
    shout[5000..5002].copy_from_slice(&i16::MAX.to_le_bytes());
    out.push(Case {
        name: "loud",
        remote: shout,
        tts: loud.clone(),
        bed: loud[..10 * sec].to_vec(),
        record_tts: true,
        echo_free: Some(true),
        ai: (Some(0), Some(30 * sec)),
        cap: 16_000 * 2 * 60 * 60,
        end: 40 * sec,
    });
    // A call of a few seconds, and one of a moment with nothing said.
    out.push(Case {
        name: "short",
        remote: remote[..3 * sec].to_vec(),
        tts: ai_b[..2 * sec].to_vec(),
        bed: Vec::new(),
        record_tts: true,
        echo_free: None,
        ai: (Some(sec), Some(sec + 100)),
        cap: 16_000 * 2 * 60 * 60,
        end: 3 * sec + 640,
    });
    out.push(Case {
        name: "moment",
        remote: Vec::new(),
        tts: ai_b[..1_000].to_vec(),
        bed: Vec::new(),
        record_tts: true,
        echo_free: None,
        ai: (None, None),
        cap: 16_000 * 2 * 60 * 60,
        end: 4_000,
    });
    // Longer than the recording's cap: everything stops there.
    out.push(Case { name: "capped", cap: 50 * sec, ..out[1].clone() });
    out
}

fn legacy_files(c: &Case) -> [Vec<u8>; 4] {
    let mut old = legacy::Old {
        sample_rate: 16_000,
        cap: c.cap,
        record_tts: c.record_tts,
        echo_free: c.echo_free,
        remote_mix: c.remote[..c.remote.len().min(c.cap)].to_vec(),
        tts_mix: c.tts[..c.tts.len().min(c.cap)].to_vec(),
        bed_mix: if c.record_tts { c.bed[..c.bed.len().min(c.cap)].to_vec() } else { Vec::new() },
        ai_seg_start: c.ai.0,
        ai_seg_end: c.ai.1,
        ..Default::default()
    };
    old.seal_timeline(c.end);
    old.files()
}

/// The case as a call whose tracks have their first `split` bytes in spool files under `dir`.
fn call_for(c: &Case, dir: Option<&Path>, split: usize) -> ActiveCall {
    let mut call = test_call();
    call.mix_bytes_cap = c.cap as u64;
    call.record_tts = c.record_tts;
    call.echo_free = c.echo_free;
    (call.ai_seg_start, call.ai_seg_end) = c.ai;
    let track = |pcm: &[u8], name: &str| match dir {
        Some(d) => Track::spooled_from(pcm, d.join(name), split),
        None => Track::from_vec(pcm.to_vec()),
    };
    call.remote_mix = track(&c.remote, "remote.pcm");
    call.tts_mix = track(&c.tts, "tts.pcm");
    call.bed_mix = track(if c.record_tts { &c.bed } else { &[] }, "bed.pcm");
    call
}

fn sealed_files(s: Sealed) -> [Vec<u8>; 4] {
    [s.mix, s.tts, s.remote, s.ai]
}

#[test]
fn the_streamed_seal_matches_the_whole_track_seal_sample_for_sample() {
    let dir = temp_root("equal");
    fs::create_dir_all(&dir).unwrap();
    for c in cases() {
        let want = legacy_files(&c);
        for split in [None, Some(0), Some(12_346), Some(c.remote.len() / 2 + 1), Some(usize::MAX)] {
            let call = call_for(&c, split.map(|_| dir.as_path()), split.unwrap_or(0));
            let got = sealed_files(seal_at(&call, c.end));
            for (k, (g, w)) in ["mix", "tts", "remote", "ai"].iter().zip(got.iter().zip(&want)) {
                assert!(g == w, "{} {k} split={split:?}: {} vs {} bytes, first difference at {:?}", c.name, g.len(), w.len(), g.iter().zip(w).position(|(a, b)| a != b));
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_shared_steps_still_give_what_they_gave() {
    for c in cases() {
        let tts = &c.tts[..c.tts.len().min(c.remote.len() + 4_000)];
        assert_eq!(suppress_echo_s16le(&c.remote, tts, 16_000), legacy::suppress_echo_s16le(&c.remote, tts, 16_000), "{}", c.name);
        assert_eq!(normalize_caller_s16le(&c.remote, 16_000), legacy::normalize_caller_s16le(&c.remote, 16_000), "{}", c.name);
        for duck in [true, false] {
            assert_eq!(
                build_listen_mix_opts(&c.remote, tts, 16_000, duck),
                legacy::build_listen_mix_opts(&c.remote, tts, 16_000, duck),
                "{}",
                c.name
            );
        }
    }
}

/// A call's writes as they come in: caller frames every 20 ms, the AI's replies
/// in bursts ahead of the clock, cuts, room noise, a long quiet stretch.
#[derive(Clone, Copy, Debug)]
enum Op {
    Up(usize, usize),
    Tts(usize, usize),
    Bed(usize, usize),
    Cut(usize, bool),
}

fn ops(secs: usize, rng: &mut Rng) -> Vec<(usize, Op)> {
    let per_ms = 32;
    let mut out = Vec::new();
    let mut ms = 0usize;
    let mut ai_until = 0usize;
    let mut late = 0usize;
    while ms < secs * 1000 {
        // The line goes quiet for 40 s in the middle (no frames at all).
        if (secs * 400..secs * 400 + 40_000).contains(&ms) {
            ms += 20;
            continue;
        }
        let now = ms * per_ms;
        // Caller frames in real time; now and then one is late and comes with the next.
        if late == 0 && rng.below(25) == 0 {
            late = 640;
        } else {
            out.push((now, Op::Up(rng.below(1000) as usize * 2, 640 + late)));
            late = 0;
        }
        if ms >= ai_until && rng.below(150) == 0 {
            // A reply: a burst of up to 3 s sent at once, then frames as they come.
            let len = (500 + rng.below(2500) as usize) * per_ms;
            out.push((now, Op::Tts(rng.below(1000) as usize * 2, len & !1)));
            ai_until = ms + len / per_ms;
            if rng.below(3) == 0 {
                out.push((now + 300 * per_ms, Op::Cut(200 * per_ms, true)));
            }
        }
        if rng.below(40) == 0 {
            out.push((now, Op::Bed(rng.below(1000) as usize * 2, 1920)));
        }
        if rng.below(500) == 0 {
            out.push((now, Op::Cut(0, false)));
        }
        ms += 20;
    }
    out
}

#[test]
fn spooled_tracks_hold_what_the_memory_tracks_held() {
    let dir = temp_root("spool");
    fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng(77);
    let src: Vec<u8> = bytes(&talk(&mut rng, 3.0, 5000.0, 0.0));
    let secs = 240;
    let ops = ops(secs, &mut rng);
    let mut call = test_call();
    call.mix_bytes_cap = 16_000 * 2 * 60 * 60;
    call.spool = Some(Spool { dir: dir.clone(), root: dir.clone(), bytes: 0, checked: None, off: false });
    call.remote_mix = Track::spooled(dir.join("remote.pcm"));
    call.tts_mix = Track::spooled(dir.join("tts.pcm"));
    call.bed_mix = Track::spooled(dir.join("bed.pcm"));
    let cap = call.mix_bytes_cap as usize;
    let (mut r, mut t, mut b) = (Vec::new(), Vec::new(), Vec::new());
    let (mut rc, mut tc, mut bc) = (0usize, 0usize, 0usize);
    let mut most_held = 0;
    for &(now, op) in &ops {
        match op {
            Op::Up(s, n) => {
                let pcm = &src[s..s + n];
                call.write_uplink_at(pcm, now);
                legacy::place_stream(&mut r, pcm, 16_000, now, cap, &mut rc);
            }
            Op::Tts(s, n) => {
                let pcm: Vec<u8> = src.iter().cycle().skip(s).take(n).copied().collect();
                call.write_tts_at(&pcm, now);
                legacy::place_stream(&mut t, &pcm, 16_000, now, cap, &mut tc);
            }
            Op::Bed(s, n) => {
                let pcm = &src[s..s + n];
                call.write_bed_at(pcm, now);
                legacy::place_stream(&mut b, pcm, 16_000, now, cap, &mut bc);
            }
            Op::Cut(ahead, ai) => {
                call.drop_unplayed_from((now + ahead) & !1, ai);
                if ai {
                    legacy::truncate_stream(&mut t, &mut tc, (now + ahead) & !1);
                }
                legacy::truncate_stream(&mut b, &mut bc, (now + ahead) & !1);
            }
        }
        most_held = most_held.max(call.remote_mix.buf.len() + call.tts_mix.buf.len() + call.bed_mix.buf.len());
    }
    assert!(call.remote_mix.flushed > 200 * 32_000, "spooled as it went: {}", call.remote_mix.flushed);
    assert!(most_held < 32_000 * 20, "memory held the last seconds only: {most_held} bytes");
    assert_eq!(call.remote_mix.to_vec(), r);
    assert_eq!(call.tts_mix.to_vec(), t);
    assert_eq!(call.bed_mix.to_vec(), b);
    assert_eq!((call.remote_write, call.tts_write, call.bed_write), (rc, tc, bc));
    let _ = fs::remove_dir_all(&dir);
}

/// Line starts are read off the whole call's track, spooled part included, not
/// off the last seconds memory still holds.
#[test]
fn line_starts_count_the_whole_spooled_track() {
    let dir = temp_root("said");
    fs::create_dir_all(&dir).unwrap();
    let mut call = test_call();
    call.serial = format!("calls-said-spool-{}", Uuid::new_v4().simple());
    call.mix_bytes_cap = 16_000 * 2 * 60 * 60;
    call.spool = Some(Spool { dir: dir.clone(), root: dir.clone(), bytes: 0, checked: None, off: false });
    call.remote_mix = Track::spooled(dir.join("remote.pcm"));
    call.tts_mix = Track::spooled(dir.join("tts.pcm"));
    let words = Some(std::sync::Arc::new(std::sync::Mutex::new(String::new())));
    let buf = words.as_ref().unwrap();
    // 40 s of the caller, then 2 s of the AI at 41 s.
    let mut now = 0;
    for _ in 0..2_000 {
        now += 640;
        call.write_uplink_at(&tone_s16le(3000, 320), now);
    }
    assert!(call.remote_mix.flushed >= 30 * 32_000 && call.remote_mix.buf.len() < 10 * 32_000, "spooled");
    crate::said_at::caller_voice(&call.serial, &words, 400);
    crate::said_at::piece(buf, true, "Hola, ¿quién habla?", true);
    now += 32_000;
    call.write_tts_at(&tone_s16le(8000, 32_000), now + 64_000);
    let id = crate::said_at::ai_reply(&call.serial, &words);
    crate::said_at::piece(buf, false, "Buenas tardes.", false);
    call.ai_reply_started(id, 0);
    let raw = "對方：Hola, ¿quién habla?\n接聽：Buenas tardes.";
    let starts = crate::said_at::take(buf).line_starts(raw, 2);
    assert_eq!(starts, vec![Some(40_000 - 400), Some(crate::said_at::ms_at(16_000, call.last_tts_at as u64))]);
    assert!(starts[1].unwrap() >= 41_000, "{starts:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_spool_write_stops_the_recording_and_keeps_what_came_before() {
    let dir = temp_root("fail");
    fs::create_dir_all(&dir).unwrap();
    let mut call = test_call();
    call.mix_bytes_cap = 16_000 * 2 * 60 * 60;
    call.spool = Some(Spool { dir: dir.clone(), root: dir.clone(), bytes: 0, checked: None, off: false });
    call.remote_mix = Track::spooled(dir.join("remote.pcm"));
    // The AI track's file cannot be made (its folder is missing).
    call.tts_mix = Track::spooled(dir.join("missing").join("tts.pcm"));
    let frame = tone_s16le(3000, 320);
    let mut now = 0;
    for i in 0..1_000 {
        now += 640;
        call.write_uplink_at(&frame, now);
        if i % 50 == 0 {
            call.write_tts_at(&tone_s16le(8000, 4_000), now);
        }
    }
    assert!(call.spool.as_ref().is_some_and(|s| s.off), "recording stopped");
    assert_eq!(call.mix_bytes_cap, 0, "at what the AI track's file holds whole");
    let s = seal_at(&call, now);
    assert_eq!(s, Sealed::default(), "nothing past the stop");
    // The call itself goes on: the echo reference still follows.
    assert!(call.recent_out.end() > 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stopping_the_recording_keeps_the_part_before() {
    let mut call = test_call();
    let frame = tone_s16le(3000, 320);
    let mut now = 0;
    for _ in 0..100 {
        now += 640;
        call.write_uplink_at(&frame, now);
    }
    call.stop_recording(32_000, "test");
    for _ in 0..100 {
        now += 640;
        call.write_uplink_at(&frame, now);
    }
    let s = seal_at(&call, now);
    assert_eq!(s.remote.len(), 32_000);
    assert_eq!(s.mix.len(), 32_000);
}

#[test]
fn whats_left_of_a_crash_is_removed_at_start() {
    let root = temp_root("crash");
    let left = root.join(SPOOL_DIR).join("call-1-abcd1234");
    fs::create_dir_all(&left).unwrap();
    fs::write(left.join("remote.pcm"), vec![1u8; 4096]).unwrap();
    fs::create_dir_all(root.join("2026-01-02")).unwrap();
    fs::write(root.join("2026-01-02").join("kept.flac"), b"fLaC").unwrap();
    let _store = CallStore::new(root.clone(), true, false);
    assert!(!root.join(SPOOL_DIR).exists(), "the spool folder is gone");
    assert!(root.join("2026-01-02").join("kept.flac").exists(), "recordings stay");
    let _ = fs::remove_dir_all(&root);
}

/// Feed a real call (spooled under its store) a few seconds of both sides.
fn feed(call: &mut ActiveCall, secs: usize, seed: u64) {
    let mut rng = Rng(seed);
    let ai = bytes(&talk(&mut rng, secs as f32, 8000.0, 0.2));
    let caller = bytes(&talk(&mut rng, secs as f32, 400.0, 0.5));
    let mut now = 0;
    while now + 640 <= caller.len() {
        now += 640;
        call.write_uplink_at(&caller[now - 640..now], now);
        if now.is_multiple_of(1920) {
            call.write_tts_at(&ai[now - 1920..now], now);
        }
    }
}

#[tokio::test]
async fn calls_at_once_each_spool_apart_and_seal_to_flac() {
    let root = temp_root("many");
    let store = CallStore::new(root.clone(), true, false);
    let mut a = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
    let mut b = store.start("pixel-2", "+15555550101", 16_000, "active").await.unwrap();
    let (da, db) = (a.spool.as_ref().unwrap().dir.clone(), b.spool.as_ref().unwrap().dir.clone());
    assert_ne!(da, db);
    assert!(da.starts_with(root.join(SPOOL_DIR)));
    feed(&mut a, 12, 1);
    feed(&mut b, 9, 2);
    // Spooled to their own files as they went.
    assert!(da.join("remote.pcm").is_file() && db.join("remote.pcm").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(da.join("remote.pcm")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&da).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let (want_a, want_b) = (a.seal_plan(a.elapsed_bytes()), b.seal_plan(b.elapsed_bytes()));
    let (ra, rb) = tokio::join!(store.finalize(a, "ended"), store.finalize(b, "ended"));
    for (rec, want) in [(&ra, want_a), (&rb, want_b)] {
        let rel = rec.audio_path.as_deref().unwrap();
        assert!(rel.ends_with(".flac"), "{rel}");
        let remote = rec.remote_audio_path.as_deref().unwrap();
        let tts = rec.tts_audio_path.as_deref();
        assert!(tts.is_none(), "the store keeps no AI track here (record_tts off)");
        let path = store.audio_abs(remote).unwrap();
        let (pcm, sr) = crate::flac::decode(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(sr, 16_000);
        assert!(pcm.len() >= want.remote, "{} < {}", pcm.len(), want.remote);
        assert!(pcm.iter().any(|&x| x != 0));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    assert!(!da.exists() && !db.exists(), "spool folders removed after the seal");
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_short_call_is_recorded_as_before() {
    let root = temp_root("short");
    let store = CallStore::new(root.clone(), true, true);
    let mut call = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    call.write_uplink(&tone_s16le(2000, 320));
    call.write_tts(&tone_s16le(6000, 320));
    let rec = store.finalize(call, "ended").await;
    for rel in [rec.audio_path.as_deref(), rec.remote_audio_path.as_deref(), rec.tts_audio_path.as_deref()] {
        let rel = rel.expect("mix, caller and AI tracks");
        let (pcm, _) = crate::flac::decode(&fs::read(store.audio_abs(rel).unwrap()).unwrap()).unwrap();
        assert!(pcm.len() >= 640, "{rel}: {}", pcm.len());
    }
    assert!(rec.ai_audio_path.is_none());
    assert!(!root.join(SPOOL_DIR).read_dir().unwrap().any(|_| true), "no spool left");
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn the_ai_part_is_kept_only_for_calls_short_enough_for_whisper() {
    let root = temp_root("ai");
    let store = CallStore::new(root.clone(), true, true);
    for (mins, kept) in [(0u64, true), (6, false)] {
        let mut call = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
        call.started_instant = Instant::now()
            .checked_sub(std::time::Duration::from_secs(mins * 60 + 2))
            .expect("monotonic clock older than the test offset");
        call.ai_seg_start = Some(0);
        call.write_uplink(&tone_s16le(2000, 3200));
        let rec = store.finalize(call, "ended").await;
        assert!(rec.remote_audio_path.is_some());
        assert_eq!(rec.ai_audio_path.is_some(), kept, "{mins} min");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sealed_files_decode_to_the_sealed_samples() {
    let root = temp_root("files");
    let c = &cases()[1];
    let day = root.join("2026-01-02");
    fs::create_dir_all(&day).unwrap();
    let spool = root.join(SPOOL_DIR).join("x");
    fs::create_dir_all(&spool).unwrap();
    let mut call = call_for(c, Some(&spool), 40_000);
    call.date_dir = "2026-01-02".into();
    call.id = "call-x".into();
    call.spool = Some(Spool { dir: spool.clone(), root: root.clone(), bytes: 0, checked: None, off: false });
    let plan = call.seal_plan(c.end);
    let ok = call.seal_files(&root, &plan);
    let want = legacy_files(c);
    let names = ["mix", "tts", "remote", "ai"];
    for (k, w) in names.iter().zip(&want) {
        match ok.iter().find(|(kind, _)| kind == k) {
            Some((_, rel)) => {
                let file = fs::read(root.join(rel)).unwrap();
                assert!(file.len() < w.len(), "{k}: {} of {} bytes", file.len(), w.len());
                assert_eq!(&crate::flac::decode(&file).unwrap().0, w, "{k}");
            }
            None => assert!(w.is_empty(), "{k} missing"),
        }
    }
    assert!(!fs::read_dir(&spool).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    let _ = fs::remove_dir_all(&root);
}

/// Real voices (the bundled Gemini voice samples, every language): half for the
/// AI, half for the caller.
fn voices() -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/voices");
    let mut langs: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    langs.sort();
    let (mut ai, mut caller) = (Vec::new(), Vec::new());
    for lang in langs {
        let mut files: Vec<_> = fs::read_dir(&lang).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        for (i, f) in files.iter().filter(|f| f.to_string_lossy().ends_with("_1.wav")).take(8).enumerate() {
            let (rate, pcm) = crate::adpcm::decode_wav(&fs::read(f).unwrap()).unwrap();
            assert_eq!(rate, 16_000);
            if i % 2 == 0 { ai.push(pcm) } else { caller.push(pcm) }
        }
    }
    (ai, caller)
}

/// A long call measured for the record: `BAGEO_MEASURE_SECS` (default 1800) of a
/// stall call on a phone that returns our audio (the AI's echo in the caller
/// track), turns taken in every language. `BAGEO_MEASURE_MODE`: `new` (spooled,
/// FLAC), `old` (the whole-track version, WAV; no 30-minute cap here) or `none`
/// (only the voices loaded, for the memory baseline). Peak memory is measured
/// around it (`/usr/bin/time -l`).
/// `cargo test --release -p agent --lib measure_a_long_call -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_a_long_call() {
    let secs: usize = std::env::var("BAGEO_MEASURE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(1800);
    let mode = std::env::var("BAGEO_MEASURE_MODE").unwrap_or_else(|_| "new".into());
    let (ai_v, caller_v) = voices();
    let sr = 16_000usize;
    let total = secs * sr * 2;
    let root = temp_root("measure");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let store = CallStore::new(root.clone(), true, true);
    let mut call = rt.block_on(store.start("pixel-1", "+15555550100", 16_000, "active")).unwrap();
    if mode == "none" {
        println!("MEASURE mode=none clips={}", ai_v.len() + caller_v.len());
        drop(call);
        let _ = fs::remove_dir_all(&root);
        return;
    }
    call.mix_bytes_cap = (total as u64).max(call.mix_bytes_cap);
    // The AI answers from 2 s in (the `_ai` track, as on an AI call).
    call.ai_seg_start = Some(2 * sr * 2);
    let mut old = legacy::Old { sample_rate: 16_000, cap: total, record_tts: true, ai_seg_start: Some(2 * sr * 2), ..Default::default() };
    let (mut rc, mut tc) = (0usize, 0usize);
    let mut rng = Rng(42);
    // The two sides' audio, made a turn at a time.
    let mut ai_line: Vec<i16> = Vec::new();
    let mut caller_line: Vec<i16> = Vec::new();
    let (mut ai_i, mut caller_i, mut turn_ai) = (0usize, 0usize, true);
    let fill = |line: &mut Vec<i16>, upto: usize| {
        if line.len() < upto {
            line.resize(upto, 0);
        }
    };
    let started = Instant::now();
    let mut now = 0usize;
    let mut sent_ai = 0usize;
    // Sample number of the lines' first sample (what is behind is let go).
    let mut base = 0usize;
    while now < total {
        // Plan turns ahead of the clock.
        while base + ai_line.len().max(caller_line.len()) < now / 2 + sr * 10 {
            let at = ai_line.len().max(caller_line.len()) + sr * (3 + rng.below(9) as usize) / 10;
            if turn_ai {
                let clip = &ai_v[ai_i % ai_v.len()];
                ai_i += 1;
                fill(&mut ai_line, at);
                ai_line.extend(clip.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])));
            } else {
                let clip = &caller_v[caller_i % caller_v.len()];
                caller_i += 1;
                fill(&mut caller_line, at);
                // Pixel capture: the caller about 20 dB under the AI.
                caller_line.extend(clip.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) / 10));
            }
            turn_ai = !turn_ai;
            let end = ai_line.len().max(caller_line.len());
            fill(&mut ai_line, end);
            fill(&mut caller_line, end);
        }
        now += 640;
        let i0 = now / 2 - 320;
        // Caller frame: the caller, our echo 200 ms later at full level, the line's floor.
        let mut up = Vec::with_capacity(640);
        for i in i0..i0 + 320 {
            let echo = if i >= 3200 { ai_line[i - 3200 - base] as i32 * 11 / 10 } else { 0 };
            let v = (caller_line[i - base] as i32 + echo + rng.noise(2)).clamp(-32768, 32767) as i16;
            up.extend_from_slice(&v.to_le_bytes());
        }
        // The AI's audio in 40 ms frames.
        let ai_frame = if now.is_multiple_of(1280) {
            let s = sent_ai / 2;
            sent_ai = now;
            Some(bytes(&ai_line[s - base..now / 2 - base]))
        } else {
            None
        };
        if now / 2 > base + sr * 30 {
            let k = now / 2 - 3200 - sr - base;
            ai_line.drain(..k);
            caller_line.drain(..k);
            base += k;
        }
        if mode == "old" {
            legacy::place_stream(&mut old.remote_mix, &up, 16_000, now, total, &mut rc);
            if let Some(f) = &ai_frame {
                legacy::place_stream(&mut old.tts_mix, f, 16_000, now, total, &mut tc);
            }
        } else {
            call.write_uplink_at(&up, now);
            if let Some(f) = &ai_frame {
                call.write_tts_at(f, now);
            }
        }
    }
    let fed = started.elapsed();
    let raw_mb = (total * 2) as f64 / 1e6;
    let seal = Instant::now();
    let out_dir = root.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let mut sizes = Vec::new();
    if mode == "old" {
        old.seal_timeline(total);
        for (k, pcm) in ["mix", "tts", "remote", "ai"].iter().zip(old.files()) {
            if !pcm.is_empty() {
                let p = out_dir.join(format!("{k}.wav"));
                fs::write(&p, crate::calls::wav_from_pcm(&pcm, 16_000, 1)).unwrap();
                sizes.push((k.to_string(), fs::metadata(&p).unwrap().len()));
            }
        }
    } else {
        let spooled = call.spool.as_ref().map_or(0, |s| s.bytes);
        let mut plan = call.seal_plan(total);
        // As `finalize` does.
        if secs as u64 * 1000 > AI_TRACK_MAX_MS {
            plan.ai = None;
        }
        if std::env::var("BAGEO_MEASURE_NOENC").is_ok() {
            call.seal_stream(&plan, &mut SealSinks::default()).unwrap();
        } else {
            for (k, rel) in call.seal_files(&root, &plan) {
                sizes.push((k.to_string(), fs::metadata(root.join(rel)).unwrap().len()));
            }
        }
        println!("MEASURE spooled_mb={:.1}", spooled as f64 / 1e6);
    }
    let sealed = seal.elapsed();
    let all: u64 = sizes.iter().map(|(_, n)| n).sum();
    println!(
        "MEASURE mode={mode} secs={secs} raw_two_tracks_mb={raw_mb:.1} feed_s={:.1} seal_s={:.2} total_mb={:.1} files={}",
        fed.as_secs_f64(),
        sealed.as_secs_f64(),
        all as f64 / 1e6,
        sizes.iter().map(|(k, n)| format!("{k}:{:.1}MB", *n as f64 / 1e6)).collect::<Vec<_>>().join(",")
    );
    drop(call);
    let _ = fs::remove_dir_all(&root);
}

/// Killed in the middle of a call: the next start seals what was spooled and
/// hands back the words kept with it.
#[tokio::test]
async fn a_recording_cut_off_by_a_crash_is_recovered_with_its_words() {
    let root = temp_root("recover");
    let store = CallStore::new(root.clone(), true, true);
    let mut call = store.start("pixel-recover", "+15555550100", 16_000, "active").await.unwrap();
    let words = Arc::new(std::sync::Mutex::new("對方：Hello, is anyone there?".to_string()));
    crate::live_text::started("pixel-recover", &words);
    feed(&mut call, 12, 1);
    store.save_transcripts().await;
    let (id, dir) = (call.id.clone(), call.spool.as_ref().unwrap().dir.clone());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(dir.join(TRANSCRIPT_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    std::mem::forget(call);
    for _ in 0..200 {
        if fs::read_to_string(index_path(&root)).is_ok_and(|t| t.contains(&id)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let store = CallStore::new(root.clone(), true, true);
    assert!(dir.exists(), "kept for the recovery");
    assert_eq!(store.interrupted().await.len(), 1);
    let got = store.recover_recording(&id).await.unwrap();
    assert!(got.contains("is anyone there"), "{got}");
    assert!(!dir.exists(), "removed with the words");
    let rec = store.get(&id).await.unwrap();
    assert!(rec.duration_ms >= 4_000 && rec.tts_bytes > 0, "{rec:?}");
    for rel in [&rec.audio_path, &rec.remote_audio_path, &rec.tts_audio_path] {
        let path = store.audio_abs(rel.as_deref().unwrap()).unwrap();
        let (pcm, sr) = crate::flac::decode(&fs::read(path).unwrap()).unwrap();
        assert!(sr == 16_000 && pcm.iter().any(|&x| x != 0));
    }
    let _ = fs::remove_dir_all(&root);
}

/// Asked to stop: the whole recording goes to disk, also what was not spooled yet.
#[tokio::test]
async fn a_stop_keeps_the_whole_recording_and_the_caller() {
    let root = temp_root("stop");
    let store = CallStore::new(root.clone(), true, false);
    let mut call = store.start("pixel-stop", "", 16_000, "active").await.unwrap();
    let id = call.id.clone();
    call.set_caller_id("+15555550100");
    call.write_uplink_at(&vec![1u8; 32_000], 32_000);
    store.keep_for_restart(call).await;
    let store = CallStore::new(root.clone(), true, false);
    assert_eq!(store.recover_recording(&id).await, None);
    let rec = store.get(&id).await.unwrap();
    assert_eq!((rec.status.as_str(), rec.caller_id.as_str(), rec.duration_ms), ("ended", "+15555550100", 1_000));
    assert!(store.audio_abs(rec.remote_audio_path.as_deref().unwrap()).is_some());
    // Nothing of a finished call is left in the spool.
    let mut call = store.start("pixel-stop", "+15555550100", 16_000, "active").await.unwrap();
    crate::live_text::started("pixel-stop", &Arc::new(std::sync::Mutex::new("對方：Hi".to_string())));
    call.write_uplink(&[1u8; 640]);
    store.save_transcripts().await;
    let dir = call.spool.as_ref().unwrap().dir.clone();
    store.finalize(call, "ended").await;
    assert!(!dir.exists());
    let _ = fs::remove_dir_all(&root);
}
