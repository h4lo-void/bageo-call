// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Preview on the settings page: a few phone lines in a Gemini voice with the
//! chosen background sound under them — what a caller hears. A voice's lines come from
//! what was made here before, else the samples that come with the program (recorded
//! with `agent make-voice-samples`). When there are none, nothing is asked of
//! Gemini until the owner presses the button that makes them ([VoicePreviews::make_lines],
//! with their own Gemini key); they are kept on disk after that.
//!
//! The blocked-number announcement says the language's own sentence, or the
//! owner's own words ([clean_reject_text]) once they are recorded and checked;
//! until then, or when they cannot be recorded, the language's own sentence.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use tracing::{info, warn};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::ambience::AmbienceMixer;
use crate::locale::Lang;

// The words are in the prompt book (data/prompts/<language>.json); these are their handles.
crate::prompt_book::prompt_texts! {
    EN_VOICE_PREVIEW_REGION_SYSTEM = "en/voice_preview_region_system";
    EN_REJECT_OWN_WORDS_SYSTEM = "en/reject_own_words_system";
    EN_OPENING_PREVIEW_SYSTEM = "en/opening_preview_system";
}

/// How the opening preview is spoken: the line as written, the way a person
/// who just picked up would say it. Not the blocked-number announcement.
pub fn opening_speak_system() -> String {
    EN_OPENING_PREVIEW_SYSTEM.get().into_owned()
}

/// The owner's own announcement: at most this many letters as written.
pub const REJECT_TEXT_MAX: usize = 200;

/// Invisible characters that only steer how text is shown (direction marks
/// and overrides, zero-width spaces, byte-order marks) or are not characters
/// at all. Joiners (U+200C, U+200D) stay: Persian, the Indic scripts and emoji
/// are written with them.
fn hidden_char(c: char) -> bool {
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

/// What the opening preview says. A typed line (saved or not) is cleaned the
/// same way a save cleans it. A blank line is the fixed sentence for the
/// switches now on, when that situation has one. None: no fixed sentence, so
/// the button stays off and nothing is made.
pub fn opening_preview_words(rt: &crate::settings_store::RuntimeSettings, typed: Option<&str>, lang: Lang) -> Option<String> {
    let cleaned = crate::prompts::clean_opening(typed.unwrap_or(""));
    if !cleaned.is_empty() {
        return Some(cleaned);
    }
    if !rt.shop_mode {
        return None;
    }
    let shop = crate::prompts::shop_label(&rt.shop_name);
    let cantonese = rt.home_speak == crate::settings_store::SPEAK_CANTONESE;
    crate::prompts::shop_opening_line(lang, rt.is_assistant_style(), &shop, cantonese)
}

/// The setting `reject_text` as kept: hidden characters ([hidden_char]) gone,
/// spaces of any kind (line breaks too) squeezed to one, at most
/// [REJECT_TEXT_MAX] letters as written (a letter keeps its marks, an emoji
/// its joiners). Only spaces = empty: the language's own sentence is said.
pub fn clean_reject_text(raw: &str) -> String {
    let kept: String = raw.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden_char(*c)).collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.graphemes(true).take(REJECT_TEXT_MAX).collect::<String>().trim().to_string()
}

/// A short tag of the owner's words for file names: the same words, the same file.
fn text_tag(text: &str) -> String {
    use sha2::Digest as _;
    let d = sha2::Sha256::digest(text.as_bytes());
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The owner's words in pieces Gemini says one turn each: whole sentences
/// together while a piece stays short ([PIECE_MAX_S] at the slowest reading,
/// [reading_time]); a longer sentence is cut at a comma, then at a space,
/// then between letters as written — never inside a letter and its marks.
fn speaking_pieces(text: &str) -> Vec<String> {
    let slow = |s: &str| reading_time(s).1;
    let fits = |s: &str| slow(s) <= PIECE_MAX_S;
    // Each kind of cut, from the best: sentence ends, then commas, then spaces.
    fn cut_after(s: &str, at: fn(&str) -> bool) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        for g in s.graphemes(true) {
            cur.push_str(g);
            if at(g) {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }
    fn sentence_end(g: &str) -> bool {
        g.starts_with(['.', '!', '?', '。', '！', '？', '؟', '।', '۔', '።', '။', '…', '‼'])
    }
    fn comma(g: &str) -> bool {
        g.starts_with([',', '，', '、', '،', ';', '；', ':', '：'])
    }
    fn space(g: &str) -> bool {
        g == " "
    }
    // Pieces that fit, joined back while they still fit together.
    fn pack(parts: Vec<String>, fits: &dyn Fn(&str) -> bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in parts {
            match out.last_mut() {
                Some(last) if fits(&format!("{last}{p}")) => last.push_str(&p),
                _ => out.push(p),
            }
        }
        out
    }
    fn split(s: &str, fits: &dyn Fn(&str) -> bool, level: usize) -> Vec<String> {
        if fits(s) {
            return vec![s.to_string()];
        }
        let parts = match level {
            0 => cut_after(s, sentence_end),
            1 => cut_after(s, comma),
            2 => cut_after(s, space),
            _ => {
                // Letters as written, as many as fit.
                let mut out = Vec::new();
                let mut cur = String::new();
                for g in s.graphemes(true) {
                    if !cur.is_empty() && !fits(&format!("{cur}{g}")) {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur.push_str(g);
                }
                if !cur.is_empty() {
                    out.push(cur);
                }
                return out;
            }
        };
        let parts: Vec<String> = parts.iter().flat_map(|p| split(p, fits, level + 1)).collect();
        pack(parts, fits)
    }
    split(text.trim(), &fits, 0).into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// The slowest reading of one piece of the owner's words: Gemini says a piece
/// in one turn, which has to end within the preview's time for a line.
const PIECE_MAX_S: f32 = 11.0;
/// Silence between the pieces of the owner's words.
const PIECE_GAP_MS: usize = 250;

/// Gemini Live prebuilt voices: (name, character, male). Male voices first;
/// the settings page translates the character words.
pub const VOICES: &[(&str, &str, bool)] = &[
    ("Charon", "informative", true),
    ("Puck", "upbeat", true),
    ("Fenrir", "excitable", true),
    ("Orus", "firm", true),
    ("Enceladus", "breathy", true),
    ("Iapetus", "clear", true),
    ("Umbriel", "easy-going", true),
    ("Algieba", "smooth", true),
    ("Algenib", "gravelly", true),
    ("Rasalgethi", "informative", true),
    ("Alnilam", "firm", true),
    ("Schedar", "even", true),
    ("Achird", "friendly", true),
    ("Zubenelgenubi", "casual", true),
    ("Sadachbia", "lively", true),
    ("Sadaltager", "knowledgeable", true),
    ("Zephyr", "bright", false),
    ("Kore", "firm", false),
    ("Leda", "youthful", false),
    ("Aoede", "breezy", false),
    ("Callirrhoe", "easy-going", false),
    ("Autonoe", "bright", false),
    ("Despina", "smooth", false),
    ("Erinome", "clear", false),
    ("Laomedeia", "upbeat", false),
    ("Achernar", "soft", false),
    // Measured on gemini-3.8-live (median pitch ~110 / ~144 Hz): lower than the
    // other female voices (~200–255 Hz), so the list says so.
    ("Gacrux", "mature, very low", false),
    ("Pulcherrima", "forward, low", false),
    ("Vindemiatrix", "gentle", false),
    ("Sulafat", "warm", false),
];

/// One of the thirty, or a voice the region lists offer ([crate::region_voices]).
pub fn valid_voice(voice: &str) -> bool {
    VOICES.iter().any(|(name, _, _)| *name == voice) || crate::region_voices::is_listed(voice)
}

/// What the AI says in the sample, in `lang`; the gaps between lines are the
/// caller talking.
pub fn sample_lines(lang: Lang) -> [crate::locale::Said; 3] {
    crate::locale::phrases(lang).preview.clone()
}
/// Lines in a sample.
pub const LINES: usize = 3;
const LEAD_MS: usize = 700;
const GAP_MS: usize = 1_800;
const TAIL_MS: usize = 1_000;
/// Background sound only: long enough for a bed's signature sound to come by.
const BED_ONLY_MS: usize = 20_000;
/// Cached lines older than this are made again (model voices get updated).
const CACHE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

pub struct VoicePreviews {
    dir: PathBuf,
    /// Samples that come with the program: `<lang>/<Voice>_<0|1|2|reject>.wav`
    /// (IMA ADPCM, see [`make_bundle`]). Used before anything is asked of Gemini.
    bundled: PathBuf,
    /// One Live session at a time.
    gen_lock: tokio::sync::Mutex<()>,
    own_words_jobs: Arc<Mutex<HashMap<PathBuf, usize>>>,
    /// Paths whose latest attempt in this process finished without a recording.
    own_words_unmade: Mutex<HashSet<PathBuf>>,
}

struct OwnWordsJob {
    jobs: Arc<Mutex<HashMap<PathBuf, usize>>>,
    path: PathBuf,
}

impl Drop for OwnWordsJob {
    fn drop(&mut self) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = jobs.get_mut(&self.path) {
            *count -= 1;
            if *count == 0 {
                jobs.remove(&self.path);
            }
        }
    }
}

/// A recording long enough to play. Shorter, or missing, is not ready.
fn recording_ready(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() >= 3_200)
}

/// Set once an attempt has started. Drop marks a finish with no recording, so
/// the status line can say it failed without calling "not tried yet" a failure.
struct UnmadeOnDrop<'a> {
    previews: &'a VoicePreviews,
    path: PathBuf,
    ok: bool,
}

impl Drop for UnmadeOnDrop<'_> {
    fn drop(&mut self) {
        if self.ok || recording_ready(&self.path) {
            self.previews.clear_own_words_unmade(&self.path);
        } else {
            self.previews.note_own_words_unmade(&self.path);
        }
    }
}

/// Longest model folder name (a file name stays within every file system's limit).
const MODEL_DIR_MAX: usize = 120;

/// Model name as a directory name. Empty = the default model (the one its
/// clips were made with), never a folder of its own that would outlive a new default.
/// Never `.` or `..` (the default model's folder then) and at most [`MODEL_DIR_MAX`] long.
fn model_dir(model: &str) -> String {
    let m = match model.trim().trim_start_matches("models/") {
        "" => crate::gemini_live::default_model(),
        m => m,
    };
    let d: String = m
        .chars()
        .take(MODEL_DIR_MAX)
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect();
    if d.chars().all(|c| c == '.') {
        return model_dir(crate::gemini_live::default_model());
    }
    d
}

/// Whether `lang` speaks its own words: a core language, or an extended one
/// whose language pack has call speech ([crate::locale::phrases]). Any other
/// extended language reads English, so what is said and recorded for it is English.
fn own_words(lang: Lang) -> bool {
    match lang {
        Lang::Ext(e) => crate::locales_store::current().phrases(e).is_some(),
        _ => true,
    }
}

/// Start of the names of the previews made here. An extended language without
/// words keeps its English ones apart, so they are never taken for its own
/// once its language pack arrives.
fn made_prefix(lang: Lang) -> &'static str {
    if own_words(lang) { "" } else { "en_" }
}

fn read_lines(paths: &[PathBuf]) -> Option<Vec<Vec<u8>>> {
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let fresh = std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < CACHE_MAX_AGE);
        let pcm = std::fs::read(p).ok().filter(|b| fresh && b.len() >= 3_200)?;
        out.push(pcm);
    }
    Some(out)
}

impl VoicePreviews {
    pub fn new(dir: PathBuf, bundled: PathBuf) -> Self {
        Self {
            dir,
            bundled,
            gen_lock: tokio::sync::Mutex::new(()),
            own_words_jobs: Arc::default(),
            own_words_unmade: Mutex::default(),
        }
    }

    fn paths(&self, model: &str, voice: &str, lang: Lang) -> Vec<PathBuf> {
        // Per language, extended ones included: the lines are spoken in it.
        let dir = self.dir.join(model_dir(model)).join(lang.code());
        let prefix = made_prefix(lang);
        (0..LINES)
            .map(|i| dir.join(format!("{prefix}{voice}_{i}.pcm")))
            .collect()
    }

    /// A sample that comes with the program (`part` = line number or `reject`)
    /// as s16le, when there is one recorded at `sample_rate` (a language that
    /// reads English: English's).
    fn bundled_clip(&self, lang: Lang, voice: &str, part: &str, sample_rate: u32) -> Option<Vec<u8>> {
        let name = format!("{}_{part}.wav", file_voice(voice));
        // A language with words of its own never plays English's samples as its own.
        let dir = self.bundled.join((if own_words(lang) { lang } else { lang.base() }).code());
        let (rate, pcm) = crate::adpcm::decode_wav(&std::fs::read(dir.join(name)).ok()?).ok()?;
        (rate == sample_rate && pcm.len() >= 3_200).then_some(pcm)
    }

    fn bundled_lines(&self, lang: Lang, voice: &str, sample_rate: u32) -> Option<Vec<Vec<u8>>> {
        (0..LINES)
            .map(|i| self.bundled_clip(lang, voice, &i.to_string(), sample_rate))
            .collect()
    }

    /// The voice's lines on disk: made here before, else recorded ones ([Self::bundled_clip]).
    pub(crate) fn disk_lines(&self, model: &str, voice: &str, lang: Lang, sample_rate: u32) -> Option<Vec<Vec<u8>>> {
        read_lines(&self.paths(model, voice, lang)).or_else(|| self.bundled_lines(lang, voice, sample_rate))
    }

    /// Make the voice's lines in `lang` (s16le at `sample_rate`) with the owner's
    /// Gemini keys (the main key, then the backup keys: on at once to the next
    /// when one reaches its limit or is refused) and keep them: only when the
    /// owner asks for it (the settings page's button), never on its own.
    /// `voice` must be [`valid_voice`].
    pub async fn make_lines(
        &self,
        api_keys: &[String],
        model: &str,
        thinking_level: &str,
        voice: &str,
        lang: Lang,
        sample_rate: u32,
    ) -> Result<Vec<Vec<u8>>> {
        anyhow::ensure!(valid_voice(voice), "unknown voice {voice}");
        let paths = self.paths(model, voice, lang);
        let _one = self.gen_lock.lock().await;
        // Made by another request while this one waited.
        if let Some(lines) = read_lines(&paths) {
            return Ok(lines);
        }
        let t0 = std::time::Instant::now();
        // A session per line, all at once: ~3 s instead of ~10 s one after another.
        let sample = sample_lines(lang);
        let texts: Vec<[&str; 1]> = sample.iter().map(|line| [&**line]).collect();
        let texts = &texts;
        let per_line = crate::model_plan::run(LIVE_SCOPE, api_keys, &[model], "voice preview", None, |key, _| async move {
            futures_util::future::try_join_all(
                texts.iter().map(|line| crate::gemini_live::speak_lines(lang, &key, model, thinking_level, voice, line, sample_rate)),
            )
            .await
        })
        .await?;
        let lines: Vec<Vec<u8>> = per_line.into_iter().flatten().collect();
        anyhow::ensure!(lines.len() == LINES, "Gemini left out some of the lines");
        info!(
            "voice preview made voice={voice} model={model} took_ms={} audio_ms={}",
            t0.elapsed().as_millis(),
            lines.iter().map(|l| l.len()).sum::<usize>() * 1000 / (sample_rate as usize * 2).max(1)
        );
        if let Err(e) = write_lines(&paths, &lines) {
            warn!("voice preview cache write failed voice={voice}: {e:#}");
        }
        Ok(lines)
    }

    /// Where the announcement made here is kept; `region`: one `lang`'s prompts
    /// are not written for ([reject_region]), said with its accent.
    fn reject_path(&self, model: &str, voice: &str, lang: Lang, region: Option<crate::country_profile::Region>) -> PathBuf {
        let place = region.map(|r| format!("_{}", r.code())).unwrap_or_default();
        self.dir
            .join(model_dir(model))
            .join(lang.code())
            .join(format!("{}{}_reject{place}.pcm", made_prefix(lang), file_voice(voice)))
    }

    /// The announcement as `lang` itself says it in the owner's region: made here
    /// before, else the bundled one. In a region `lang`'s prompts are not
    /// written for ([reject_region]), only one made there counts: the
    /// language's own carries its home accent.
    pub(crate) fn own_reject_clip(&self, model: &str, voice: &str, lang: Lang, sample_rate: u32) -> Option<Vec<u8>> {
        let region = reject_region(lang);
        let made = std::fs::read(self.reject_path(model, voice, lang, region)).ok().filter(|b| b.len() >= 3_200);
        match region {
            None => made.or_else(|| self.bundled_clip(lang, voice, "reject", sample_rate)),
            Some(_) => made,
        }
    }

    /// Where the owner's own words are kept in `voice`: one file per wording,
    /// whatever the language (the same words are said the same way).
    pub(crate) fn own_words_path(&self, model: &str, voice: &str, text: &str) -> PathBuf {
        self.spoken_words_path(model, voice, text, "reject")
    }

    /// Where an opening preview is kept. Not the reject announcement's file:
    /// the same words are said a different way.
    pub(crate) fn opening_words_path(&self, model: &str, voice: &str, text: &str) -> PathBuf {
        self.spoken_words_path(model, voice, text, "opening")
    }

    fn spoken_words_path(&self, model: &str, voice: &str, text: &str, kind: &str) -> PathBuf {
        let kind = if kind == "opening" { "opening" } else { "reject" };
        self.dir
            .join(model_dir(model))
            .join("own-words")
            .join(format!("{}_{kind}_{}.pcm", file_voice(voice), text_tag(text)))
    }

    /// The opening preview in `voice`, when it is recorded.
    pub fn opening_words_clip(&self, model: &str, voice: &str, text: &str) -> Option<Vec<u8>> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        std::fs::read(self.opening_words_path(model, voice, text)).ok().filter(|b| b.len() >= 3_200)
    }

    /// The owner's own words in `voice`, when they are recorded.
    pub fn own_words_clip(&self, model: &str, voice: &str, text: &str) -> Option<Vec<u8>> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        std::fs::read(self.own_words_path(model, voice, text)).ok().filter(|b| b.len() >= 3_200)
    }

    /// These words strayed twice in this voice ([Self::ensure_own_words_clip]).
    pub fn own_words_failed(&self, model: &str, voice: &str, text: &str) -> bool {
        self.own_words_path(model, voice, text.trim()).with_extension("failed").exists()
    }

    fn note_own_words_unmade(&self, path: &Path) {
        self.own_words_unmade.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf());
    }

    fn clear_own_words_unmade(&self, path: &Path) {
        self.own_words_unmade.lock().unwrap_or_else(|e| e.into_inner()).remove(path);
    }

    /// A real failure: the stray-twice mark, or an attempt in this process that finished with no file.
    fn own_words_attempt_failed(&self, path: &Path) -> bool {
        path.with_extension("failed").exists() || self.own_words_unmade.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
    }

    fn track_own_words(&self, path: PathBuf, only_if_idle: bool) -> Option<OwnWordsJob> {
        let mut jobs = self.own_words_jobs.lock().unwrap_or_else(|e| e.into_inner());
        let count = jobs.entry(path.clone()).or_default();
        if only_if_idle && *count > 0 {
            return None;
        }
        *count += 1;
        Some(OwnWordsJob { jobs: self.own_words_jobs.clone(), path })
    }

    /// Recording state for the saved text, voice and model. No network or audio reads.
    /// `not_made` is saved words and a key that have not been tried: not a failure.
    /// `failed` is a `.failed` mark, or an attempt in this process that finished with no file.
    pub(crate) fn reject_words_status(&self, rt: &crate::settings_store::RuntimeSettings) -> &'static str {
        let text = rt.reject_text.trim();
        if text.is_empty() {
            return "empty";
        }
        let path = self.own_words_path(&rt.gemini_live_model, reject_voice(rt), text);
        if recording_ready(&path) {
            return "ready";
        }
        if self.own_words_jobs.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&path) {
            return "making";
        }
        if !rt.gemini_key_set() {
            return "no_key";
        }
        if self.own_words_attempt_failed(&path) {
            return "failed";
        }
        "not_made"
    }

    /// Queue a make when there are words, a key, no recording and no job running.
    /// A `.failed` mark is not tried again unless `again` (the owner asked).
    /// The status word is not the queue condition.
    /// Register before returning to the console so its first read sees the queued job.
    pub(crate) fn queue_reject_words(
        self: &Arc<Self>,
        rt: Arc<crate::settings_store::RuntimeSettings>,
        sample_rate: u32,
        again: bool,
    ) -> bool {
        let text = rt.reject_text.trim();
        if text.is_empty() || !rt.gemini_key_set() {
            return false;
        }
        let voice = reject_voice(&rt);
        let path = self.own_words_path(&rt.gemini_live_model, voice, text);
        let busy = self.own_words_jobs.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&path);
        if recording_ready(&path) || busy {
            return false;
        }
        if !again && path.with_extension("failed").exists() {
            return false;
        }
        let Some(job) = self.track_own_words(path.clone(), true) else {
            return false;
        };
        self.clear_own_words_unmade(&path);
        let previews = self.clone();
        tokio::spawn(async move {
            let _job = job;
            if !again {
                prepare_default_reject_clip(&previews, &rt, sample_rate).await;
            }
            let voice = reject_voice(&rt);
            if let Err(e) = previews
                .ensure_own_words_clip(
                    &rt.gemini_keys(),
                    &rt.gemini_live_model,
                    &rt.gemini_thinking_level,
                    voice,
                    rt.lang(),
                    &rt.reject_text,
                    sample_rate,
                    again,
                )
                .await
            {
                warn!("own reject words not made voice={voice}: {e:#}");
            }
        });
        true
    }

    /// What a blocked caller hears, and its words: the owner's own words once
    /// they are recorded in this voice and model, else [Self::cached_reject_clip]
    /// with the language's own sentence ([reject_announce_text]). Reads the
    /// disk only — never Gemini.
    pub fn reject_clip_for(&self, rt: &crate::settings_store::RuntimeSettings, sample_rate: u32) -> Option<(Vec<u8>, String)> {
        let voice = reject_voice(rt);
        if let Some(pcm) = self.own_words_clip(&rt.gemini_live_model, voice, &rt.reject_text) {
            return Some((pcm, rt.reject_text.trim().to_string()));
        }
        self.cached_reject_clip(&rt.gemini_live_model, voice, rt.lang(), sample_rate).map(|pcm| (pcm, reject_announce_text()))
    }

    /// Record the owner's own words once and keep them (`Ok(false)`: they were
    /// there already). The blocked-number announcement: said as a phone
    /// company's recording, kept apart from an opening preview.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_own_words_clip(
        &self,
        api_keys: &[String],
        model: &str,
        thinking_level: &str,
        voice: &str,
        lang: Lang,
        text: &str,
        sample_rate: u32,
        again: bool,
    ) -> Result<bool> {
        let system = EN_REJECT_OWN_WORDS_SYSTEM.get();
        self.ensure_spoken_clip(api_keys, model, thinking_level, voice, lang, text, sample_rate, again, &system, "reject").await
    }

    /// [ensure_own_words_clip] with the caller's system prompt and a separate
    /// file. `kind` is `reject` or `opening`; anything else is the reject file.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_spoken_clip(
        &self,
        api_keys: &[String],
        model: &str,
        thinking_level: &str,
        voice: &str,
        lang: Lang,
        text: &str,
        sample_rate: u32,
        again: bool,
        system: &str,
        kind: &str,
    ) -> Result<bool> {
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "no words of the owner's own");
        let path = self.spoken_words_path(model, voice, text, kind);
        let have = || std::fs::read(&path).ok().filter(|b| b.len() >= 3_200);
        if have().is_some() {
            return Ok(false);
        }
        let failed = path.with_extension("failed");
        if !again && failed.exists() {
            anyhow::bail!("these words did not record right before; the language's own sentence is used");
        }
        let _job = self.track_own_words(path.clone(), false);
        let _one = self.gen_lock.lock().await;
        if have().is_some() {
            return Ok(false);
        }
        if !again && failed.exists() {
            anyhow::bail!("these words did not record right before; the language's own sentence is used");
        }
        let mut mark = UnmadeOnDrop { previews: self, path: path.clone(), ok: false };
        let system: &str = system;
        let label = if kind == "opening" { "opening preview" } else { "own reject words" };
        let code_in = official_stt_in(crate::country_profile::resolve(None, lang), lang);
        let gap = vec![0u8; sample_rate as usize * PIECE_GAP_MS / 1000 * 2];
        let t0 = std::time::Instant::now();
        let mut pcm: Vec<u8> = Vec::new();
        for (i, piece) in speaking_pieces(text).iter().enumerate() {
            let mut strayed = String::new();
            let mut got = None;
            for _ in 0..2 {
                let piece_text = piece.as_str();
                let (clip, heard) = crate::model_plan::run(LIVE_SCOPE, api_keys, &[model], label, None, |key, _| async move {
                    crate::gemini_live::speak_lines_coded(lang, system, &key, model, thinking_level, file_voice(voice), &[piece_text], sample_rate, Some(code_in)).await
                })
                .await?
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                match recording_fits(piece, &clip, &heard, sample_rate, PIECE_MAX_S + 4.0) {
                    Ok(()) => {
                        got = Some(clip);
                        break;
                    }
                    Err(e) => strayed = format!("{e:#}"),
                }
            }
            let Some(clip) = got else {
                if let Some(dir) = failed.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&failed, b"");
                anyhow::bail!("the owner's words did not record right: {strayed}");
            };
            if i > 0 {
                pcm.extend_from_slice(&gap);
            }
            pcm.extend_from_slice(&clip[..clip.len() & !1]);
        }
        anyhow::ensure!(pcm.len() >= 3_200, "Gemini did not speak the owner's words");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_atomic(&path, &pcm)?;
        let _ = std::fs::remove_file(&failed);
        mark.ok = true;
        let took_ms = t0.elapsed().as_millis();
        let audio_ms = pcm.len() * 1000 / (sample_rate as usize * 2).max(1);
        if kind == "opening" {
            info!("opening preview made voice={voice} model={model} took_ms={took_ms} audio_ms={audio_ms}");
        } else {
            info!("own reject words made voice={voice} model={model} took_ms={took_ms} audio_ms={audio_ms}");
        }
        Ok(true)
    }

    /// The blocked-number announcement in `voice` and `lang`: [Self::own_reject_clip],
    /// else, in a region of its own, the language's (made here or the
    /// bundled one) until the region's is made; else, for one of the nine
    /// languages, the bundled English one, better than silence. A language
    /// beyond the nine with words of its own never plays another language's: it
    /// plays nothing until [prepare_reject_clip] makes its own. The call path
    /// only ever reads this — it never calls Gemini.
    pub fn cached_reject_clip(&self, model: &str, voice: &str, lang: Lang, sample_rate: u32) -> Option<Vec<u8>> {
        self.own_reject_clip(model, voice, lang, sample_rate)
            .or_else(|| {
                reject_region(lang)?;
                std::fs::read(self.reject_path(model, voice, lang, None))
                    .ok()
                    .filter(|b| b.len() >= 3_200)
                    .or_else(|| self.bundled_clip(lang, voice, "reject", sample_rate))
            })
            .or_else(|| (!matches!(lang, Lang::Ext(_))).then(|| self.bundled_clip(Lang::En, voice, "reject", sample_rate)).flatten())
    }

    /// Make the announcement once (one short Live session, ~2 s) and keep it on
    /// disk; `Ok(false)` when the language's own was there already (bundled or
    /// made before; the English stand-in does not count).
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_reject_clip(
        &self,
        api_keys: &[String],
        model: &str,
        thinking_level: &str,
        voice: &str,
        lang: Lang,
        sample_rate: u32,
    ) -> Result<bool> {
        if self.own_reject_clip(model, voice, lang, sample_rate).is_some() {
            return Ok(false);
        }
        let _one = self.gen_lock.lock().await;
        if self.own_reject_clip(model, voice, lang, sample_rate).is_some() {
            return Ok(false);
        }
        // Where it goes is settled with the words, before the call: a language
        // pack that comes or goes meanwhile must not rename what was spoken.
        let region = reject_region(lang);
        let path = self.reject_path(model, voice, lang, region);
        let words = reject_announce_text_in(lang);
        let t0 = std::time::Instant::now();
        let system = crate::prompts::scope_plain(&crate::prompts::pack(lang).announce_system, lang, region);
        let (system, words): (&str, &str) = (&system, &words);
        let pcm = crate::model_plan::run(LIVE_SCOPE, api_keys, &[model], "reject announcement", None, |key, _| async move {
            crate::gemini_live::speak_lines_as(lang, system, &key, model, thinking_level, file_voice(voice), &[words], sample_rate).await
        })
        .await?
        .into_iter()
        .next()
        .unwrap_or_default();
        anyhow::ensure!(pcm.len() >= 3_200, "Gemini did not speak the announcement");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_atomic(&path, &pcm)?;
        info!(
            "reject announcement made voice={voice} model={model} took_ms={} audio_ms={}",
            t0.elapsed().as_millis(),
            pcm.len() * 1000 / (sample_rate as usize * 2).max(1)
        );
        Ok(true)
    }
}

/// Blocked numbers: what the caller hears before the line drops, in the
/// agent's language.
pub fn reject_announce_text() -> String {
    reject_announce_text_in(crate::locale::current())
}

pub fn reject_announce_text_in(lang: Lang) -> String {
    crate::locale::phrases(lang).unavailable.to_string()
}

/// Voice of the blocked-number announcement: its own setting, else the AI's voice.
pub fn reject_voice(rt: &crate::settings_store::RuntimeSettings) -> &str {
    match (rt.reject_voice_name.trim(), rt.gemini_voice_name.trim()) {
        ("", "") => crate::gemini_live::default_voice_name(),
        ("", ai) => ai,
        (own, _) => own,
    }
}

/// Have the built-in sentence ready when the current settings may play it.
pub(crate) async fn prepare_default_reject_clip(
    previews: &VoicePreviews,
    rt: &crate::settings_store::RuntimeSettings,
    sample_rate: u32,
) -> bool {
    if !reject_clip_needed(rt) || !rt.gemini_key_set() {
        return true;
    }
    let voice = reject_voice(rt);
    if let Err(e) = previews
        .ensure_reject_clip(
            &rt.gemini_keys(),
            &rt.gemini_live_model,
            &rt.gemini_thinking_level,
            voice,
            rt.lang(),
            sample_rate,
        )
        .await
    {
        warn!("reject announcement not made voice={voice}: {e:#}");
        return false;
    }
    true
}

fn reject_clip_needed(rt: &crate::settings_store::RuntimeSettings) -> bool {
    crate::contacts::blacklist_len() > 0 || !rt.pending_rejects().is_empty() || !rt.answer_unknown_callers
}

/// Prepare the fallback first, then the owner's own words when needed for calls.
/// `true` means the preflight can stop trying for this configuration.
pub async fn prepare_reject_clip(
    previews: &VoicePreviews,
    rt: &crate::settings_store::RuntimeSettings,
    sample_rate: u32,
) -> bool {
    if !prepare_default_reject_clip(previews, rt, sample_rate).await {
        return false;
    }
    let text = rt.reject_text.trim();
    if text.is_empty() || !rt.gemini_key_set() || !reject_clip_needed(rt) {
        return true;
    }
    let voice = reject_voice(rt);
    match previews
        .ensure_own_words_clip(&rt.gemini_keys(), &rt.gemini_live_model, &rt.gemini_thinking_level, voice, rt.lang(), text, sample_rate, false)
        .await
    {
        Ok(_) => true,
        Err(e) => {
            warn!("own reject words not made voice={voice}: {e:#}");
            // Words that strayed twice are not tried again on their own.
            previews.own_words_failed(&rt.gemini_live_model, voice, text)
        }
    }
}

/// Start-up: the voice packs an earlier Bageo downloaded into `root`
/// (`<data>/voices/<id>/`, their list and what an unfinished download left)
/// are no longer read, and they are only samples that can be made again: they
/// go. Never the samples that come with the program (`bundled`), even when the
/// two folders are set to the same place. Returns how many entries went.
pub fn remove_downloaded_packs(root: &Path, bundled: &Path) -> usize {
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    if !root.is_dir() || same(root, bundled) || bundled.starts_with(root) {
        return 0;
    }
    let Ok(dir) = std::fs::read_dir(root) else { return 0 };
    let mut gone = 0;
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let pack_folder = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && name.len() <= 40;
        let leftover = [".incoming-", ".unpack-", ".old-", ".gone-"].iter().any(|p| name.starts_with(p));
        let list = name == "bageo-voices-index.json";
        if !(pack_folder || leftover || list) {
            continue;
        }
        let path = e.path();
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        let done = if is_dir { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        match done {
            Ok(()) => gone += 1,
            Err(err) => warn!("old voice pack {name}: not removed ({err}); tried again at the next start"),
        }
    }
    // The folder itself, when nothing else is in it.
    let _ = std::fs::remove_dir(root);
    if gone > 0 {
        info!("old voice packs removed: {gone} (previews are made with the owner's key when asked)");
    }
    gone
}

/// The words a blocked caller hears with these settings ([VoicePreviews::reject_clip_for]).
pub fn reject_spoken_text(previews: &VoicePreviews, rt: &crate::settings_store::RuntimeSettings) -> String {
    if previews.own_words_clip(&rt.gemini_live_model, reject_voice(rt), &rt.reject_text).is_some() {
        rt.reject_text.trim().to_string()
    } else {
        reject_announce_text()
    }
}

/// The owner's region when `lang`'s prompts
/// are not written for it ([crate::country_profile::is_home]): its announcement
/// is made with that region's accent and kept apart. None in the home place.
fn reject_region(lang: Lang) -> Option<crate::country_profile::Region> {
    crate::country_profile::resolve(None, lang).filter(|r| !crate::country_profile::is_home(*r, lang))
}

/// `agent make-voice-samples [dir]`: record every voice's preview lines and
/// blocked-number announcement in every language into `dir` (default
/// `assets/voices`) — the samples the program ships with, so nobody spends their
/// own Gemini quota on a preview. Needs `GEMINI_API_KEY` (or `GEMINI_API_KEYS`,
/// a comma list used in turn; see [KeyRing]); optional
/// `GEMINI_LIVE_MODEL`, `SAMPLE_RATE` (16000), `VOICE_SAMPLE_JOBS` (voices at once, 4),
/// `VOICE_SAMPLE_LANGS` / `VOICE_SAMPLE_VOICES` (comma lists). Files already there are
/// kept, so a stopped run carries on where it was. Every recording is checked
/// against Gemini's own transcript of it and made again when it strays.
///
/// `VOICE_SAMPLE_REGION` (comma list of region codes, e.g. `tw,us`) records the
/// lines of those regions instead ([crate::voice_lines]), told the region's local
/// ways of talking and the middle talk style ([region_system]), into
/// `dir/<lang>-<region>/`. Without it nothing changes.
pub async fn make_bundle(out: &Path) -> Result<()> {
    use futures_util::StreamExt;
    let ring = KeyRing::from_env();
    anyhow::ensure!(ring.live() > 0, "set GEMINI_API_KEY");
    let model = std::env::var("GEMINI_LIVE_MODEL")
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| crate::gemini_live::default_model().to_string());
    let num = |var: &str, default: u32| std::env::var(var).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default);
    let sr = num("SAMPLE_RATE", 16_000);
    let jobs = num("VOICE_SAMPLE_JOBS", 4).clamp(1, 16) as usize;
    let list = |var: &str| -> Vec<String> {
        std::env::var(var)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let (langs, voices, regions) = (list("VOICE_SAMPLE_LANGS"), list("VOICE_SAMPLE_VOICES"), list("VOICE_SAMPLE_REGION"));
    // What to record: (language, region's code or none).
    let mut targets: Vec<(Lang, Option<String>)> = Vec::new();
    if regions.is_empty() {
        targets.extend(crate::locale::ALL.iter().map(|l| (*l, None)));
    } else {
        for code in &regions {
            let lines = crate::voice_lines::for_region(code).with_context(|| format!("no lines for the region {code} in voices/lines.json"))?;
            let lang = lines.lang().with_context(|| format!("{code}: the language {}", lines.lang))?;
            anyhow::ensure!(crate::country_profile::Region::of_code(code).is_some(), "{code} is not a region of the data pack");
            targets.push((lang, Some(code.trim().to_ascii_lowercase())));
        }
    }
    let todo: Vec<(Lang, Option<String>, &str)> = targets
        .into_iter()
        .filter(|(l, _)| langs.is_empty() || langs.iter().any(|c| c == l.code()))
        .flat_map(|(l, r)| VOICES.iter().map(move |v| (l, r.clone(), v.0)))
        .filter(|(_, _, v)| voices.is_empty() || voices.iter().any(|x| x == v))
        .collect();
    info!(
        "voice samples: {} voice×language to check, model={model} sr={sr} jobs={jobs} keys={} → {}",
        todo.len(),
        ring.live(),
        out.display()
    );
    let (ring, model) = (&ring, &model);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let stop = &stop;
    let failed: Vec<String> = futures_util::stream::iter(todo)
        .map(|(lang, region, voice)| async move {
            let mut last = String::new();
            for attempt in 0..5u64 {
                if attempt > 0 {
                    tokio::time::sleep(std::time::Duration::from_secs(4 * attempt)).await;
                }
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return Some(format!("{}/{voice}: stopped, every key is used up", lang.code()));
                }
                let Some((slot, key)) = ring.pick() else {
                    stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    return Some(format!("{}/{voice}: every key is used up", lang.code()));
                };
                match make_voice(out, key, model, lang, region.as_deref(), voice, sr).await {
                    Ok(()) => {
                        ring.worked(slot);
                        return None;
                    }
                    Err(e) => {
                        let at = region.as_deref().map(|r| format!("-{r}")).unwrap_or_default();
                        last = ring.mask(&format!("{}{at}/{voice}: {e:#}", lang.code()));
                        if quota_error(&last) {
                            ring.refused(slot);
                        }
                        warn!("voice sample try {} failed {last}", attempt + 1);
                    }
                }
            }
            Some(last)
        })
        .buffer_unordered(jobs)
        .filter_map(|r| async move { r })
        .collect()
        .await;
    if stop.load(std::sync::atomic::Ordering::Relaxed) {
        anyhow::bail!("every Gemini key is used up; {} not made", failed.len());
    }
    anyhow::ensure!(failed.is_empty(), "{} not made:\n{}", failed.len(), failed.join("\n"));
    info!("voice samples: all there");
    Ok(())
}

/// The keys of a recording run, used in turn. A key Gemini refuses
/// [QUOTA_STRIKES] times in a row with its limit ([quota_error]) is laid aside;
/// with none left the run stops (no other key is ever tried). Keys are never
/// printed: [Self::mask] takes them out of any text.
struct KeyRing {
    keys: Vec<String>,
    strikes: Vec<std::sync::atomic::AtomicU32>,
    next: std::sync::atomic::AtomicUsize,
}

const QUOTA_STRIKES: u32 = 3;

impl KeyRing {
    /// `GEMINI_API_KEYS` (comma, space or line separated), then `GEMINI_API_KEY`; each once.
    fn from_env() -> Self {
        let mut keys: Vec<String> = Vec::new();
        for var in ["GEMINI_API_KEYS", "GEMINI_API_KEY"] {
            for k in std::env::var(var).unwrap_or_default().split(|c: char| c == ',' || c.is_whitespace()) {
                if !k.is_empty() && !keys.iter().any(|x| x == k) {
                    keys.push(k.to_string());
                }
            }
        }
        Self::new(keys)
    }

    fn new(keys: Vec<String>) -> Self {
        let strikes = keys.iter().map(|_| std::sync::atomic::AtomicU32::new(0)).collect();
        Self { keys, strikes, next: std::sync::atomic::AtomicUsize::new(0) }
    }

    fn laid_aside(&self, i: usize) -> bool {
        self.strikes[i].load(std::sync::atomic::Ordering::Relaxed) >= QUOTA_STRIKES
    }

    /// How many keys can still be used.
    fn live(&self) -> usize {
        (0..self.keys.len()).filter(|i| !self.laid_aside(*i)).count()
    }

    /// The next key in turn that is not laid aside, with its place; None when all are.
    fn pick(&self) -> Option<(usize, &str)> {
        for _ in 0..self.keys.len() {
            let i = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % self.keys.len();
            if !self.laid_aside(i) {
                return Some((i, self.keys[i].as_str()));
            }
        }
        None
    }

    /// The key at `i` did its work: its refusals so far do not count.
    fn worked(&self, i: usize) {
        self.strikes[i].store(0, std::sync::atomic::Ordering::Relaxed);
    }

    /// Gemini refused the key at `i` with its limit.
    fn refused(&self, i: usize) {
        self.strikes[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// `text` without any of the keys.
    fn mask(&self, text: &str) -> String {
        self.keys.iter().fold(text.to_string(), |t, k| t.replace(k.as_str(), "***"))
    }
}

/// Why Gemini could not be used, told from the text of its error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFailKind {
    /// The limit is reached: quota, rate, or the project's spending cap.
    Quota,
    /// The key is not valid, expired or has no permission.
    Key,
    /// Anything else (network, timeout, a model that did not answer).
    Other,
}

impl AiFailKind {
    /// The call-record event for it; `Other` has none.
    pub fn event(self) -> Option<&'static str> {
        match self {
            AiFailKind::Quota => Some("ai_fail_quota"),
            AiFailKind::Key => Some("ai_fail_key"),
            AiFailKind::Other => None,
        }
    }

    /// The kind a call-record event names.
    pub fn from_event(event: &str) -> Option<AiFailKind> {
        match event {
            "ai_fail_quota" => Some(AiFailKind::Quota),
            "ai_fail_key" => Some(AiFailKind::Key),
            _ => None,
        }
    }
}

/// `code` as an HTTP status code: a number of its own (not a piece of `4290` or of an
/// address) that follows a word saying it is a status (`"code":429`, `status 429`,
/// `HTTP/1.1 403`, `error 429`). A bare `429 ms` or `10.0.0.403` is not one.
fn has_status_code(text: &str, code: &str) -> bool {
    let b = text.as_bytes();
    let word_ends_at = |end: usize, words: &[&str]| {
        words.iter().any(|w| {
            end >= w.len()
                && text.is_char_boundary(end - w.len())
                && &text[end - w.len()..end] == *w
                && (end == w.len() || !b[end - w.len() - 1].is_ascii_alphanumeric())
        })
    };
    let skip_back = |mut end: usize, keep: fn(u8) -> bool| {
        while end > 0 && keep(b[end - 1]) {
            end -= 1;
        }
        end
    };
    text.match_indices(code).any(|(i, _)| {
        let end = i + code.len();
        if !((i == 0 || !b[i - 1].is_ascii_digit()) && (end >= b.len() || !b[end].is_ascii_digit())) {
            return false;
        }
        // Up to a few separators (`":`, `: `, a space) between the word and the number.
        let sep = skip_back(i, |c| !c.is_ascii_alphanumeric());
        if i - sep > 4 {
            return false;
        }
        if word_ends_at(sep, &["code", "status", "http", "https", "error"]) {
            return true;
        }
        // `HTTP/1.1 403`: a protocol version sits between the word and the number.
        if sep > 0 && b[sep - 1].is_ascii_digit() {
            let ver = skip_back(sep, |c| c.is_ascii_digit() || c == b'.');
            let before = skip_back(ver, |c| !c.is_ascii_alphanumeric());
            return ver - before <= 2 && word_ends_at(before, &["http", "https"]);
        }
        false
    })
}

/// The kind of failure an error of Gemini's (a close reason, an error body, a
/// connection error) tells: a reached limit, a key that does not work, or neither.
pub fn ai_fail_kind(text: &str) -> AiFailKind {
    let t = text.to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if any(&[
        "spending cap",
        "quota",
        "resource_exhausted",
        "resource exhausted",
        "rate limit",
        "too many requests",
        "billing",
    ]) || has_status_code(&t, "429")
    {
        return AiFailKind::Quota;
    }
    if any(&[
        "api key not valid",
        "api_key_invalid",
        "api key expired",
        "permission_denied",
        "permission denied",
        "unauthenticated",
    ]) || has_status_code(&t, "401")
        || has_status_code(&t, "403")
    {
        return AiFailKind::Key;
    }
    AiFailKind::Other
}

/// Where the model plan keeps the limits of the voices spoken over Live: apart
/// from the text requests, and never a rest of the key for the calls.
const LIVE_SCOPE: &str = "wss://generativelanguage.googleapis.com";

/// An error that says Gemini's limit (rate, quota) is reached.
fn quota_error(text: &str) -> bool {
    ai_fail_kind(text) == AiFailKind::Quota
}

/// The language code Gemini is given when a recording is transcribed: the
/// official Gemini Live code of the language (the settings' own speech codes
/// `zh-TW`, `cmn-CN` and `es-ES` are not on the list; Chinese is `cmn`).
fn official_stt(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhTw | Lang::ZhCn => "cmn",
        Lang::En => "en-US",
        Lang::Ja => "ja-JP",
        Lang::Ko => "ko-KR",
        Lang::Es => "es-US",
        Lang::Fr => "fr-FR",
        Lang::De => "de-DE",
        Lang::Pt => "pt-BR",
        Lang::Ext(e) => e.official(),
    }
}

/// [`official_stt`] in `region`: Portugal uses `pt-PT`, while Brazil and other
/// Portuguese-speaking places keep `pt-BR`.
fn official_stt_in(region: Option<crate::country_profile::Region>, lang: Lang) -> &'static str {
    if lang.is_zh() {
        return "cmn";
    }
    if matches!(lang, Lang::Ext(_)) {
        return official_stt(lang);
    }
    crate::country_profile::stt_in(region, lang)
}

/// The instruction a region's preview lines are recorded with: the language's own
/// ([crate::prompts::Pack::preview_system]), then the region's local ways of talking
/// and the middle cell of the talk-style slider, the same texts a call's prompt
/// takes from the data pack. Situation and tone only; the line stays as given.
fn region_system(base: &str, region: crate::country_profile::Region, lang: Lang) -> String {
    const NOTE_TW: &str = "以上只影響語氣、節奏和客氣程度，台詞本身一個字都不改。";
    let owner = crate::prompts::owner_label(lang, "");
    let ways = crate::country_profile::habits_block(region, lang);
    let style = crate::country_profile::style_line(region, lang, false, 3, &owner);
    // Another place than the one the language's prompts are written for: its own
    // place's accent goes, and the region's identity line goes in front.
    let base = crate::prompts::scope_plain(base, lang, Some(region));
    if ways.is_empty() && style.is_empty() {
        return base;
    }
    let note = match lang {
        Lang::ZhTw => NOTE_TW.to_string(),
        Lang::ZhCn => crate::zh_convert::to_cn(NOTE_TW),
        _ => EN_VOICE_PREVIEW_REGION_SYSTEM.get().to_string(),
    };
    format!("{base}{ways}{style}\n{note}")
}

/// The missing samples of one voice in one language (of one region's lines when `region` is given).
async fn make_voice(out: &Path, key: &str, model: &str, lang: Lang, region: Option<&str>, voice: &str, sr: u32) -> Result<()> {
    let pack = crate::prompts::pack(lang);
    let (dir, previews, preview_system, announce_system, reject, code_in) = match region {
        None => {
            let phrases = crate::locale::phrases(lang);
            let previews: Vec<String> = phrases.preview.iter().map(|l| l.to_string()).collect();
            (
                out.join(lang.base().code()),
                previews,
                pack.preview_system.clone(),
                pack.announce_system.clone(),
                phrases.unavailable.to_string(),
                official_stt(lang).to_string(),
            )
        }
        Some(code) => {
            let lines = crate::voice_lines::for_region(code).with_context(|| format!("no lines for the region {code}"))?;
            let r = crate::country_profile::Region::of_code(code).with_context(|| format!("{code} is not a region of the data pack"))?;
            (
                out.join(crate::voice_lines::folder_id(lang.code(), code)),
                lines.preview.clone(),
                region_system(&pack.preview_system, r, lang),
                crate::prompts::scope_plain(&pack.announce_system, lang, Some(r)),
                lines.reject.clone(),
                lines.gemini_lang.clone(),
            )
        }
    };
    std::fs::create_dir_all(&dir)?;
    let parts = previews
        .iter()
        .enumerate()
        .map(|(i, line)| (i.to_string(), preview_system.as_str(), line.as_str()))
        .chain(std::iter::once(("reject".to_string(), announce_system.as_str(), reject.as_str())));
    for (part, system, line) in parts {
        let path = dir.join(format!("{voice}_{part}.wav"));
        if path.exists() {
            continue;
        }
        let (pcm, heard) = crate::gemini_live::speak_lines_coded(lang, system, key, model, "", voice, &[line], sr, Some(code_in.as_str()))
            .await?
            .into_iter()
            .next()
            .unwrap_or_default();
        let secs = pcm.len() as f32 / (sr as f32 * 2.0);
        recording_fits(line, &pcm, &heard, sr, 14.0).with_context(|| part.clone())?;
        write_atomic(&path, &crate::adpcm::encode_wav(&pcm, sr))?;
        info!("voice sample {}/{voice}_{part} {secs:.1}s heard={heard:?}", dir.file_name().and_then(|n| n.to_str()).unwrap_or(""));
    }
    Ok(())
}

/// A recording (s16le at `sr`) of `line` with Gemini's transcript `heard`
/// says the line: not cut off, and the transcript matches ([says_the_line]);
/// Gemini often sends no transcript, then the length is the check (anything
/// added makes it longer). At most `max_secs` long.
fn recording_fits(line: &str, pcm: &[u8], heard: &str, sr: u32, max_secs: f32) -> Result<()> {
    let secs = pcm.len() as f32 / (sr as f32 * 2.0);
    let (shortest, longest) = reading_time(line);
    anyhow::ensure!(secs >= shortest, "only {secs:.1} s for {line:?}");
    if heard.trim().is_empty() {
        anyhow::ensure!(secs <= longest, "no transcript and {secs:.1} s for {line:?}");
    } else {
        anyhow::ensure!(says_the_line(line, heard), "asked for {line:?}, Gemini said {heard:?}");
    }
    anyhow::ensure!((0.4..=max_secs).contains(&secs), "{secs:.1} s for {line:?}");
    Ok(())
}

/// How long a plain reading of `line` takes at the fastest and the slowest:
/// CJK characters, kana and hangul 0.12–0.4 s, other letters and digits
/// 0.04–0.11 s, plus up to 1.2 s for the pauses.
fn reading_time(line: &str) -> (f32, f32) {
    let (wide, narrow) = line
        .chars()
        .filter(|c| c.is_alphanumeric())
        .fold((0u32, 0u32), |(w, n), c| if c >= '\u{2E80}' { (w + 1, n) } else { (w, n + 1) });
    let (wide, narrow) = (wide as f32, narrow as f32);
    ((0.12 * wide + 0.04 * narrow).max(0.4), 1.2 + 0.4 * wide + 0.11 * narrow)
}

/// Gemini's transcript of a recording against the line it was asked to read: most
/// of the line is there and not much else (it sometimes answers the line or adds
/// to it). Lenient on spelling — transcripts write numbers, kana or Chinese script
/// their own way.
fn says_the_line(line: &str, heard: &str) -> bool {
    let norm = |s: &str| -> Vec<char> {
        crate::zh_convert::to_cn(s)
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let (a, b) = (norm(line), norm(heard));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    // Longest common subsequence.
    let mut prev = vec![0usize; b.len() + 1];
    for x in &a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { cur[j].max(prev[j + 1]) };
        }
        prev = cur;
    }
    let common = prev[b.len()];
    common * 10 >= a.len() * 6 && b.len() <= a.len() + (a.len() * 2 / 5).max(4)
}


/// A voice name safe in a file name (the setting is free text): letters only,
/// else the default voice.
fn file_voice(voice: &str) -> &str {
    let v = voice.trim();
    // `Charon`, `en-gb-csagent-6`: never a dot or a slash.
    if v.len() <= crate::region_voices::MAX_ID
        && v.starts_with(|c: char| c.is_ascii_alphabetic())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        v
    } else {
        crate::gemini_live::default_voice_name()
    }
}

fn write_lines(paths: &[PathBuf], lines: &[Vec<u8>]) -> Result<()> {
    if let Some(dir) = paths.first().and_then(|p| p.parent()) {
        std::fs::create_dir_all(dir)?;
    }
    for (p, pcm) in paths.iter().zip(lines) {
        write_atomic(p, pcm)?;
    }
    Ok(())
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// The sample as a caller hears it: the lines with the caller's gaps between them
/// and the room under all of it (the always-on background sound of an echo-free phone).
/// `bed` = (samples, gain, second of the bed to start at — the same stretch
/// every time). No lines = the room alone, [`BED_ONLY_MS`] long.
pub fn assemble(lines: &[Vec<u8>], bed: Option<(Arc<Vec<i16>>, f32, usize)>, sample_rate: u32) -> Vec<u8> {
    let ms = |m: usize| (sample_rate as usize * m / 1000) * 2;
    let mut pcm: Vec<u8> = Vec::new();
    if lines.is_empty() {
        pcm.resize(ms(BED_ONLY_MS), 0);
    } else {
        pcm.resize(ms(LEAD_MS), 0);
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                pcm.resize(pcm.len() + ms(GAP_MS), 0);
            }
            pcm.extend_from_slice(&line[..line.len() & !1]);
        }
        pcm.resize(pcm.len() + ms(TAIL_MS), 0);
    }
    if let Some((bed, gain, start_s)) = bed {
        let mut mixer = AmbienceMixer::new(bed, gain, start_s * sample_rate as usize, sample_rate);
        for frame in pcm.chunks_mut(ms(40).max(2)) {
            mixer.mix_under(frame, true);
        }
    }
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(pcm: &[u8]) -> f32 {
        let n = (pcm.len() / 2).max(1) as f64;
        let s: f64 = pcm
            .chunks_exact(2)
            .map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])).powi(2))
            .sum();
        (s / n).sqrt() as f32
    }

    /// The opening preview is spoken like a person answering, and kept in a
    /// different file from the blocked-number announcement.
    #[test]
    fn opening_preview_is_not_the_reject_announcement() {
        let sys = opening_speak_system();
        assert!(sys.contains("picked up") && sys.contains("answering the phone"), "{sys}");
        assert!(!sys.to_lowercase().contains("phone company") && !sys.contains("telephone system"), "{sys}");
        let reject = EN_REJECT_OWN_WORDS_SYSTEM.get();
        assert!(reject.contains("telephone system") && reject.to_lowercase().contains("phone company"), "{reject}");
        let dir = std::env::temp_dir().join(format!("vp-opening-path-{}", std::process::id()));
        let p = VoicePreviews::new(dir.join("cache"), dir.join("bundled"));
        let opening = p.opening_words_path("gemini-3.8-live", "Kore", "你好");
        let reject_path = p.own_words_path("gemini-3.8-live", "Kore", "你好");
        assert_ne!(opening, reject_path);
        assert!(opening.to_string_lossy().contains("_opening_"));
        assert!(reject_path.to_string_lossy().contains("_reject_"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn voices_are_unique_and_male_first() {
        let names: std::collections::HashSet<_> = VOICES.iter().map(|v| v.0).collect();
        assert_eq!(names.len(), VOICES.len());
        assert!(valid_voice("Charon") && valid_voice(crate::gemini_live::default_voice_name()));
        assert!(!valid_voice("charon") && !valid_voice("../x") && !valid_voice(""));
        // A voice of a region's list, not any id that looks like one.
        assert!(valid_voice("en-gb-csagent-6") && valid_voice("yue-hk-advisor-1") && valid_voice("ar-eg-tutor-9"));
        assert!(!valid_voice("en-gb-csagent-999") && !valid_voice("EN-GB-CSAGENT-6") && !valid_voice(" en-gb-csagent-6"));
        let first_female = VOICES.iter().position(|v| !v.2).unwrap();
        assert!(VOICES[first_female..].iter().all(|v| !v.2));
        assert_eq!(model_dir("models/gemini-3.8-live"), "gemini-3.8-live");
        assert_eq!(model_dir("a/../b"), "a_.._b");
        // Empty: the default model's folder, not one of its own.
        let default = model_dir(crate::gemini_live::default_model());
        for empty in ["", "  ", "models/"] {
            assert_eq!(model_dir(empty), default, "{empty:?}");
        }
        assert_eq!(model_dir(" models/gemini-4-live "), "gemini-4-live");
        // Never a way out of the previews folder, never too long a name.
        for dots in [".", "..", "...", "models/.", "models/..", " models/models/.. "] {
            assert_eq!(model_dir(dots), default, "{dots:?}");
        }
        assert_eq!(model_dir("../x"), ".._x");
        assert_eq!(model_dir(&"a".repeat(300)).len(), MODEL_DIR_MAX);
        assert_eq!(model_dir("gemini\n\u{1b}[31m-live"), "gemini___31m-live");
    }

    #[test]
    fn sample_has_the_callers_gaps_and_the_room_under_everything() {
        let sr = 16_000u32;
        let line = |secs: usize| -> Vec<u8> {
            (0..sr as usize * secs).flat_map(|i| (if i % 2 == 0 { 8000i16 } else { -8000 }).to_le_bytes()).collect()
        };
        let lines = vec![line(1), line(2), line(1)];
        let dry = assemble(&lines, None, sr);
        let ms = |m: usize| (sr as usize * m / 1000) * 2;
        assert_eq!(dry.len(), ms(LEAD_MS + 2 * GAP_MS + TAIL_MS + 4_000));
        // The caller's turn (gap after line 1) is silent without a room…
        let gap = &dry[ms(LEAD_MS + 1_000 + 200)..ms(LEAD_MS + 1_000 + 1_600)];
        assert_eq!(rms(gap), 0.0);
        // …and carries the room with one.
        let bed = Arc::new((0..sr as usize * 30).map(|i| if i % 3 == 0 { 3000i16 } else { -1500 }).collect::<Vec<_>>());
        let wet = assemble(&lines, Some((bed.clone(), 0.2, 20)), sr);
        assert!(rms(&wet[ms(LEAD_MS + 1_000 + 200)..ms(LEAD_MS + 1_000 + 1_600)]) > 300.0);
        // The room alone, when no voice is asked for.
        let room = assemble(&[], Some((bed, 0.2, 20)), sr);
        assert!(room.len() == ms(BED_ONLY_MS) && rms(&room[ms(1_000)..]) > 300.0);
    }

    #[test]
    fn bed_preview_starts_where_the_bed_says() {
        // A bed that is loud only from 10 s on: starting there is loud at once.
        let sr = 16_000u32;
        let bed = Arc::new((0..sr as usize * 30).map(|i| if i < sr as usize * 10 { 0i16 } else if i % 2 == 0 { 4000 } else { -4000 }).collect::<Vec<_>>());
        let ms = |m: usize| (sr as usize * m / 1000) * 2;
        let late = assemble(&[], Some((bed.clone(), 1.0, 10)), sr);
        let early = assemble(&[], Some((bed, 1.0, 0)), sr);
        assert!(rms(&late[ms(1_000)..ms(3_000)]) > 1000.0);
        assert!(rms(&early[ms(1_000)..ms(3_000)]) < 10.0);
        assert!(crate::ambience::preview_start_s("hospital") != crate::ambience::preview_start_s("home"));
    }

    #[test]
    fn reject_clip_is_read_from_disk_only() {
        let dir = std::env::temp_dir().join(format!("vp-reject-{}", std::process::id()));
        let p = VoicePreviews::new(dir.clone(), dir.join("bundled"));
        let zh = Lang::ZhTw;
        assert!(p.cached_reject_clip("gemini-3.8-live", "Rasalgethi", zh, 16_000).is_none());
        let path = p.reject_path("models/gemini-3.8-live", "Rasalgethi", zh, None);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7u8; 8_000]).unwrap();
        assert_eq!(p.cached_reject_clip("gemini-3.8-live", "Rasalgethi", zh, 16_000).unwrap().len(), 8_000);
        // Per voice: another voice has none yet.
        assert!(p.cached_reject_clip("gemini-3.8-live", "Charon", zh, 16_000).is_none());
        // Per language too.
        assert!(p.cached_reject_clip("gemini-3.8-live", "Rasalgethi", Lang::Ja, 16_000).is_none());
        // A free-text voice setting never escapes the cache directory.
        assert_eq!(file_voice("../../etc"), crate::gemini_live::default_voice_name());
        assert_eq!(file_voice(" Rasalgethi "), "Rasalgethi");
        assert_eq!(file_voice("es-419-podcaster-12"), "es-419-podcaster-12");
        for bad in ["..", "-x", "a.b", "a/b", "a\\b", "1abc", "", "a b"] {
            assert_eq!(file_voice(bad), crate::gemini_live::default_voice_name(), "{bad:?}");
        }
        assert_eq!(file_voice(&"a".repeat(33)), crate::gemini_live::default_voice_name());
        // A region voice's announcement is kept under its own name.
        let path = p.reject_path("gemini-4-live", "de-ch-podcaster-1", zh, None);
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("de-ch-podcaster-1_reject.pcm"));
        assert!(path.starts_with(&dir));
        assert!(reject_announce_text().contains("無法接通"));
        assert!(reject_announce_text_in(Lang::En).contains("not available"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The announcement for an owner in another region than the one the
    /// language's prompts are written for (Malaysia with Traditional Chinese,
    /// the US with Spanish…) is kept apart and recorded with that region's
    /// identity line, no Taiwan accent; the home place's stays where it was.
    #[test]
    fn an_announcement_for_another_region_is_kept_apart_and_said_its_way() {
        use crate::country_profile::Region;
        let p = VoicePreviews::new(PathBuf::from("cache"), PathBuf::from("bundled"));
        let model = "models/gemini-3.8-live";
        assert_eq!(p.reject_path(model, "Kore", Lang::ZhTw, Region::of_code("my")).file_name().unwrap(), "Kore_reject_my.pcm");
        assert_eq!(p.reject_path(model, "Kore", Lang::Es, Region::of_code("us")).file_name().unwrap(), "Kore_reject_us.pcm");
        assert_eq!(p.reject_path(model, "Kore", Lang::ZhTw, None).file_name().unwrap(), "Kore_reject.pcm");
        for (lang, code) in [(Lang::ZhTw, "my"), (Lang::ZhCn, "sg"), (Lang::Es, "us"), (Lang::Pt, "pt"), (Lang::Fr, "ca"), (Lang::En, "sg")] {
            let r = Region::of_code(code);
            let base = &crate::prompts::pack(lang).announce_system;
            let a = crate::prompts::scope_plain(base, lang, r);
            assert!(a.starts_with(&crate::country_profile::identity_line(r.unwrap(), lang)), "{lang:?} {code}: {a}");
            assert!(!a.contains("台灣") && !a.contains("台湾"), "{lang:?} {code}: {a}");
        }
        for (lang, code) in [(Lang::ZhTw, "tw"), (Lang::ZhCn, "cn"), (Lang::En, "us"), (Lang::Fr, "fr")] {
            let base = &crate::prompts::pack(lang).announce_system;
            assert_eq!(&crate::prompts::scope_plain(base, lang, Region::of_code(code)), base, "{lang:?}");
        }
    }

    fn ext(code: &str) -> Lang {
        Lang::Ext(crate::locale::Ext::from_code(code).unwrap_or_else(|| panic!("{code}")))
    }

    /// Recordings that come with the program, English only: `bundled/en/Kore_<part>.wav`.
    fn bundle_english(bundled: &Path, samples: usize) -> usize {
        let tone: Vec<u8> = (0..samples as i32).flat_map(|i| (((i % 40) - 20) as i16 * 500).to_le_bytes()).collect();
        std::fs::create_dir_all(bundled.join("en")).unwrap();
        for part in ["0", "1", "2", "reject"] {
            std::fs::write(bundled.join("en").join(format!("Kore_{part}.wav")), crate::adpcm::encode_wav(&tone, 16_000)).unwrap();
        }
        tone.len()
    }

    #[test]
    fn extended_languages_keep_their_previews_in_their_own_folders() {
        for with_words in [true, false] {
            if with_words {
                crate::locales_store::testing::use_table();
            } else {
                crate::locales_store::testing::use_empty();
            }
            let p = VoicePreviews::new(std::path::PathBuf::from("cache"), std::path::PathBuf::from("bundled"));
            let model = "models/gemini-3.8-live";
            let en = p.paths(model, "Kore", Lang::En);
            let en_reject = p.reject_path(model, "Kore", Lang::En, None);
            for code in ["it", "th", "vi", "ar", "hi"] {
                let l = ext(code);
                let own = p.paths(model, "Kore", l);
                let reject = p.reject_path(model, "Kore", l, None);
                assert_ne!(own, en, "{code} words={with_words}");
                assert_ne!(reject, en_reject, "{code} words={with_words}");
                for path in own.iter().chain([&reject]) {
                    assert_eq!(path.parent().unwrap().file_name().unwrap(), code, "{code} words={with_words}");
                    assert!(!path.starts_with(PathBuf::from("cache").join("gemini-3.8-live").join("en")), "{code}");
                }
            }
            // Core languages keep the places their made previews have always been in.
            for (l, code) in [(Lang::En, "en"), (Lang::Ja, "ja"), (Lang::De, "de"), (Lang::ZhTw, "zh-TW")] {
                let dir = PathBuf::from("cache").join("gemini-3.8-live").join(code);
                assert_eq!(p.paths(model, "Kore", l), (0..LINES).map(|i| dir.join(format!("Kore_{i}.pcm"))).collect::<Vec<_>>(), "{code}");
                assert_eq!(p.reject_path(model, "Kore", l, None), dir.join("Kore_reject.pcm"), "{code}");
            }
        }
        crate::locales_store::testing::use_builtin();
    }

    #[test]
    fn announcement_and_sample_say_the_translation_when_there_is_one() {
        crate::locales_store::testing::use_table();
        // Test translations: it, th, ar, fa have call speech; vi, hi, ru have none.
        for code in ["it", "th", "ar", "fa"] {
            let l = ext(code);
            assert_eq!(reject_announce_text_in(l), crate::locale::phrases(l).unavailable, "{code}");
            assert_ne!(reject_announce_text_in(l), reject_announce_text_in(Lang::En), "{code}");
            assert_ne!(sample_lines(l), sample_lines(Lang::En), "{code}");
            assert!(own_words(l), "{code}");
        }
        assert!(reject_announce_text_in(ext("it")).contains("richiamo"));
        for code in ["vi", "hi", "ru"] {
            let l = ext(code);
            assert_eq!(reject_announce_text_in(l), reject_announce_text_in(Lang::En), "{code}");
            assert_eq!(sample_lines(l), sample_lines(Lang::En), "{code}");
            assert!(!own_words(l), "{code}");
        }
        for l in [Lang::En, Lang::Ja, Lang::Ko, Lang::De, Lang::ZhTw] {
            assert!(own_words(l));
        }
        crate::locales_store::testing::use_empty();
        assert_eq!(reject_announce_text_in(ext("it")), reject_announce_text_in(Lang::En));
        assert!(!own_words(ext("it")));
        crate::locales_store::testing::use_builtin();
    }

    #[tokio::test]
    async fn english_is_never_played_for_the_announcement_of_a_language_with_words() {
        crate::locales_store::testing::use_table();
        let dir = std::env::temp_dir().join(format!("vp-ext-words-{}", uuid::Uuid::new_v4()));
        let p = VoicePreviews::new(dir.join("cache"), dir.join("bundled"));
        let model = "gemini-3.8-live";
        let english = bundle_english(&dir.join("bundled"), 6_000);
        // An English owner made the announcement here before.
        let en_made = p.reject_path(model, "Kore", Lang::En, None);
        std::fs::create_dir_all(en_made.parent().unwrap()).unwrap();
        std::fs::write(&en_made, vec![7u8; 9_000]).unwrap();
        for code in ["it", "th", "ar"] {
            let l = ext(code);
            // Not its own: neither the English cache nor the bundled English sample.
            assert!(p.own_reject_clip(model, "Kore", l, 16_000).is_none(), "{code}");
            assert!(p.disk_lines(model, "Kore", l, 16_000).is_none(), "{code}");
            // On a call, until its own is made, nothing is played: never another
            // language's announcement (the settings make its own, [prepare_reject_clip]).
            assert!(p.cached_reject_clip(model, "Kore", l, 16_000).is_none(), "{code}");
            assert!(english > 0);
            // Made for it: its own folder only, and the English owner is unaffected.
            let own = p.reject_path(model, "Kore", l, None);
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(&own, vec![3u8; 5_000]).unwrap();
            assert_eq!(p.own_reject_clip(model, "Kore", l, 16_000).unwrap().len(), 5_000, "{code}");
            assert_eq!(p.cached_reject_clip(model, "Kore", l, 16_000).unwrap().len(), 5_000, "{code}");
            // Nothing left to make: no Gemini session is started.
            assert!(!p.ensure_reject_clip(&[], model, "", "Kore", l, 16_000).await.unwrap(), "{code}");
        }
        assert_eq!(std::fs::read(&en_made).unwrap().len(), 9_000);
        assert_eq!(p.cached_reject_clip(model, "Kore", Lang::En, 16_000).unwrap().len(), 9_000);
        let _ = std::fs::remove_dir_all(&dir);
        crate::locales_store::testing::use_builtin();
    }

    #[tokio::test]
    async fn a_language_without_words_keeps_reading_english_but_never_from_another_languages_folder() {
        crate::locales_store::testing::use_table();
        let dir = std::env::temp_dir().join(format!("vp-ext-nowords-{}", uuid::Uuid::new_v4()));
        let p = VoicePreviews::new(dir.join("cache"), dir.join("bundled"));
        let model = "gemini-3.8-live";
        let en_made = p.reject_path(model, "Kore", Lang::En, None);
        std::fs::create_dir_all(en_made.parent().unwrap()).unwrap();
        std::fs::write(&en_made, vec![7u8; 9_000]).unwrap();
        for code in ["vi", "hi", "ru"] {
            let l = ext(code);
            // The English owner's cache is not read for it.
            assert!(p.cached_reject_clip(model, "Kore", l, 16_000).is_none(), "{code}");
        }
        // With the bundled English sample, the announcement is English, as before, and counts as there.
        let english = bundle_english(&dir.join("bundled"), 6_000);
        for code in ["vi", "hi", "ru"] {
            let l = ext(code);
            assert_eq!(p.own_reject_clip(model, "Kore", l, 16_000).unwrap().len(), english, "{code}");
            assert_eq!(p.cached_reject_clip(model, "Kore", l, 16_000).unwrap().len(), english, "{code}");
            assert!(!p.ensure_reject_clip(&[], model, "", "Kore", l, 16_000).await.unwrap(), "{code}");
            assert_eq!(p.disk_lines(model, "Kore", l, 16_000).unwrap()[0].len(), english, "{code}");
            // What gets made for it (English words) is kept apart from its own, future, recordings.
            let made = p.reject_path(model, "Kore", l, None);
            assert_eq!(made.file_name().unwrap(), "en_Kore_reject.pcm", "{code}");
            assert_eq!(made.parent().unwrap().file_name().unwrap(), code, "{code}");
            std::fs::create_dir_all(made.parent().unwrap()).unwrap();
            std::fs::write(&made, vec![5u8; 4_000]).unwrap();
            assert_eq!(p.cached_reject_clip(model, "Kore", l, 16_000).unwrap().len(), 4_000, "{code}");
            assert_eq!(p.paths(model, "Kore", l)[0].file_name().unwrap(), "en_Kore_0.pcm", "{code}");
        }
        // Once the language pack arrives its own announcement is still to be made.
        crate::locales_store::testing::use_table();
        assert_eq!(p.reject_path(model, "Kore", ext("it"), None).file_name().unwrap(), "Kore_reject.pcm");
        let _ = std::fs::remove_dir_all(&dir);
        crate::locales_store::testing::use_builtin();
    }

    #[test]
    fn bundled_samples_are_used_per_language_and_rate() {
        let dir = std::env::temp_dir().join(format!("vp-bundled-{}", std::process::id()));
        let bundled = dir.join("bundled");
        let p = VoicePreviews::new(dir.join("cache"), bundled.clone());
        let tone: Vec<u8> = (0..16_000i32).flat_map(|i| (((i % 40) - 20) as i16 * 500).to_le_bytes()).collect();
        std::fs::create_dir_all(bundled.join("ja")).unwrap();
        for part in ["0", "1", "2", "reject"] {
            std::fs::write(bundled.join("ja").join(format!("Kore_{part}.wav")), crate::adpcm::encode_wav(&tone, 16_000)).unwrap();
        }
        let lines = p.bundled_lines(Lang::Ja, "Kore", 16_000).unwrap();
        assert_eq!((lines.len(), lines[0].len()), (LINES, tone.len()));
        assert!(p.bundled_lines(Lang::Ko, "Kore", 16_000).is_none());
        assert!(p.bundled_lines(Lang::Ja, "Charon", 16_000).is_none());
        // Recorded at another rate than the agent runs at: not used.
        assert!(p.bundled_lines(Lang::Ja, "Kore", 8_000).is_none());
        assert!(p.cached_reject_clip("gemini-3.8-live", "Kore", Lang::Ja, 16_000).is_some());
        assert!(p.cached_reject_clip("gemini-3.8-live", "Kore", Lang::ZhTw, 16_000).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn samples_are_what_was_made_here_then_the_bundled_ones_never_an_old_pack() {
        let dir = std::env::temp_dir().join(format!("vp-order-{}", uuid::Uuid::new_v4()));
        let (packs, bundled) = (dir.join("voices"), dir.join("bundled"));
        let p = VoicePreviews::new(dir.join("cache"), bundled.clone());
        let tone = |n: i32| -> Vec<u8> { (0..n).flat_map(|i| (((i % 40) - 20) as i16 * 500).to_le_bytes()).collect() };
        // Each place holds recordings of its own length, so the test can tell where one came from.
        let put = |d: &Path, n: i32| -> usize {
            std::fs::create_dir_all(d).unwrap();
            let wav = crate::adpcm::encode_wav(&tone(n), 16_000);
            for part in ["0", "1", "2", "reject"] {
                std::fs::write(d.join(format!("Kore_{part}.wav")), &wav).unwrap();
            }
            crate::adpcm::decode_wav(&wav).unwrap().1.len()
        };
        let model = "gemini-3.8-live";
        for (lang, region) in [(Lang::ZhTw, "tw"), (Lang::En, "us"), (Lang::Ja, "jp"), (Lang::Es, "latam")] {
            // What an earlier Bageo downloaded is not read.
            put(&packs.join(lang.code().to_ascii_lowercase()), 5_000);
            put(&packs.join(format!("{}-{region}", lang.code()).to_ascii_lowercase()), 6_000);
            assert!(p.disk_lines(model, "Kore", lang, 16_000).is_none(), "{lang:?}");
            assert!(p.own_reject_clip(model, "Kore", lang, 16_000).is_none(), "{lang:?}");
            let b = put(&bundled.join(lang.code()), 4_000);
            assert_eq!(p.disk_lines(model, "Kore", lang, 16_000).unwrap()[1].len(), b, "{lang:?} bundled");
        }
        // Made here before comes first.
        let made = vec![1u8; 9_000];
        for path in p.paths(model, "Kore", Lang::Ja) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &made).unwrap();
        }
        assert_eq!(p.disk_lines(model, "Kore", Lang::Ja, 16_000).unwrap()[0].len(), 9_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_voice_packs_go_at_start_up_and_the_bundled_samples_stay() {
        let dir = std::env::temp_dir().join(format!("vp-oldpacks-{}", uuid::Uuid::new_v4()));
        let (packs, bundled) = (dir.join("voices"), dir.join("assets").join("voices"));
        for d in [packs.join("zh-tw-tw"), packs.join("ja"), packs.join(".unpack-1-x"), bundled.join("en")] {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("Kore_0.wav"), b"x").unwrap();
        }
        std::fs::write(packs.join("bageo-voices-index.json"), b"{}").unwrap();
        std::fs::write(packs.join(".incoming-1-x.zip"), b"x").unwrap();
        // Something that is not a pack stays, and so does the folder then.
        std::fs::write(packs.join("README.txt"), b"x").unwrap();
        assert_eq!(remove_downloaded_packs(&packs, &bundled), 5);
        assert_eq!(std::fs::read_dir(&packs).unwrap().count(), 1);
        assert!(bundled.join("en").join("Kore_0.wav").is_file());
        std::fs::remove_file(packs.join("README.txt")).unwrap();
        assert_eq!(remove_downloaded_packs(&packs, &bundled), 0);
        assert!(!packs.exists(), "an empty folder goes too");
        // Nothing there: nothing to do.
        assert_eq!(remove_downloaded_packs(&packs, &bundled), 0);
        // The data folder set to the program's own samples: never touched.
        assert_eq!(remove_downloaded_packs(&bundled, &bundled), 0);
        assert_eq!(remove_downloaded_packs(&dir.join("assets"), &bundled), 0);
        assert!(bundled.join("en").join("Kore_0.wav").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_are_used_in_turn_and_laid_aside_after_their_limit() {
        for l in crate::locale::ALL {
            assert!(bageo_packs::data::is_official_lang(official_stt(l)), "{l:?}");
        }
        assert_eq!((official_stt(Lang::ZhTw), official_stt(Lang::Es)), ("cmn", "es-US"));
        assert_eq!(official_stt(Lang::Pt), "pt-BR");
        assert_eq!(official_stt_in(crate::country_profile::Region::of_code("pt"), Lang::Pt), "pt-PT");
        assert_eq!(official_stt_in(crate::country_profile::Region::of_code("br"), Lang::Pt), "pt-BR");
        assert_eq!(official_stt_in(None, Lang::Pt), "pt-BR");
        assert!(bageo_packs::data::is_official_lang(official_stt_in(crate::country_profile::Region::of_code("pt"), Lang::Pt)));
        let ring = KeyRing::new(vec!["k-one".into(), "k-two".into(), "k-three".into()]);
        let order: Vec<usize> = (0..4).map(|_| ring.pick().unwrap().0).collect();
        assert_eq!(order, [0, 1, 2, 0]);
        // Two refusals in a row are not enough, and a good recording clears them.
        ring.refused(1);
        ring.refused(1);
        assert_eq!(ring.live(), 3);
        ring.worked(1);
        ring.refused(1);
        ring.refused(1);
        assert_eq!(ring.live(), 3);
        ring.refused(1);
        assert_eq!(ring.live(), 2);
        for _ in 0..6 {
            assert_ne!(ring.pick().unwrap().0, 1);
        }
        for i in [0, 2] {
            for _ in 0..QUOTA_STRIKES {
                ring.refused(i);
            }
        }
        assert!(ring.pick().is_none());
        assert_eq!(ring.live(), 0);
    }

    #[test]
    fn keys_never_show_in_a_message_and_a_limit_is_told_from_other_failures() {
        let ring = KeyRing::new(vec!["AIzaFakeKeyOne".into(), "AQ.FakeKeyTwo".into()]);
        let m = ring.mask("cannot reach wss://x?key=AIzaFakeKeyOne and AQ.FakeKeyTwo: 429");
        assert!(!m.contains("Fake") && m.contains("429"), "{m}");
        assert!(quota_error("HTTP error: 429 Too Many Requests"));
        assert!(quota_error("Gemini setup error: {\"status\":\"RESOURCE_EXHAUSTED\"}"));
        assert!(quota_error("You exceeded your current quota"));
        // A recording that strays, in any language, is not a limit.
        assert!(!quota_error("1: asked for \"もしもし？\", Gemini said \"はい、どちらさまですか\""));
        assert!(!quota_error("0: asked for \"Hola, buenas tardes.\", Gemini said \"Hola\""));
        assert!(!quota_error("reject: only 0.3 s for \"您撥的電話目前無法接聽，請稍後再撥，謝謝。\""));
        assert!(!quota_error("connecting to Gemini timed out"));
    }

    #[test]
    fn a_failure_of_gemini_is_told_a_limit_from_a_key_from_the_rest() {
        use AiFailKind::{Key, Other, Quota};
        let cases: [(&str, AiFailKind); 25] = [
            (
                "Your project has exceeded its monthly spending cap. Please go to AI Studio at https://ai.studio/spend to manage your project spend cap.",
                Quota,
            ),
            ("gemini ws closed before setup: Some(CloseFrame { code: Policy, reason: \"Your project has exceeded its monthly spending cap.\" })", Quota),
            ("gemini setup error: {\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\"}", Quota),
            ("HTTP error: 429 Too Many Requests", Quota),
            ("You exceeded your current quota, please check your plan and billing details", Quota),
            ("Resource exhausted (rate limit)", Quota),
            ("gemini setup error: {\"message\":\"API key not valid. Please pass a valid API key.\",\"status\":\"INVALID_ARGUMENT\",\"reason\":\"API_KEY_INVALID\"}", Key),
            ("API key expired. Please renew the API key.", Key),
            ("gemini server error: {\"code\":403,\"status\":\"PERMISSION_DENIED\"}", Key),
            ("HTTP error: 401 Unauthorized (UNAUTHENTICATED)", Key),
            ("Permission denied on resource project", Key),
            ("cannot reach Gemini: dns error: failed to lookup address information", Other),
            ("connecting to Gemini timed out", Other),
            ("Gemini setup timed out", Other),
            ("gemini ws closed (none) before setup", Other),
            // A number that only holds a status code's digits is not that code.
            ("Gemini produced no audio in 14290 ms (frames 24031)", Other),
            // A bare number is not a status code either.
            ("Gemini produced no audio in 429 ms (frames 24)", Other),
            ("gemini setup timed out after 401 ms", Other),
            ("dial tcp 10.0.0.403:443 refused", Other),
            // A status code is told by the word before it.
            ("{\"code\":429}", Quota),
            ("status: 401", Key),
            ("HTTP 403 Forbidden", Key),
            ("HTTP/1.1 403", Key),
            ("error 429", Quota),
            ("Status Code: 401", Key),
        ];
        for (text, want) in cases {
            assert_eq!(ai_fail_kind(text), want, "{text}");
        }
        assert_eq!(ai_fail_kind(""), Other);
        assert_eq!((Quota.event(), Key.event(), Other.event()), (Some("ai_fail_quota"), Some("ai_fail_key"), None));
        assert_eq!(AiFailKind::from_event("ai_fail_key"), Some(Key));
        assert_eq!(AiFailKind::from_event("persona_ai_fail_hangup"), None);
    }

    /// The announcement of an AI that cannot answer is the blocked-number one:
    /// the language's own recording, else the bundled English one, else none.
    #[test]
    fn the_unavailable_announcement_is_the_languages_own_or_the_english_one() {
        let dir = std::env::temp_dir().join(format!("vp-aifail-{}", uuid::Uuid::new_v4()));
        let bundled = dir.join("bundled");
        let p = VoicePreviews::new(dir.join("cache"), bundled.clone());
        let model = "gemini-3.8-live";
        let langs = [Lang::En, Lang::ZhTw, Lang::ZhCn, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt];
        // Every language records its own length, so the test can tell whose it was.
        let put = |lang: Lang, samples: i32| -> usize {
            let tone: Vec<u8> = (0..samples).flat_map(|i| (((i % 40) - 20) as i16 * 500).to_le_bytes()).collect();
            let d = bundled.join(lang.code());
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("Kore_reject.wav"), crate::adpcm::encode_wav(&tone, 16_000)).unwrap();
            tone.len()
        };
        let lens: Vec<usize> = langs.iter().enumerate().map(|(i, l)| put(*l, 4_000 + 500 * i as i32)).collect();
        for (l, want) in langs.iter().zip(&lens) {
            assert_eq!(p.cached_reject_clip(model, "Kore", *l, 16_000).map(|c| c.len()), Some(*want), "{l:?}");
        }
        // Another voice or another rate: nothing recorded.
        assert!(p.cached_reject_clip(model, "Charon", Lang::Ja, 16_000).is_none());
        assert!(p.cached_reject_clip(model, "Kore", Lang::Ja, 8_000).is_none());
        // A language with no recording of its own plays English's, as a blocked number does.
        for l in &langs[1..] {
            std::fs::remove_file(bundled.join(l.code()).join("Kore_reject.wav")).unwrap();
            assert_eq!(p.cached_reject_clip(model, "Kore", *l, 16_000).map(|c| c.len()), Some(lens[0]), "{l:?}");
        }
        // A language beyond the nine reads English only when it has no words of
        // its own; one that has them never plays English's in their place.
        let vi = Lang::Ext(crate::locale::Ext::from_code("vi").expect("vi"));
        let english = (!own_words(vi)).then_some(lens[0]);
        assert_eq!(p.cached_reject_clip(model, "Kore", vi, 16_000).map(|c| c.len()), english);
        // Nothing recorded at all: nothing to play (and nothing is made: the call path never asks Gemini).
        std::fs::remove_file(bundled.join("en").join("Kore_reject.wav")).unwrap();
        for l in langs.into_iter().chain([vi]) {
            assert!(p.cached_reject_clip(model, "Kore", l, 16_000).is_none(), "{l:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_regions_recording_instruction_has_its_ways_and_talk_style_and_keeps_the_line_fixed() {
        use crate::country_profile::{habits_block, style_line, Region};
        let cases = [
            ("tw", Lang::ZhTw),
            ("cn", Lang::ZhCn),
            ("us", Lang::En),
            ("jp", Lang::Ja),
            ("kr", Lang::Ko),
            ("latam", Lang::Es),
            ("br", Lang::Pt),
            ("fr", Lang::Fr),
            ("de", Lang::De),
        ];
        for (code, lang) in cases {
            let r = Region::of_code(code).unwrap_or_else(|| panic!("region {code}"));
            let base = crate::prompts::pack(lang).preview_system.clone();
            let s = region_system(&base, r, lang);
            // The language's own instruction as it is in its home place; elsewhere
            // it is led by the region's identity line (latam with Spanish).
            assert!(s.starts_with(&crate::prompts::scope_plain(&base, lang, Some(r))), "{code}");
            assert_eq!(s.starts_with(&base), crate::country_profile::is_home(r, lang), "{code}");
            let owner = crate::prompts::owner_label(lang, "");
            for part in [habits_block(r, lang), style_line(r, lang, false, 3, &owner)] {
                assert!(s.contains(part.trim()), "{code}: {part:?}");
            }
            assert!(!s.contains('{') && !s.contains('}'), "{code}");
            // Only tone: the last word is that the line is not changed.
            assert!(s.ends_with(if lang.is_zh() { "不改。" } else { "word for word." }) || s.ends_with("一个字都不改。"), "{code}: {s}");
        }
        // Chinese of the two scripts.
        let r = Region::of_code("tw").unwrap();
        assert!(region_system("x", r, Lang::ZhTw).contains("一個字"));
        assert!(region_system("x", r, Lang::ZhCn).contains("一个字"));
        // Malaysia and Singapore with either Chinese: no Taiwan accent, and the
        // place's own identity line first; Taiwan's own stays as it is.
        for (code, lang) in [("my", Lang::ZhTw), ("my", Lang::ZhCn), ("sg", Lang::ZhTw), ("sg", Lang::ZhCn)] {
            let r = Region::of_code(code).unwrap();
            let p = crate::prompts::pack(lang);
            let s = region_system(&p.preview_system, r, lang);
            let announce = crate::prompts::scope_plain(&p.announce_system, lang, Some(r));
            for t in [&s, &announce] {
                assert!(!t.contains("台灣") && !t.contains("台湾"), "{code} {lang:?}: {t}");
                assert!(t.starts_with(&crate::country_profile::identity_line(r, lang)), "{code} {lang:?}: {t}");
            }
        }
        let p = crate::prompts::pack(Lang::ZhTw);
        assert_eq!(crate::prompts::scope_plain(&p.announce_system, Lang::ZhTw, Region::of_code("tw")), p.announce_system);
    }

    #[test]
    fn recordings_are_checked_against_the_line() {
        assert!(says_the_line("喂？你好。", "喂，你好"));
        assert!(says_the_line("此號碼目前無法接通，請稍後再撥。", "此号码目前无法接通，请稍后再拨"));
        assert!(says_the_line("Hello?", "Hello."));
        // Answered the line instead of reading it, or went on talking.
        assert!(!says_the_line("好，掰掰。", "好的，請問還有什麼需要幫忙的嗎？我可以幫你查一下包裹的狀況"));
        assert!(!says_the_line("Hello?", ""));
        assert!(!says_the_line("Okay, bye.", "Sure! Is there anything else I can help you with today? Have a great one"));
        // Read the line, then went on.
        assert!(!says_the_line("Okay, bye.", "Okay, bye! Is there anything else I can help you with today"));
        assert!(!says_the_line("喂？你好。", "喂？你好。請問有什麼事嗎？"));
        // Kana written for a word the line has in kanji: a few more characters are fine.
        assert!(says_the_line("おかけになった電話は、現在おつなぎできません。", "おかけになった電話はげんざいおつなぎできません"));
        // No transcript: a short word may not run on into a sentence.
        assert!((2.5..3.0).contains(&reading_time("もしもし？").1));
        assert!(reading_time("Okay, bye.").1 < 2.5);
        assert!(reading_time("此號碼目前無法接通，請稍後再撥。").1 > 6.0);
        // Cut off: the announcement cannot be said in 0.7 s.
        assert!(reading_time("此號碼目前無法接通，請稍後再撥。").0 > 1.5);
        assert!(reading_time("Hello?").0 <= 0.5);
    }

    #[test]
    fn own_words_are_cleaned_and_cut_between_letters_as_written_in_every_script() {
        assert_eq!(clean_reject_text("\u{202E}Hello\u{200F}  world\n\t"), "Hello world");
        assert_eq!(clean_reject_text("  \u{200B}\u{200E}\u{2066}\n\r\t "), "");
        assert_eq!(clean_reject_text("a\u{0}b\u{7}c\u{1b}"), "abc");
        // Words of every script stay as they are.
        for s in [
            "此號碼目前不接受推銷電話，謝謝。",
            "おかけになった電話は、現在おつなぎできません。",
            "지금은 전화를 받을 수 없습니다.",
            "Абонент временно недоступен.",
            "Ο συνδρομητής δεν είναι διαθέσιμος.",
            "الرقم المطلوب غير متاح حاليًا.",
            "המספר אינו זמין כרגע.",
            "نمی‌توانم الان جواب بدهم.",
            "यह नंबर अभी उपलब्ध नहीं है।",
            "หมายเลขที่ท่านเรียกไม่สามารถติดต่อได้ในขณะนี้",
            "Lo siento, no acepto llamadas comerciales. 👋",
            "Bitte nicht mehr anrufen 👨‍👩‍👧",
        ] {
            assert_eq!(clean_reject_text(s), s);
        }
        // The Persian joiner and the emoji joiners are kept.
        assert!(clean_reject_text("نمی‌توانم").contains('\u{200C}'));
        assert!(clean_reject_text("👨‍👩‍👧").contains('\u{200D}'));
        // At most 200 letters as written, never a letter cut from its marks.
        for one in ["字", "a", "e\u{0301}", "कि", "ที่", "👨‍👩‍👧", "🇹🇼", "ب"] {
            let kept = clean_reject_text(&one.repeat(REJECT_TEXT_MAX + 30));
            assert_eq!(kept, one.repeat(REJECT_TEXT_MAX), "{one}");
            assert_eq!(kept.graphemes(true).count(), REJECT_TEXT_MAX, "{one}");
        }
        // The same words, the same file; other words, another one.
        assert_eq!(text_tag("謝謝"), text_tag("謝謝"));
        assert_ne!(text_tag("謝謝"), text_tag("谢谢"));
        assert_eq!(text_tag("x").len(), 16);
    }

    #[test]
    fn own_words_are_said_in_short_pieces_cut_where_a_reader_would_pause() {
        let fits = |p: &str| reading_time(p).1 <= PIECE_MAX_S;
        assert_eq!(speaking_pieces("Please do not call again."), ["Please do not call again."]);
        assert_eq!(speaking_pieces("請勿再來電，謝謝。"), ["請勿再來電，謝謝。"]);
        let long_zh = "您好，這裡不接受推銷或貸款電話。如果您有重要的事情，請改用簡訊留言，我會盡快回覆您。謝謝您的體諒，祝您有美好的一天。";
        let long_ja = "ただいま電話に出ることができませんご用件のある方はメッセージを残していただければ折り返しご連絡いたしますのでよろしくお願いいたします";
        let long_th = "ขออภัย ขณะนี้ไม่สะดวกรับสาย กรุณาส่งข้อความไว้ แล้วจะติดต่อกลับโดยเร็วที่สุด ขอบคุณที่โทรมา ขอให้มีวันที่ดี";
        let long_ar = "عذرًا، لا يمكنني الرد على المكالمات التسويقية. إذا كان الأمر مهمًا، أرسل رسالة نصية وسأعاود الاتصال بك في أقرب وقت ممكن. شكرًا لتفهمك؟ مع أطيب التمنيات.";
        let long_hi = "माफ़ कीजिए, मैं अभी फ़ोन नहीं उठा सकता। कृपया संदेश छोड़ दीजिए, मैं जल्दी ही आपको वापस फ़ोन करूँगा। धन्यवाद, आपका दिन शुभ हो।";
        let long_emoji = "Bitte nicht mehr anrufen 👨‍👩‍👧 ".repeat(8);
        for text in [long_zh, long_ja, long_th, long_ar, long_hi, long_emoji.as_str()] {
            let pieces = speaking_pieces(text);
            assert!(pieces.len() > 1, "{text}");
            for p in &pieces {
                assert!(fits(p), "{p}");
                assert!(!p.starts_with(['\u{200D}', '\u{0301}', '\u{093F}', '\u{0E35}']), "{p}");
            }
            // Nothing is lost or added but the spaces between pieces.
            let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(squeeze(&pieces.concat()), squeeze(text), "{text}");
        }
        // A sentence end is where Chinese is cut first.
        assert!(speaking_pieces(long_zh)[0].ends_with('。'), "{:?}", speaking_pieces(long_zh));
    }

    fn reject_settings(text: &str, voice: &str) -> crate::settings_store::RuntimeSettings {
        let mut rt = crate::settings_store::RuntimeSettings::from_base(&crate::config::Settings::from_env());
        rt.gemini_live_model = "gemini-3.8-live".into();
        rt.reject_voice_name = voice.into();
        rt.reject_text = text.into();
        rt
    }

    /// A backup Gemini key with the main key left empty is a key for the
    /// owner's own words, as for calls.
    #[test]
    fn a_backup_key_alone_can_record_the_owners_words() {
        let dir = std::env::temp_dir().join(format!("reject-words-backup-{}", uuid::Uuid::new_v4()));
        let p = VoicePreviews::new(dir.join("cache"), dir.join("bundled"));
        let mut rt = reject_settings("Please do not call again.", "Kore");
        rt.gemini_api_key.clear();
        rt.gemini_api_keys_backup.clear();
        assert_eq!(p.reject_words_status(&rt), "no_key");
        rt.gemini_api_keys_backup = vec!["test-backup-key-only".into()];
        assert_eq!(p.reject_words_status(&rt), "not_made");
        assert_eq!(rt.gemini_keys(), ["test-backup-key-only"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn saved_words_track_their_own_job_and_an_explicit_retry_can_pass_the_failure_mark() {
        let dir = std::env::temp_dir().join(format!("reject-words-status-{}", uuid::Uuid::new_v4()));
        let p = Arc::new(VoicePreviews::new(dir.join("cache"), dir.join("bundled")));
        let generation = p.gen_lock.lock().await;
        for text in ["請勿再來電。", "الرجاء عدم الاتصال.", "กรุณาอย่าโทรมาอีก", "Будь ласка, не телефонуйте."] {
            let mut rt = reject_settings("", "Kore");
            rt.gemini_api_key.clear();
            assert_eq!(p.reject_words_status(&rt), "empty");
            rt.reject_text = text.into();
            assert_eq!(p.reject_words_status(&rt), "no_key");
            assert!(!p.queue_reject_words(Arc::new(rt.clone()), 16_000, true));

            // Hold the generation lock and supply cached PCM before releasing it,
            // so the retry can be tested without contacting Gemini.
            rt.gemini_api_key = "test-key".into();
            let rt = Arc::new(rt);
            let path = p.own_words_path(&rt.gemini_live_model, "Kore", text);
            assert_eq!(p.reject_words_status(&rt), "not_made", "{text}");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path.with_extension("failed"), b"").unwrap();
            assert_eq!(p.reject_words_status(&rt), "failed");
            assert!(!p.queue_reject_words(rt.clone(), 16_000, false));
            assert!(p.queue_reject_words(rt.clone(), 16_000, true));
            assert_eq!(p.reject_words_status(&rt), "making");
            assert!(!p.queue_reject_words(rt.clone(), 16_000, true));
            let mut other = (*rt).clone();
            other.reject_voice_name = "Charon".into();
            assert_eq!(p.reject_words_status(&other), "not_made", "{text}");
            std::fs::write(path, vec![0u8; 3_200]).unwrap();
            assert_eq!(p.reject_words_status(&rt), "ready");
        }
        drop(generation);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !p.own_words_jobs.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn own_words_are_played_once_recorded_and_the_languages_sentence_until_then() {
        let dir = std::env::temp_dir().join(format!("vp-own-words-{}", uuid::Uuid::new_v4()));
        let bundled = dir.join("bundled");
        let p = VoicePreviews::new(dir.join("cache"), bundled.clone());
        let english = bundle_english(&bundled, 6_000);
        let sr = 16_000;
        // No words of the owner's own: exactly what was played before.
        let rt = reject_settings("", "Kore");
        let (pcm, words) = p.reject_clip_for(&rt, sr).unwrap();
        assert_eq!(Some(pcm), p.cached_reject_clip(&rt.gemini_live_model, "Kore", rt.lang(), sr));
        assert_eq!(words, reject_announce_text());
        assert_eq!(reject_spoken_text(&p, &rt), reject_announce_text());
        for text in ["請勿再來電，謝謝。", "Bitte rufen Sie nicht mehr an.", "الرجاء عدم الاتصال مرة أخرى.", "หยุดโทรมาได้แล้ว ขอบคุณ"] {
            // Words not recorded yet: the language's own sentence, never silence.
            let rt = reject_settings(text, "Kore");
            let (pcm, words) = p.reject_clip_for(&rt, sr).unwrap();
            assert_eq!(pcm.len(), english, "{text}");
            assert_eq!(words, reject_announce_text(), "{text}");
            // Recorded: the owner's words, for every SIM and language.
            let own = p.own_words_path(&rt.gemini_live_model, "Kore", text);
            assert!(own.starts_with(dir.join("cache")));
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(&own, vec![9u8; 7_000]).unwrap();
            for lang in ["zh-TW", "en", "ja", "ar"] {
                let mut rt = rt.clone();
                rt.language = lang.into();
                let (pcm, words) = p.reject_clip_for(&rt, sr).unwrap();
                assert_eq!((pcm.len(), words.as_str()), (7_000, text), "{text} {lang}");
            }
            assert_eq!(reject_spoken_text(&p, &rt), text);
            // Nothing left to make: no Gemini session is started (there is no key).
            assert!(!p.ensure_own_words_clip(&[], &rt.gemini_live_model, "", "Kore", rt.lang(), text, sr, false).await.unwrap());
            // Another voice or model needs them made again; until then the
            // language's sentence (Charon has no recording of it here: none).
            let mut other_model = reject_settings(text, "Kore");
            other_model.gemini_live_model = "gemini-4-live".into();
            assert_eq!(p.reject_clip_for(&other_model, sr).map(|c| (c.0.len(), c.1)), Some((english, reject_announce_text())), "{text}");
            assert!(p.reject_clip_for(&reject_settings(text, "Charon"), sr).is_none(), "{text}");
            // Changed words, the same.
            let changed = reject_settings(&format!("{text} 2"), "Kore");
            assert_eq!(p.reject_clip_for(&changed, sr).map(|c| c.1), Some(reject_announce_text()));
        }
        // Words that did not record right are not tried again on their own:
        // calls keep the language's sentence.
        let text = "Nicht mehr anrufen, bitte.";
        let rt = reject_settings(text, "Kore");
        let failed = p.own_words_path(&rt.gemini_live_model, "Kore", text).with_extension("failed");
        std::fs::create_dir_all(failed.parent().unwrap()).unwrap();
        std::fs::write(&failed, b"").unwrap();
        assert!(p.own_words_failed(&rt.gemini_live_model, "Kore", text));
        let e = p.ensure_own_words_clip(&[], &rt.gemini_live_model, "", "Kore", rt.lang(), text, sr, false).await.unwrap_err();
        assert!(format!("{e:#}").contains("did not record right before"), "{e:#}");
        assert_eq!(p.reject_clip_for(&rt, sr).map(|c| (c.0.len(), c.1)), Some((english, reject_announce_text())));
        // The owner asks again: it is tried (here it stops at the missing key, before any recording).
        let e = p.ensure_own_words_clip(&[], &rt.gemini_live_model, "", "Kore", rt.lang(), text, sr, true).await.unwrap_err();
        assert!(format!("{e:#}").contains("key"), "{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_recording_is_held_to_its_line_in_many_languages() {
        let sr = 16_000u32;
        let secs = |s: f32| vec![0u8; (sr as f32 * s) as usize * 2];
        for (line, heard) in [
            ("請勿再來電，謝謝。", "请勿再来电，谢谢"),
            ("Bitte rufen Sie nicht mehr an.", "Bitte rufen Sie nicht mehr an"),
            ("Пожалуйста, больше не звоните.", "пожалуйста больше не звоните"),
            ("الرجاء عدم الاتصال مرة أخرى.", "الرجاء عدم الاتصال مرة أخرى"),
            ("कृपया दोबारा फ़ोन न करें।", "कृपया दोबारा फ़ोन न करें"),
        ] {
            let (shortest, _) = reading_time(line);
            assert!(recording_fits(line, &secs(shortest + 1.0), heard, sr, 15.0).is_ok(), "{line}");
            // Translated or answered instead of read: refused.
            assert!(recording_fits(line, &secs(shortest + 1.0), "Sure, how can I help you with that today?", sr, 15.0).is_err(), "{line}");
            // Cut off: refused.
            assert!(recording_fits(line, &secs(0.2), heard, sr, 15.0).is_err(), "{line}");
        }
    }

    #[test]
    fn cache_needs_every_line() {
        let dir = std::env::temp_dir().join(format!("vp-test-{}", std::process::id()));
        let p = VoicePreviews::new(dir.clone(), dir.join("bundled"));
        let paths = p.paths("gemini-3.8-live", "Charon", Lang::ZhTw);
        assert!(read_lines(&paths).is_none());
        write_lines(&paths, &[vec![1u8; 4_000], vec![2u8; 4_000], vec![3u8; 4_000]]).unwrap();
        assert_eq!(read_lines(&paths).unwrap()[1][0], 2);
        std::fs::remove_file(&paths[2]).unwrap();
        assert!(read_lines(&paths).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
