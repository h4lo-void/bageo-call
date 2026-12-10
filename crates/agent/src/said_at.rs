// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Where each line of a call's dialogue starts in its recording, so the
//! console can follow the recording line by line and play from a line.
//!
//! A time is a place on the recording (ms from its first sample), counted from
//! the audio written into it, never from a wall clock:
//! - a line of the caller's starts where their voice did, as the call's voice
//!   check heard it ([`caller_voice`]), on the caller track;
//! - a line of the AI's starts where the first audio of its reply was put on
//!   the AI track (the player says when it hands that audio over:
//!   `DownlinkPlayHead::replies_starting`).
//!
//! The whole call, the caller track and the AI track share that timeline.
//!
//! The transcript is written in pieces as speech-to-text comes in and changed
//! after (words not heard are cut, turns never played are dropped, the
//! caller's words are put before the AI's answer to them), so each piece is
//! noted with its time as it comes ([`piece`]). Once the call is over the
//! pieces still in the transcript are found again by their words, and each
//! line of the record (one per speaker run) starts at its earliest piece
//! ([`Said::line_starts`]). A line none of whose pieces has a time gets none.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::heard::CUT_MARK;

/// ms of `bytes` of 16-bit mono audio at `sample_rate`.
pub fn ms_at(sample_rate: u32, bytes: u64) -> u64 {
    bytes.saturating_mul(1000) / (u64::from(sample_rate.max(1)) * 2)
}

/// A call recording's clock: how much of its caller track is written.
pub struct Clock {
    sample_rate: u32,
    caller_bytes: AtomicU64,
}

impl Clock {
    pub fn new(sample_rate: u32) -> Arc<Self> {
        Arc::new(Self { sample_rate, caller_bytes: AtomicU64::new(0) })
    }

    /// The caller track is written up to `bytes`.
    pub fn caller_to(&self, bytes: usize) {
        self.caller_bytes.store(bytes as u64, Ordering::Relaxed);
    }

    fn caller_ms(&self) -> u64 {
        ms_at(self.sample_rate, self.caller_bytes.load(Ordering::Relaxed))
    }
}

/// One piece of the transcript as it came in.
#[derive(Debug, Clone)]
struct Piece {
    caller: bool,
    text: String,
    /// The caller's: where their voice started, and where the recording was
    /// when the words came in.
    onset: Option<u64>,
    arrived: Option<u64>,
    /// The AI's: the reply it is part of.
    reply: Option<u64>,
}

/// What is noted for one transcript.
struct Entry {
    words: Weak<Mutex<String>>,
    /// The phone whose recording clock times the caller's words.
    serial: String,
    pieces: Vec<Piece>,
    /// Where the caller's voice last started.
    onset: Option<u64>,
    /// The AI's reply now coming in.
    reply: Option<u64>,
    /// Every reply named, and where its first audio went once it did.
    replies: HashMap<u64, Option<u64>>,
}

#[derive(Default)]
struct Book {
    /// By the transcript's address.
    calls: HashMap<usize, Entry>,
    /// Each phone's call now recording.
    clocks: HashMap<String, Arc<Clock>>,
}

/// A long call's pieces past this are not noted (lines after get no time).
const MAX_PIECES: usize = 200_000;
/// How far on a line is looked for among the pieces (a piece dropped from the
/// transcript is passed over).
const LOOK_AHEAD: usize = 400;

fn book() -> &'static Mutex<Book> {
    static BOOK: OnceLock<Mutex<Book>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(Book::default()))
}

fn key(words: &Arc<Mutex<String>>) -> usize {
    Arc::as_ptr(words) as *const () as usize
}

/// The entry of `words`, new when there is none (or the one at its address
/// belonged to a transcript since freed).
fn entry<'a>(b: &'a mut Book, words: &Arc<Mutex<String>>) -> &'a mut Entry {
    let k = key(words);
    if b.calls.get(&k).is_none_or(|e| e.words.strong_count() == 0) {
        b.calls.retain(|_, e| e.words.strong_count() > 0);
        b.calls.insert(
            k,
            Entry {
                words: Arc::downgrade(words),
                serial: String::new(),
                pieces: Vec::new(),
                onset: None,
                reply: None,
                replies: HashMap::new(),
            },
        );
    }
    b.calls.get_mut(&k).expect("just put in")
}

/// `serial`'s call records on `clock` from now on.
pub fn phone_clock(serial: &str, clock: &Arc<Clock>) {
    if let Ok(mut b) = book().lock() {
        b.clocks.insert(serial.to_string(), clock.clone());
    }
}

/// The caller started talking `voiced_ms` ago, on the call of `serial` that
/// writes into `words`.
pub fn caller_voice(serial: &str, words: &Option<Arc<Mutex<String>>>, voiced_ms: u64) {
    let (Some(words), Ok(mut b)) = (words.as_ref(), book().lock()) else {
        return;
    };
    let now = b.clocks.get(serial).map(|c| c.caller_ms());
    let e = entry(&mut b, words);
    e.serial = serial.to_string();
    if let Some(now) = now {
        e.onset = Some(now.saturating_sub(voiced_ms));
    }
}

/// A new reply of the AI's starts; its id, for the player to say where its
/// first audio went ([`ai_started`]).
pub fn ai_reply(serial: &str, words: &Option<Arc<Mutex<String>>>) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    if let (Some(words), Ok(mut b)) = (words.as_ref(), book().lock()) {
        let e = entry(&mut b, words);
        e.serial = serial.to_string();
        e.reply = Some(id);
        e.replies.insert(id, None);
    }
    id
}

/// Reply `id`'s first audio is at `ms` on the recording.
pub fn ai_started(id: u64, ms: u64) {
    let Ok(mut b) = book().lock() else {
        return;
    };
    for e in b.calls.values_mut() {
        if let Some(at) = e.replies.get_mut(&id) {
            at.get_or_insert(ms);
            return;
        }
    }
}

/// A piece of the transcript in `words` came in: the caller's or the AI's
/// `text`. `fresh`: the transcript was empty before it (a new call's, or all of
/// it dropped), so the pieces noted before are no longer in it.
pub fn piece(words: &Arc<Mutex<String>>, caller: bool, text: &str, fresh: bool) {
    let Ok(mut b) = book().lock() else {
        return;
    };
    let serial = b.calls.get(&key(words)).filter(|e| e.words.strong_count() > 0).map(|e| e.serial.clone());
    let now = serial.and_then(|s| b.clocks.get(&s).map(|c| c.caller_ms()));
    let e = entry(&mut b, words);
    if fresh {
        e.pieces.clear();
    }
    if e.pieces.len() >= MAX_PIECES {
        return;
    }
    e.pieces.push(Piece {
        caller,
        text: text.trim().to_string(),
        onset: if caller { e.onset } else { None },
        arrived: if caller { now } else { None },
        reply: if caller { None } else { e.reply },
    });
}

/// What was noted for a transcript, taken once its call is over.
#[derive(Debug, Default)]
pub struct Said {
    pieces: Vec<Piece>,
    replies: HashMap<u64, Option<u64>>,
}

/// What was noted for `words` (once: a next call starts over).
pub fn take(words: &Arc<Mutex<String>>) -> Said {
    let Ok(mut b) = book().lock() else {
        return Said::default();
    };
    match b.calls.remove(&key(words)) {
        Some(e) if e.words.strong_count() > 0 => Said { pieces: e.pieces, replies: e.replies },
        _ => Said::default(),
    }
}

impl Said {
    /// Where each line of the record starts (ms on the recording), for the
    /// transcript `raw` as it was at the end, by the lines
    /// `merge_dialogue_fragments` makes of it; `lines` is how many the record
    /// has. Empty when they do not agree or no line has a time.
    pub fn line_starts(&self, raw: &str, lines: usize) -> Vec<Option<u64>> {
        let runs = crate::gemini_live::dialogue_runs(raw);
        if runs.len() != lines {
            return Vec::new();
        }
        let found = self.find_pieces(raw);
        let mut last_caller: Option<u64> = None;
        let mut last_ai: Option<u64> = None;
        let mut out = Vec::with_capacity(runs.len());
        for run in &runs {
            let pieces: Vec<&Piece> = run.from.iter().filter_map(|i| found.get(*i).copied().flatten()).map(|j| &self.pieces[j]).collect();
            // A line starts after the one of the same side before it: the
            // caller's next sentence in the same breath, or the rest of a reply
            // the caller talked into, has no start of its own.
            let start = if run.caller {
                let after = |t: &u64| last_caller.is_none_or(|l| *t > l);
                let earliest = |f: fn(&Piece) -> Option<u64>| pieces.iter().filter_map(|p| f(p)).filter(|t| after(t)).min();
                earliest(|p| p.onset).or_else(|| earliest(|p| p.arrived))
            } else {
                pieces
                    .iter()
                    .filter_map(|p| p.reply.and_then(|r| self.replies.get(&r).copied().flatten()))
                    .filter(|t| last_ai.is_none_or(|l| *t > l))
                    .min()
            };
            if start.is_some() {
                if run.caller {
                    last_caller = start;
                } else {
                    last_ai = start;
                }
            }
            out.push(start);
        }
        if out.iter().all(Option::is_none) {
            return Vec::new();
        }
        out
    }

    /// For each line of `raw`, the piece it is (by index): the next of its side
    /// with the same words, or that its words begin (an AI line cut off where
    /// the caller heard no more ends in [`CUT_MARK`]).
    fn find_pieces(&self, raw: &str) -> Vec<Option<usize>> {
        let mut next = [0usize; 2];
        raw.lines()
            .map(|line| {
                let (label, text) = line.trim_start().split_once('：')?;
                let caller = match label {
                    "對方" => true,
                    "接聽" => false,
                    _ => return None,
                };
                let text = text.trim();
                let heard = text.strip_suffix(CUT_MARK).map(str::trim_end);
                let from = &mut next[usize::from(caller)];
                let j = (*from..self.pieces.len().min(*from + LOOK_AHEAD)).find(|&j| {
                    let p = &self.pieces[j];
                    p.caller == caller && (p.text == text || heard.is_some_and(|h| p.text.starts_with(h)))
                })?;
                *from = j + 1;
                Some(j)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Arc<Mutex<String>> {
        Arc::new(Mutex::new(String::new()))
    }

    /// Writes the transcript as the session does and notes each piece.
    fn add(w: &Arc<Mutex<String>>, caller: bool, text: &str) {
        let mut g = w.lock().unwrap();
        piece(w, caller, text, g.is_empty());
        if !g.is_empty() {
            g.push('\n');
        }
        g.push_str(if caller { "對方：" } else { "接聽：" });
        g.push_str(text);
    }

    fn serial() -> String {
        format!("said-at-{}", uuid::Uuid::new_v4().simple())
    }

    /// The recording's caller track written up to `ms` (16 kHz).
    fn at(clock: &Clock, ms: u64) {
        clock.caller_to((ms * 32) as usize);
    }

    fn starts(w: &Arc<Mutex<String>>) -> Vec<Option<u64>> {
        let raw = w.lock().unwrap().trim().to_string();
        let lines = crate::gemini_live::merge_dialogue_fragments(&raw).lines().count();
        take(w).line_starts(&raw, lines)
    }

    /// A call in several scripts: each line starts where its speaker did — the
    /// caller where their voice started (not when the words came in), the AI
    /// where its reply's first audio went; one line per speaker run, from its
    /// first piece.
    #[test]
    fn each_line_starts_where_its_speaker_did_in_any_script() {
        let calls: [(&str, [&str; 5]); 6] = [
            ("en", ["Hi, I'm calling about ", "your parcel.", "Hello, thanks for calling.", "Is it about the delivery?", "Yes, tomorrow."]),
            ("zh-TW", ["你好，我是", "物流公司的。", "您好，請問有什麼事？", "是包裹的事嗎？", "對，明天送。"]),
            ("ar", ["مرحباً، أتصل ", "بخصوص طردك.", "أهلاً، شكراً لاتصالك.", "هل هو بخصوص التوصيل؟", "نعم، غداً."]),
            ("hi", ["नमस्ते, मैं ", "आपके पार्सल के बारे में।", "नमस्ते, बताइए।", "क्या डिलीवरी के बारे में?", "हाँ, कल।"]),
            ("th", ["สวัสดีครับ โทรมา", "เรื่องพัสดุครับ", "สวัสดีค่ะ มีอะไรคะ", "เรื่องส่งของใช่ไหมคะ", "ใช่ครับ พรุ่งนี้"]),
            ("ru", ["Здравствуйте, я ", "по поводу посылки.", "Здравствуйте, слушаю.", "Это про доставку?", "Да, завтра."]),
        ];
        for (lang, [c1, c2, a1, a2, c3]) in calls {
            let s = serial();
            let clock = Clock::new(16_000);
            phone_clock(&s, &clock);
            let w = Some(words());
            let buf = w.as_ref().unwrap();
            // The caller talks from 1.0 s; their words come in at 2.5 s and 3.0 s.
            at(&clock, 1_800);
            caller_voice(&s, &w, 800);
            at(&clock, 2_500);
            add(buf, true, c1);
            at(&clock, 3_000);
            add(buf, true, c2);
            // The AI answers; its first audio goes on the AI track at 3.9 s.
            let r = ai_reply(&s, &w);
            add(buf, false, a1);
            add(buf, false, a2);
            ai_started(r, 3_900);
            // The caller again from 7.2 s.
            at(&clock, 7_600);
            caller_voice(&s, &w, 400);
            at(&clock, 8_100);
            add(buf, true, c3);
            assert_eq!(starts(buf), vec![Some(1_000), Some(3_900), Some(7_200)], "{lang}");
        }
    }

    /// The caller's STT gave the AI's line back: that line is left out of the
    /// record, and every line after it keeps its own time.
    #[test]
    fn a_left_out_copy_of_the_ai_line_does_not_move_the_times_of_the_lines_after_it() {
        for (lang, c1, a1, echo, a2, c3) in [
            ("en", "I'd like to book a table for two.", "Of course, what time would you like to come in?", "Of course what time would you like to come in", "Sorry, I did not catch that.", "Seven in the evening."),
            ("zh-TW", "我想訂兩個人的位子。", "好的，請問你想幾點過來呢？", "好的 請問你想幾點過來呢", "不好意思，我沒聽清楚。", "晚上七點。"),
            ("ar", "أريد حجز طاولة لشخصين.", "بالتأكيد، في أي ساعة تريد أن تأتي؟", "بالتأكيد في أي ساعة تريد أن تأتي", "آسف، لم أسمع ذلك.", "السابعة مساءً."),
            ("th", "ขอจองโต๊ะสำหรับสองท่านครับ", "ได้ค่ะ จะมากี่โมงดีคะ", "ได้ค่ะจะมากี่โมงดีคะ", "ขอโทษค่ะ ไม่ได้ยินค่ะ", "หนึ่งทุ่มครับ"),
        ] {
            let s = serial();
            let clock = Clock::new(16_000);
            phone_clock(&s, &clock);
            let w = Some(words());
            let buf = w.as_ref().unwrap();
            at(&clock, 1_800);
            caller_voice(&s, &w, 800);
            at(&clock, 2_500);
            add(buf, true, c1);
            let r1 = ai_reply(&s, &w);
            add(buf, false, a1);
            ai_started(r1, 3_900);
            // The caller is hard to hear from 7.7 s; the STT writes the AI's line.
            at(&clock, 8_100);
            caller_voice(&s, &w, 400);
            at(&clock, 8_600);
            add(buf, true, echo);
            let r2 = ai_reply(&s, &w);
            add(buf, false, a2);
            ai_started(r2, 9_000);
            at(&clock, 11_000);
            caller_voice(&s, &w, 400);
            at(&clock, 11_200);
            add(buf, true, c3);
            assert_eq!(starts(buf), vec![Some(1_000), Some(3_900), Some(9_000), Some(10_600)], "{lang}");
        }
    }

    /// The caller's words that came in after the AI began answering are put
    /// before that answer in the transcript: the times stay with the words.
    #[test]
    fn the_callers_words_put_before_the_answer_keep_their_time() {
        let s = serial();
        let clock = Clock::new(16_000);
        phone_clock(&s, &clock);
        let w = Some(words());
        let buf = w.as_ref().unwrap();
        let r0 = ai_reply(&s, &w);
        add(buf, false, "Bonjour, j'écoute.");
        ai_started(r0, 200);
        at(&clock, 2_300);
        caller_voice(&s, &w, 300);
        let r1 = ai_reply(&s, &w);
        add(buf, false, "Oui, bien sûr.");
        ai_started(r1, 4_000);
        // The caller's words came in late: written before the AI's answer.
        at(&clock, 4_200);
        let mut g = buf.lock().unwrap();
        let at_answer = g.find("\n接聽：Oui").unwrap();
        piece(buf, true, "Je voudrais un rendez-vous.", false);
        g.insert_str(at_answer, "\n對方：Je voudrais un rendez-vous.");
        drop(g);
        assert_eq!(starts(buf), vec![Some(200), Some(2_000), Some(4_000)]);
    }

    /// The caller talks into the AI's reply: the AI's voice stops, the words it
    /// did not get to say are cut off its line (greyed in the console), and its
    /// next reply is a new line. The cut line keeps its reply's time, in a
    /// script with spaces and in ones without.
    #[test]
    fn a_reply_cut_off_keeps_its_time_and_the_next_reply_gets_its_own() {
        for (lang, said, cut_in, next) in [
            ("es", ["Le llamo de la clínica ", "para confirmar su cita del martes."], "Perdón, ¿quién?", "De la clínica dental."),
            ("ja", ["お電話ありがとうございます。", "明日の午前中にお届けします。"], "すみません、どちら様？", "配送センターです。"),
            ("ko", ["안녕하세요, 병원입니다. ", "내일 예약 확인차 연락드렸어요."], "네? 누구시라고요?", "병원입니다."),
        ] {
            let s = serial();
            let clock = Clock::new(16_000);
            phone_clock(&s, &clock);
            let w = Some(words());
            let buf = w.as_ref().unwrap();
            at(&clock, 600);
            caller_voice(&s, &w, 400);
            add(buf, true, "Hola?");
            let r = ai_reply(&s, &w);
            let mark = buf.lock().unwrap().len();
            add(buf, false, said[0]);
            add(buf, false, said[1]);
            ai_started(r, 1_500);
            // The caller cuts in at 3.1 s: a third of the reply was heard.
            at(&clock, 3_600);
            caller_voice(&s, &w, 500);
            let cut = crate::heard::cut_ai_words(&mut buf.lock().unwrap(), mark, 0.35).expect("cut");
            assert!(cut.marked && !cut.unheard.is_empty(), "{lang}");
            add(buf, true, cut_in);
            let r2 = ai_reply(&s, &w);
            add(buf, false, next);
            ai_started(r2, 5_000);
            let raw = buf.lock().unwrap().clone();
            assert!(raw.contains(CUT_MARK), "{lang}: {raw}");
            assert_eq!(starts(buf), vec![Some(200), Some(1_500), Some(3_100), Some(5_000)], "{lang}: {raw}");
        }
    }

    /// A reply never played (dropped before its audio went out) and its lines
    /// taken out: the lines after still find their pieces and times.
    #[test]
    fn lines_taken_out_leave_the_others_their_times() {
        let s = serial();
        let clock = Clock::new(8_000);
        phone_clock(&s, &clock);
        let w = Some(words());
        let buf = w.as_ref().unwrap();
        let r0 = ai_reply(&s, &w);
        add(buf, false, "Hallo?");
        ai_started(r0, 100);
        // Its words, never played, go again.
        let mark = buf.lock().unwrap().len();
        let _r1 = ai_reply(&s, &w);
        add(buf, false, "Ich rufe wegen");
        buf.lock().unwrap().truncate(mark);
        clock.caller_to(16 * 2_000);
        caller_voice(&s, &w, 600);
        add(buf, true, "Ja, hallo?");
        let r2 = ai_reply(&s, &w);
        add(buf, false, "Guten Tag!");
        ai_started(r2, 3_000);
        assert_eq!(starts(buf), vec![Some(100), Some(1_400), Some(3_000)]);
    }

    /// A caller's words that came in with no new start of their voice (the
    /// second half of a sentence after the AI's first words) start where they
    /// came in, not back at the start of the first half; and a line without
    /// any time gets none.
    #[test]
    fn a_line_with_no_start_of_its_own_starts_where_its_words_came_in() {
        let s = serial();
        let clock = Clock::new(16_000);
        phone_clock(&s, &clock);
        let w = Some(words());
        let buf = w.as_ref().unwrap();
        at(&clock, 1_500);
        caller_voice(&s, &w, 500);
        add(buf, true, "Привет, это");
        let r = ai_reply(&s, &w);
        add(buf, false, "Да?");
        ai_started(r, 2_000);
        at(&clock, 2_700);
        add(buf, true, "Аня из банка.");
        // AI words of a reply that never got its audio out.
        let _silent = ai_reply(&s, &w);
        add(buf, false, "Слушаю.");
        assert_eq!(starts(buf), vec![Some(1_000), Some(2_000), Some(2_700), None]);
    }

    /// No times at all (a record from before, or another way of answering):
    /// nothing is kept; lines that do not add up to the record's: nothing.
    #[test]
    fn no_times_or_other_lines_keep_nothing() {
        let w = words();
        add(&w, true, "Hello?");
        add(&w, false, "Hi.");
        assert!(starts(&w).is_empty());
        let s = serial();
        let clock = Clock::new(16_000);
        phone_clock(&s, &clock);
        let w = Some(words());
        let buf = w.as_ref().unwrap();
        caller_voice(&s, &w, 0);
        add(buf, true, "Hello?");
        let raw = buf.lock().unwrap().clone();
        assert!(take(buf).line_starts(&raw, 2).is_empty());
    }

    /// A transcript started over (the next call on the same phone) forgets the
    /// last call's pieces; a transcript freed and another made at its address
    /// starts empty too.
    #[test]
    fn a_new_call_starts_over() {
        let s = serial();
        let clock = Clock::new(16_000);
        phone_clock(&s, &clock);
        let w = Some(words());
        let buf = w.as_ref().unwrap();
        let r = ai_reply(&s, &w);
        add(buf, false, "Hello?");
        ai_started(r, 300);
        buf.lock().unwrap().clear();
        let r2 = ai_reply(&s, &w);
        add(buf, false, "Hello?");
        ai_started(r2, 900);
        assert_eq!(starts(buf), vec![Some(900)]);
        assert!(take(buf).pieces.is_empty(), "taken once");
    }

    #[test]
    fn ms_count_the_samples_written() {
        assert_eq!(ms_at(16_000, 32_000), 1_000);
        assert_eq!(ms_at(8_000, 16_000), 1_000);
        assert_eq!(ms_at(48_000, 96), 1);
        assert_eq!(ms_at(0, 10), 5_000);
    }
}
