// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which checklist spec an errand is, before it dials.
//!
//! The small model picks from the open list. Account and complaint words win
//! over the model and are not sent to it. [KindGuess::sure] is the model's
//! result alone: cancel and reschedule are never sure, so the owner confirms
//! those on the card. A code that is not on the open list, or an answer that
//! names none, is no guess and the caller keeps the old path. A timeout, a
//! refused connection, an HTTP error, or a body that is not JSON is
//! [KindRead::Unreachable]: the caller tells the owner, and does not guess,
//! create, or dial. A JSON body that is blocked, empty, or has no JSON in its
//! text is no guess, and the old path stands. The literal read ([kind_of]) is
//! not a fallback. An empty open list, or no Gemini key, does not call the model.

use std::time::Duration;

use crate::core_pack::words::errand_cues::{
    ACCOUNT_ACTION_WORDS, ASK_ALONGSIDE_WORDS, ASK_WORDS, BOOK_FEE_WORDS, BOOK_WORDS, CANCEL_WORDS, CLINIC_CUES, COMPLAINT_WORDS, HOLD_WORDS, NOT_BOOK_WORDS, NOT_CANCEL_WORDS, NOT_CHANGE_WORDS, ORDER_WORDS, REPORT_WORDS,
    RESCHEDULE_WORDS, RESTAURANT_CUES, TRACK_WORDS,
};
use crate::core_pack::words::preflight::{BEAUTY_WORDS, BOOK_WORDS as PLACE_BOOK, CLINIC_WORDS, EATING_WORDS, PLACE_WORDS, REPAIR_WORDS, RESTAURANT_WORDS};
use crate::locale::Lang;
use crate::preflight::has_word;

use super::{enabled, spec, SpecId};

/// A guessed spec. `sure` is the model's result: false when the action would
/// move a booking already made (`cancel`, `reschedule`), so the owner confirms
/// it on the card. True when the model picked another kind on the open list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindGuess {
    pub spec: Option<SpecId>,
    pub sure: bool,
}

/// The kind read before dialing. [KindRead::Unreachable] is not a guess: the
/// model could not be asked, and the caller must say so instead of the old path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindRead {
    Guess(KindGuess),
    Unreachable,
}

/// The literal read. Place first ([PLACE_WORDS], then a restaurant named in
/// the words), even when the task also says it wants to move a booking.
/// Account and complaint words are no spec.
pub fn kind_of(task: &str, lang: Lang) -> KindGuess {
    let _ = lang;
    let low = fold(task);
    if forbidden_low(&low) {
        return none();
    }
    let cues = cues_of(&low);
    let place = place_of(&low).or_else(|| fallback_place(&cues));
    let Some(place) = place else {
        return none();
    };
    let Some(action) = action_of(place, &cues) else {
        return none();
    };
    if !bageo_packs::errand_spec::is_spec(place, action) {
        return none();
    }
    KindGuess {
        spec: Some(SpecId { place, action }),
        sure: !cues.contested && cues.explicit && !moves_booking(action),
    }
}

/// Specs the pack actually has and the hidden setting turns on. Empty when
/// the setting is empty or `off` ([super::DEFAULT_SPECS] is empty until the
/// last batch), so a caller that passes this list adds nothing to the model
/// request.
pub fn open_codes(setting: &str) -> Vec<String> {
    bageo_packs::errand_spec::spec_ids()
        .into_iter()
        .filter(|(place, action)| {
            let id = SpecId { place, action };
            spec(id).is_some() && enabled(id, setting)
        })
        .map(|(place, action)| format!("{place}.{action}"))
        .collect()
}

/// The small model, within `limit` ([crate::preflight::MODEL_TIMEOUT] on the
/// real path). An empty open list, account and complaint words, or no Gemini
/// key, does not call the model: nothing is guessed, the old path stands (a
/// dial with no key still fails as `no_ai`). `keys` are tried in order; a key
/// at its limit or refused moves on. Every key failing that way, a timeout, a
/// refused connection, another HTTP error, or a body that is not JSON is
/// [KindRead::Unreachable]. A JSON answer that names no open spec, or that
/// cannot be classified, is no guess.
#[allow(clippy::too_many_arguments)]
pub async fn kind_alongside(
    http: &reqwest::Client,
    base: &str,
    keys: &[String],
    task: &str,
    known: &crate::preflight::Known,
    lang: Lang,
    setting: &str,
    limit: Duration,
) -> KindRead {
    let specs = open_codes(setting);
    // Account and complaint words, nothing open, or no key: the old path, and no request.
    if specs.is_empty() || forbidden(task) || keys.iter().all(|k| k.trim().is_empty()) {
        return KindRead::Guess(none());
    }
    let refs: Vec<&str> = specs.iter().map(String::as_str).collect();
    let local = crate::preflight::local_with(task, known);
    match crate::preflight::model_spec_code(http, base, keys, task, &local, known, lang, &refs, limit).await {
        crate::preflight::SpecRead::Unreachable => KindRead::Unreachable,
        crate::preflight::SpecRead::Answered(code) => {
            let model = code.as_deref().and_then(|c| in_list(c, &refs));
            KindRead::Guess(from_model(model))
        }
    }
}

/// The model's pick. Sure unless it would move a booking already made.
fn from_model(model: Option<SpecId>) -> KindGuess {
    match model {
        Some(picked) => KindGuess { spec: Some(picked), sure: !moves_booking(picked.action) },
        None => none(),
    }
}

fn none() -> KindGuess {
    KindGuess { spec: None, sure: false }
}

fn moves_booking(action: &str) -> bool {
    action == "cancel" || action == "reschedule"
}

/// A complaint or an account matter: no spec, even when the owner picked one.
/// The errand still goes, on the old path.
pub fn forbidden(task: &str) -> bool {
    forbidden_low(&fold(task))
}

fn forbidden_low(low: &str) -> bool {
    hit(low, &ACCOUNT_ACTION_WORDS) || hit(low, &COMPLAINT_WORDS)
}

fn fold(text: &str) -> String {
    text.to_lowercase().replace('\u{307}', "")
}

struct Cues {
    cancel: bool,
    reschedule: bool,
    ask: bool,
    order: bool,
    hold: bool,
    track: bool,
    report: bool,
    book: bool,
    /// Two action cues at once: do not pretend the priority winner is sure.
    contested: bool,
    /// An action word matched. The place's default action alone is not this.
    explicit: bool,
}

fn cues_of(low: &str) -> Cues {
    let not_cancel = hit(low, &NOT_CANCEL_WORDS);
    let not_change = hit(low, &NOT_CHANGE_WORDS);
    // 「不用訂位費」is about a fee, not「不用訂位」.
    let not_book = hit(&without(low, &BOOK_FEE_WORDS), &NOT_BOOK_WORDS);
    let cancel = hit(low, &CANCEL_WORDS) && !not_cancel;
    let reschedule = hit(low, &RESCHEDULE_WORDS) && !not_change;
    // 「不要取消」is the same shape as 「先不要改」: not that action. The 訂位
    // it mentions is the booking already made, so it is not a new booking
    // either. Ask, and let the owner say what they do want.
    let ask = hit(low, &ASK_WORDS) || not_change || not_book || not_cancel;
    let order = hit(low, &ORDER_WORDS);
    let hold = hit(low, &HOLD_WORDS);
    let track = hit(low, &TRACK_WORDS);
    let report = hit(low, &REPORT_WORDS);
    let book = hit(low, &BOOK_WORDS) && !not_book && !not_cancel;
    let flagged = [cancel, reschedule, ask, order, hold, track, report, book].into_iter().filter(|on| *on).count();
    Cues { cancel, reschedule, ask, order, hold, track, report, book, contested: flagged > 1, explicit: flagged > 0 }
}

/// Place before action. [PLACE_WORDS] first, so a change word does not throw
/// the shop away. A named shop (a restaurant named as one, a clinic, a salon)
/// wins over a generic seat word. 「位子」「空位」also sit in the restaurant
/// cues, and must not turn 「看醫生，問有沒有位子」into a restaurant.
fn place_of(low: &str) -> Option<&'static str> {
    named_place(low).or_else(|| generic_seat(low).then_some("restaurant"))
}

/// A place the words name as one: not a seat word alone.
fn named_place(low: &str) -> Option<&'static str> {
    if let Some(&(place, _)) = PLACE_WORDS.iter().find(|(_, words)| words.iter().any(|w| has_word(low, w))) {
        return Some(place);
    }
    if restaurant_named(low) {
        return Some("restaurant");
    }
    if has_any(low, &CLINIC_WORDS) || hit(low, &CLINIC_CUES) {
        return Some("clinic");
    }
    if has_any(low, &BEAUTY_WORDS) {
        return Some("beauty");
    }
    if has_any(low, &REPAIR_WORDS) {
        return Some("repair");
    }
    None
}

/// What the words say beyond doubt: a place named as one, and one action
/// word with no other beside it. A seat word alone, a place only guessed
/// from a change or a question, or the place's usual action is not in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClearRead {
    pub place: Option<&'static str>,
    pub action: Option<&'static str>,
}

/// The [ClearRead] of a task. Nothing for an account or a complaint.
pub fn clear_read(task: &str) -> ClearRead {
    let low = fold(task);
    if forbidden_low(&low) {
        return ClearRead::default();
    }
    let cues = cues_of(&low);
    let action = if cues.explicit && !cues.contested { cue_action(&cues) } else { None };
    // A question asked beside it ("問幾點開門順便訂位"): the action is not clear.
    let action = action.filter(|a| *a == "ask" || !hit(&low, &ASK_ALONGSIDE_WORDS));
    // Two places named ("訂餐廳，順便叫車"): neither is clear.
    let mut places: Vec<&'static str> = PLACE_WORDS.iter().filter(|(_, words)| words.iter().any(|w| has_word(&low, w))).map(|(p, _)| *p).collect();
    for (named, place) in [
        (restaurant_named(&low), "restaurant"),
        (has_any(&low, &CLINIC_WORDS) || hit(&low, &CLINIC_CUES), "clinic"),
        (has_any(&low, &BEAUTY_WORDS), "beauty"),
        (has_any(&low, &REPAIR_WORDS), "repair"),
    ] {
        if named && !places.contains(&place) {
            places.push(place);
        }
    }
    let place = match places.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    ClearRead { place, action }
}

/// A spec picked by the owner (or carried by the model's read) goes against
/// the task's [ClearRead]: another place named, or another action word that
/// place has. A literal read that is only a guess never overrules a pick.
pub fn clashes(id: SpecId, task: &str) -> bool {
    let read = clear_read(task);
    read.place.is_some_and(|p| p != id.place) || read.action.is_some_and(|a| a != id.action && bageo_packs::errand_spec::is_spec(id.place, a))
}

fn cue_action(cues: &Cues) -> Option<&'static str> {
    [
        (cues.cancel, "cancel"),
        (cues.reschedule, "reschedule"),
        (cues.ask, "ask"),
        (cues.order, "order"),
        (cues.hold, "hold"),
        (cues.track, "track"),
        (cues.report, "report"),
        (cues.book, "book"),
    ]
    .into_iter()
    .find_map(|(on, action)| on.then_some(action))
}

fn restaurant_named(low: &str) -> bool {
    has_any(low, &RESTAURANT_WORDS)
        || RESTAURANT_CUES.iter().flat_map(|(_, words)| words.iter()).any(|w| !generic_seat_word(w) && has_word(low, w))
        || (has_any(low, &EATING_WORDS) && has_any(low, &PLACE_BOOK))
}

fn generic_seat(low: &str) -> bool {
    RESTAURANT_CUES.iter().flat_map(|(_, words)| words.iter()).any(|w| generic_seat_word(w) && has_word(low, w))
}

fn generic_seat_word(w: &str) -> bool {
    matches!(w, "位子" | "空位" | "有沒有位" | "有没有位子" | "有没有位")
}

fn fallback_place(cues: &Cues) -> Option<&'static str> {
    if cues.cancel || cues.reschedule {
        Some("change")
    } else if cues.ask {
        Some("inquiry")
    } else {
        None
    }
}

fn action_of(place: &str, cues: &Cues) -> Option<&'static str> {
    let action = if cues.cancel {
        "cancel"
    } else if cues.reschedule {
        "reschedule"
    } else if cues.ask {
        "ask"
    } else if cues.order {
        "order"
    } else if cues.hold {
        "hold"
    } else if cues.track {
        "track"
    } else if cues.report {
        "report"
    } else if cues.book {
        "book"
    } else {
        primary(place)?
    };
    if bageo_packs::errand_spec::is_spec(place, action) {
        Some(action)
    } else {
        primary(place).filter(|p| bageo_packs::errand_spec::is_spec(place, p))
    }
}

fn primary(place: &str) -> Option<&'static str> {
    Some(match place {
        "restaurant" | "clinic" | "beauty" | "pet" | "hotel" | "activity" | "transport" | "home_service" => "book",
        "repair" | "property" => "report",
        "takeout" => "order",
        "shop_order" => "order",
        "tracking" => "track",
        "customer_service" | "government_school" | "inquiry" => "ask",
        _ => return None,
    })
}

fn hit(low: &str, table: &[(&str, &[&str])]) -> bool {
    table.iter().flat_map(|(_, words)| words.iter()).any(|w| has_word(low, w))
}

/// `low` with every word of `table` taken out.
fn without(low: &str, table: &[(&str, &[&str])]) -> String {
    table.iter().flat_map(|(_, words)| words.iter()).fold(low.to_string(), |s, w| s.replace(w, " "))
}

fn has_any(low: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(low, w))
}

fn in_list(code: &str, allowed: &[&str]) -> Option<SpecId> {
    let code = code.trim();
    if !allowed.contains(&code) {
        return None;
    }
    let (place, action) = code.split_once('.')?;
    bageo_packs::errand_spec::spec_ids()
        .into_iter()
        .find(|(p, a)| *p == place && *a == action)
        .map(|(place, action)| SpecId { place, action })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const OPEN: &str = "restaurant.book,restaurant.reschedule,restaurant.cancel,restaurant.ask";

    fn lang(code: &str) -> Lang {
        Lang::parse_any(code).unwrap_or(Lang::En)
    }

    fn guess(task: &str, code: &str) -> KindGuess {
        kind_of(task, lang(code))
    }

    fn pair(g: KindGuess) -> Option<(&'static str, &'static str)> {
        g.spec.map(|s| (s.place, s.action))
    }

    #[test]
    fn checklist_kind_of_positive_and_negative() {
        let book = [
            ("幫我訂餐廳，明晚七點兩位", "zh-TW"),
            ("帮我订餐厅，明晚七点", "zh-CN"),
            ("Book a table at the restaurant tomorrow", "en"),
            ("レストランを予約したい", "ja"),
            ("식당 예약 부탁해요", "ko"),
            ("Reservar una mesa en el restaurante", "es"),
            ("Réserver une table au restaurant", "fr"),
            ("Einen Tisch im Restaurant reservieren", "de"),
            ("Reservar uma mesa no restaurante", "pt"),
            ("احجز طاولة في المطعم", "ar"),
            ("Забронируйте столик в ресторане", "ru"),
            ("จองโต๊ะร้านอาหาร", "th"),
            ("रेस्तरां में टेबल बुक करें", "hi"),
            ("Đặt bàn nhà hàng", "vi"),
            ("Pesan meja di restoran", "id"),
        ];
        for (task, code) in book {
            let g = guess(task, code);
            assert_eq!(pair(g), Some(("restaurant", "book")), "{code} {task}");
            assert!(g.sure, "{code} {task}");
        }
        let g = guess("餐廳訂位改到下週三", "zh-TW");
        assert_eq!(pair(g), Some(("restaurant", "reschedule")));
        assert!(!g.sure, "moving a booking is confirmed on the card");
        let g = guess("Reschedule the restaurant reservation", "en");
        assert_eq!(pair(g), Some(("restaurant", "reschedule")));
        assert!(!g.sure);
        let g = guess("取消餐廳的訂位", "zh-TW");
        assert_eq!(pair(g), Some(("restaurant", "cancel")));
        assert!(!g.sure);
        let g = guess("Cancel the restaurant reservation", "en");
        assert_eq!(pair(g), Some(("restaurant", "cancel")));
        assert!(!g.sure);
        let g = guess("問一下餐廳還有沒有位子", "zh-TW");
        assert_eq!(pair(g), Some(("restaurant", "ask")));
        assert!(g.sure);

        // A change word does not throw the shop away.
        assert_eq!(pair(guess("餐廳的訂位要改期", "zh-TW")), Some(("restaurant", "reschedule")));

        // Negatives: not the action the inner word looks like, or no spec.
        let ask_not_change = ["先不要改", "不是改期"];
        for task in ask_not_change {
            let g = guess(task, "zh-TW");
            assert_eq!(g.spec.map(|s| s.action), Some("ask"), "{task}");
            assert_ne!(g.spec.map(|s| s.action), Some("reschedule"), "{task}");
        }
        let g = guess("只是問有沒有位子", "zh-TW");
        assert_eq!(g.spec.map(|s| s.action), Some("ask"));
        assert_ne!(g.spec.map(|s| s.place), Some("change"));
        assert_ne!(pair(g), Some(("restaurant", "book")));
        assert_eq!(guess("查餘額", "zh-TW").spec, None);
        assert_eq!(guess("我要投訴", "zh-TW").spec, None);
        assert_eq!(guess("Check the account balance", "en").spec, None);
        assert_eq!(guess("I want to complain", "en").spec, None);
        for (task, code) in [
            ("أريد الشكوى", "ar"),
            ("хочу пожаловаться", "ru"),
            ("ต้องการร้องเรียน", "th"),
            ("शिकायत करनी है", "hi"),
            ("tôi muốn khiếu nại", "vi"),
            ("saya ingin komplain", "id"),
        ] {
            assert_eq!(guess(task, code).spec, None, "{code} {task}");
        }
    }

    fn one(k: &str) -> Vec<String> {
        vec![k.to_string()]
    }

    fn gemini(text: &str) -> String {
        serde_json::json!({"candidates": [{"content": {"parts": [{"text": text}]}}]}).to_string()
    }

    async fn stand_in(status: u16, delay_ms: u64, body: String) -> (String, Arc<Mutex<String>>) {
        let seen = Arc::new(Mutex::new(String::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen_task = Arc::clone(&seen);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let body = body.clone();
                let seen_task = Arc::clone(&seen_task);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                            if buf.len() >= p + 4 + want {
                                break;
                            }
                        }
                    }
                    if let Ok(mut slot) = seen_task.lock() {
                        *slot = String::from_utf8_lossy(&buf).into_owned();
                    }
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (base, seen)
    }

    async fn ask(task: &str, status: u16, delay_ms: u64, answer: &str, limit: Duration) -> KindRead {
        let (base, _) = stand_in(status, delay_ms, gemini(answer)).await;
        kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), task, &crate::preflight::Known::default(), Lang::ZhTw, OPEN, limit).await
    }

    fn guessed(read: KindRead) -> KindGuess {
        match read {
            KindRead::Guess(g) => g,
            KindRead::Unreachable => panic!("the model could not be reached"),
        }
    }

    #[tokio::test]
    async fn checklist_kind_of_model_agrees_and_disagrees() {
        let agreed = guessed(ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"restaurant.book"}"#, Duration::from_secs(2)).await);
        assert_eq!(pair(agreed), Some(("restaurant", "book")));
        assert!(agreed.sure, "the model picked a booking, so it is sure");
        let split = guessed(ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"restaurant.ask"}"#, Duration::from_secs(2)).await);
        assert_eq!(pair(split), Some(("restaurant", "ask")), "the model wins");
        assert!(split.sure, "sure follows the model, not whether the literal read agreed");
    }

    #[tokio::test]
    async fn checklist_kind_of_forbidden_overrides_the_model() {
        let g = guessed(ask("我要投訴這家餐廳", 200, 5, r#"{"spec":"restaurant.book"}"#, Duration::from_secs(2)).await);
        assert_eq!(g.spec, None);
        assert!(!g.sure);
    }

    #[tokio::test]
    async fn checklist_kind_of_cancel_is_not_sure() {
        let g = guessed(ask("取消餐廳的訂位", 200, 5, r#"{"spec":"restaurant.cancel"}"#, Duration::from_secs(2)).await);
        assert_eq!(pair(g), Some(("restaurant", "cancel")));
        assert!(!g.sure);
        let moved = guessed(ask("餐廳訂位改到下週三", 200, 5, r#"{"spec":"restaurant.reschedule"}"#, Duration::from_secs(2)).await);
        assert_eq!(pair(moved), Some(("restaurant", "reschedule")));
        assert!(!moved.sure);
    }

    /// A readable answer that names nothing on the open list is the old path,
    /// not a guess and not an error. A timeout does not keep the literal read.
    #[tokio::test]
    async fn checklist_kind_of_a_miss_is_the_old_path_and_a_timeout_is_unreachable() {
        let missed = guessed(ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"clinic.book"}"#, Duration::from_secs(2)).await);
        assert_eq!(missed.spec, None, "a code off the list is not a guess");
        let unknown = guessed(ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"nope"}"#, Duration::from_secs(2)).await);
        assert_eq!(unknown.spec, None);
        let empty = guessed(ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":""}"#, Duration::from_secs(2)).await);
        assert_eq!(empty.spec, None, "a readable empty spec is not a guess");

        // The model answers after 5 s; the budget is 80 ms. Done well before
        // that answer is the point, not a tight wall-clock figure (a loaded
        // machine once took 504 ms here).
        let t0 = Instant::now();
        let late = ask("幫我訂餐廳，明晚七點", 200, 5_000, r#"{"spec":"restaurant.ask"}"#, Duration::from_millis(80)).await;
        assert_eq!(late, KindRead::Unreachable);
        assert!(t0.elapsed() < Duration::from_millis(3_000), "waited past the budget: {} ms", t0.elapsed().as_millis());
    }

    #[tokio::test]
    async fn checklist_kind_of_request_hides_sensitive_values() {
        let task = "幫我訂餐廳。電話 0912000111。生日 1990-01-15。地址 123 Fake Street。證件號 A123456789。Birthday 15 January 1990. Address 99 Other Road. +1 202 555 0199";
        let (base, seen) = stand_in(200, 5, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let _ = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), task, &crate::preflight::Known::default(), Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
        let sent = seen.lock().unwrap().clone();
        for secret in ["0912000111", "1990-01-15", "123 Fake Street", "A123456789", "15 January 1990", "99 Other Road", "202 555 0199"] {
            assert!(!sent.contains(secret), "{secret} was sent to the model");
        }
    }

    #[test]
    fn checklist_kind_of_closed_setting_asks_nothing() {
        assert!(open_codes("").is_empty());
        assert!(open_codes("off").is_empty());
        assert_eq!(
            open_codes(OPEN),
            vec!["restaurant.book".to_string(), "restaurant.reschedule".to_string(), "restaurant.cancel".to_string(), "restaurant.ask".to_string()]
        );
    }

    fn redacted(task: &str) -> String {
        crate::preflight::redact_for_model(task)
    }

    #[test]
    fn checklist_kind_of_redacts_a_birth_date_around_the_word() {
        let after = redacted("生日是1990年1月15日 訂蛋糕");
        assert!(!after.contains("1990") && !after.contains("15日"), "{after}");
        assert!(after.contains("訂蛋糕"), "{after}");
        let before = redacted("我1990年1月15日出生，幫我訂位");
        assert!(!before.contains("1990") && !before.contains("15日"), "{before}");
        assert!(before.contains("幫我訂位"), "{before}");
        let en = redacted("Birthday 15 January 1990. Book a table");
        assert!(!en.contains("15 January 1990"), "{en}");
        assert!(en.contains("Book a table"), "{en}");
        // 誕生日 holds 生日; the Japanese word and its particle must still reach the date.
        let ja = redacted("私の誕生日は1990年1月15日です、予約お願い");
        assert!(!ja.contains("1990") && !ja.contains("15日"), "{ja}");
        assert!(ja.contains("予約"), "{ja}");
        let ko = redacted("제 생일은 1990년 1월 15일이에요, 예약해 주세요");
        assert!(!ko.contains("1990"), "{ko}");
        assert!(ko.contains("예약"), "{ko}");
    }

    #[test]
    fn checklist_kind_of_redacts_addresses_and_id_numbers() {
        let en = redacted("Address: 123 Main St, Apt 4, Taipei, Taiwan");
        assert!(!en.contains("123 Main") && !en.contains("Apt 4") && !en.contains("Taipei"), "{en}");
        let zh = redacted("地址：台北市中正區重慶南路一段122號，5樓");
        assert!(!zh.contains("重慶南路") && !zh.contains("122") && !zh.contains("5樓"), "{zh}");
        let long = redacted("地址：台北市大安區敦化南路二段205號16樓之3");
        assert!(!long.contains("205") && !long.contains("16樓"), "{long}");
        let live = redacted("我住在台北市信義區松仁路100號");
        assert!(!live.contains("松仁路") && !live.contains("100"), "{live}");
        let passport = redacted("Passport number: TK1234567");
        assert!(!passport.contains("TK1234567"), "{passport}");
        let tw = redacted("護照號碼 TK1234567");
        assert!(!tw.contains("TK1234567"), "{tw}");
        let license = redacted("driver license number AB123456");
        assert!(!license.contains("AB123456"), "{license}");
    }

    #[test]
    fn checklist_kind_of_keeps_a_booking_time_and_a_birthday_dinner() {
        let dinner = redacted("birthday dinner at 7pm tomorrow for four");
        assert!(dinner.contains("birthday dinner") && dinner.contains("7pm") && dinner.contains("four"), "{dinner}");
        let name = redacted("Book at Dobson's for 4 at 7pm");
        assert!(name.contains("Dobson") && name.contains("7pm") && name.contains("4"), "{name}");
        let iso = redacted("2026-12-25 19:00 4 people");
        assert!(iso.contains("2026-12-25") && iso.contains("19:00") && iso.contains("4 people"), "{iso}");
        let written = redacted("Dec 25 2026 7 30 table for 4");
        assert!(written.contains("Dec 25") && written.contains("2026") && written.contains("7 30") && written.contains("table for 4"), "{written}");
        let party = redacted("慶生餐 7 點 4 位");
        assert!(party.contains("慶生") && party.contains("7") && party.contains("4"), "{party}");
        let meal = redacted("生日餐今晚七點兩位");
        assert!(meal.contains("生日餐") && meal.contains("七點") && meal.contains("兩位"), "{meal}");
        let dropoff = redacted("請送到餐廳訂位");
        assert!(dropoff.contains("餐廳訂位"), "{dropoff}");
    }

    #[test]
    fn checklist_kind_of_a_seat_word_does_not_override_the_place() {
        let clinic = guess("我想掛號看醫生，問有沒有位子", "zh-TW");
        assert_eq!(pair(clinic), Some(("clinic", "ask")));
        assert!(clinic.sure);
        let salon = guess("幫我問美髮院今天有沒有位子", "zh-TW");
        assert_eq!(pair(salon), Some(("beauty", "ask")));
        assert!(salon.sure);
        assert_eq!(pair(guess("問一下餐廳還有沒有位子", "zh-TW")), Some(("restaurant", "ask")));
    }

    /// 「不要取消」is ask, not a new booking. Same shape as 「先不要改」: the
    /// negated action is not the one they want, and 訂位 names the booking
    /// already made. sure=false would still offer 訂位 on the card.
    #[test]
    fn checklist_kind_of_do_not_cancel_is_not_a_new_booking() {
        for task in ["先不要取消餐廳的訂位", "不要取消餐廳訂位"] {
            let g = guess(task, "zh-TW");
            assert_eq!(pair(g), Some(("restaurant", "ask")), "{task} {:?}", pair(g));
            assert_ne!(g.spec.map(|s| s.action), Some("book"), "{task}");
        }
        let en = guess("Don't cancel the restaurant reservation", "en");
        assert_eq!(pair(en), Some(("restaurant", "ask")));
        assert_ne!(en.spec.map(|s| s.action), Some("book"));
        for (task, lang) in [("Please do not cancel the restaurant booking", "en"), ("レストランの予約をキャンセルしないで", "ja")] {
            let g = guess(task, lang);
            assert_eq!(pair(g), Some(("restaurant", "ask")), "{task} {:?}", pair(g));
        }
    }

    #[test]
    fn checklist_kind_of_reads_a_clinic_named_in_other_words() {
        for (task, code) in [
            ("クリニックを予約", "ja"),
            ("歯科の予約をしたい", "ja"),
            ("Reservar cita en la clínica", "es"),
            ("Termin in der Arztpraxis reservieren", "de"),
            ("피부과 예약해 주세요", "ko"),
            ("預約眼科門診", "zh-TW"),
        ] {
            let g = guess(task, code);
            assert_eq!(g.spec.map(|s| s.place), Some("clinic"), "{code} {task}");
        }
        assert_eq!(pair(guess("クリニックを予約", "ja")), Some(("clinic", "book")));
        // A restaurant stays a restaurant; a word that holds one of them is not a clinic.
        assert_eq!(pair(guess("レストランを予約したい", "ja")), Some(("restaurant", "book")));
        assert_ne!(guess("Reserve at the Klinikum café", "de").spec.map(|s| s.place), Some("clinic"));
        assert_ne!(guess("국회의원 사무실에 문의", "ko").spec.map(|s| s.place), Some("clinic"));
    }

    #[test]
    fn checklist_kind_of_complaint_variants_are_no_spec() {
        for task in ["I'd like to complain about the restaurant", "I have a complaint about the restaurant", "tengo una queja del restaurante", "khiếu nại nhà hàng", "жалоба на ресторан"] {
            assert_eq!(guess(task, "en").spec, None, "{task}");
        }
    }

    #[tokio::test]
    async fn checklist_kind_of_account_and_complaint_variants_override_the_model() {
        for task in ["Check my balance", "Transfer money to my account", "Freeze my card", "I'd like to complain about the restaurant", "I have a complaint about the restaurant", "meu saldo", "銀行にお金を振り込んで"] {
            let g = guessed(ask(task, 200, 5, r#"{"spec":"restaurant.book"}"#, Duration::from_secs(2)).await);
            assert_eq!(g.spec, None, "{task}");
            assert!(!g.sure, "{task}");
        }
    }

    /// Audit #18: "do not book" in any form is no booking; 「不是取消」 still
    /// reads as before, and a booking with a wish is still a booking.
    #[test]
    fn checklist_kind_of_a_booking_said_not_to_be_made_is_not_one() {
        for (task, code) in [
            ("Do not book a table at the restaurant", "en"),
            ("不要訂餐廳", "zh-TW"),
            ("不要幫我訂餐廳，先問問營業時間", "zh-TW"),
            ("不要帮我订餐厅", "zh-CN"),
            ("レストランを予約しないで", "ja"),
        ] {
            let g = guess(task, code);
            assert_ne!(g.spec.map(|s| s.action), Some("book"), "{task} {:?}", pair(g));
        }
        assert_eq!(pair(guess("不要幫我訂餐廳，先問問營業時間", "zh-TW")), Some(("restaurant", "ask")));
        // PR #378 review P2: other ways to say it.
        for (task, code) in [
            ("別訂餐廳", "zh-TW"),
            ("別訂位", "zh-TW"),
            ("别订餐厅", "zh-CN"),
            ("I don't want to book a table at the restaurant", "en"),
            ("Don't make a reservation at the restaurant", "en"),
        ] {
            let g = guess(task, code);
            assert_ne!(g.spec.map(|s| s.action), Some("book"), "{task} {:?}", pair(g));
        }
        // A fee is no "do not book": 「不用訂位費」 is not 「不用訂位」.
        let fee = guess("不用訂位費吧，幫我訂餐廳明晚七點兩位", "zh-TW");
        assert_eq!(pair(fee), Some(("restaurant", "book")));
        assert!(fee.sure);
        // PR #378 second review P3: "reserve" said not to.
        for task in [
            "Don't reserve a table at the restaurant, just ask if they have a patio",
            "Please do not reserve a table at the restaurant",
            "Don’t reserve a table at the restaurant",
            "dont reserve a table at the restaurant",
        ] {
            let g = guess(task, "en");
            assert_ne!(g.spec.map(|s| s.action), Some("book"), "{task} {:?}", pair(g));
        }
        assert_eq!(pair(guess("Don't reserve a table at the restaurant, just ask if they have a patio", "en")), Some(("restaurant", "ask")));
        assert_eq!(pair(guess("Reserve a table at the restaurant tomorrow at 7 pm for two", "en")), Some(("restaurant", "book")), "the control: reserve is a booking");
        assert_eq!(pair(guess("幫我訂餐廳，明晚七點兩位", "zh-TW")), Some(("restaurant", "book")));
        assert_eq!(pair(guess("幫我訂餐廳，不要靠窗", "zh-TW")), Some(("restaurant", "book")), "a wish is no 'do not book'");
        assert_eq!(pair(guess("不是取消，是要改期，餐廳訂位改到下週三", "zh-TW")).map(|p| p.1), Some("reschedule"));
    }

    /// Audit #19: closing an account and resetting a password are account
    /// matters: the old path, and the model is not asked at all.
    #[tokio::test]
    async fn checklist_kind_of_account_closing_and_passwords_are_no_spec() {
        for task in ["Please close my account", "I need to reset my account password", "幫我打去銀行關戶", "幫我重設密碼", "パスワードを再設定したい"] {
            assert!(forbidden(task), "{task}");
            let (base, seen) = stand_in(200, 5, gemini(r#"{"spec":"restaurant.book"}"#)).await;
            let g = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), task, &crate::preflight::Known::default(), Lang::En, OPEN, Duration::from_secs(2)).await;
            assert_eq!(g, KindRead::Guess(none()), "{task}");
            assert!(seen.lock().unwrap().is_empty(), "{task}: the model was asked");
        }
        // The control: a booking at a restaurant still reads, and is still sent.
        assert!(!forbidden("Book a table at the restaurant"));
        let (base, seen) = stand_in(200, 5, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let g = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), "Book a table at the restaurant", &crate::preflight::Known::default(), Lang::En, OPEN, Duration::from_secs(2)).await;
        assert_eq!(pair(guessed(g)), Some(("restaurant", "book")));
        assert!(!seen.lock().unwrap().is_empty());
    }

    /// PR #378 review P2 (#19): more ways to close an account or get back in.
    #[test]
    fn checklist_kind_of_more_account_matters_are_no_spec() {
        for task in ["Close the bank account", "I need to reset password", "幫我打去銀行解除帳號鎖定", "忘記登入密碼", "I forgot password for the app", "帮我解锁账号"] {
            assert!(forbidden(task), "{task}");
            assert_eq!(guess(task, "zh-TW").spec, None, "{task}");
        }
        for task in ["Book a table at the restaurant", "幫我訂餐廳，明晚七點兩位", "問餐廳的wifi"] {
            assert!(!forbidden(task), "{task}");
        }
    }

    /// Audits #20, #21: a pick is refused only by words that leave no doubt.
    #[test]
    fn checklist_clashes_only_with_a_clear_read() {
        let id = |place, action| SpecId { place, action };
        // A guess (no action word) never overrules the owner's or the model's pick.
        assert!(!clashes(id("restaurant", "ask"), "餐廳 明晚七點"));
        assert!(!clashes(id("restaurant", "ask"), "幫我問餐廳的營業時間"));
        assert!(clashes(id("restaurant", "book"), "幫我問餐廳的營業時間"), "an ask said outright");
        // Another place named outright.
        assert!(clashes(id("clinic", "book"), "幫我訂餐廳 明晚七點兩位"));
        assert!(!clashes(id("clinic", "ask"), "問有沒有位子"), "a seat word alone names no place");
        assert!(!clashes(id("restaurant", "book"), "Book a table at the restaurant and a taxi"), "two places named: neither is clear");
        // Two action words: not sure enough to refuse either.
        assert!(!clashes(id("restaurant", "book"), "幫我訂餐廳，順便問一下有沒有兒童椅"));
        assert!(clashes(id("restaurant", "cancel"), "訂餐廳 明晚七點 兩位"));
        assert!(!clashes(id("restaurant", "book"), "訂餐廳 明晚七點 兩位"));
        // PR #378 review P2: a question asked beside a booking; the owner's pick of an ask stands.
        for task in ["問幾點開門順便訂位", "問餐廳有沒有素食，順便訂位", "Ask what time the restaurant opens and book a table", "問營業時間順便訂位"] {
            assert!(!clashes(id("restaurant", "ask"), task), "{task}");
            assert!(!clashes(id("restaurant", "book"), task), "{task}");
        }
        // The control: no question beside it, still refused.
        assert!(clashes(id("restaurant", "ask"), "幫我訂餐廳 明晚七點兩位"));
        assert!(clashes(id("restaurant", "ask"), "Book a table at the restaurant tomorrow"));
    }

    /// A readable answer off the open list is the old path. A late answer is not
    /// filled in from the words.
    #[tokio::test]
    async fn checklist_kind_of_an_answer_off_the_list_is_no_guess() {
        let only = "restaurant.book";
        let (base, _) = stand_in(200, 5, gemini(r#"{"spec":"clinic.book"}"#)).await;
        let off = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), "我想預約牙醫", &crate::preflight::Known::default(), Lang::ZhTw, only, Duration::from_secs(2)).await;
        assert_eq!(off, KindRead::Guess(none()), "clinic.book is not on the open list");
        let (base, _) = stand_in(200, 800, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let late = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), "我想預約牙醫", &crate::preflight::Known::default(), Lang::ZhTw, only, Duration::from_millis(80)).await;
        assert_eq!(late, KindRead::Unreachable, "a late model is not a guess");
    }

    /// Timeout, HTTP 500, a dropped connection, and a body that cannot be read
    /// are the same failure: not a guess, and not the literal read.
    #[tokio::test]
    async fn checklist_kind_of_an_unreachable_model_is_not_a_guess() {
        let task = "幫我訂餐廳，明晚七點";
        let http = reqwest::Client::new();
        let known = crate::preflight::Known::default();
        let offline = kind_alongside(&http, "http://127.0.0.1:1", &one("test-key"), task, &known, Lang::ZhTw, OPEN, Duration::from_millis(400)).await;
        assert_eq!(offline, KindRead::Unreachable);
        let refused = ask(task, 500, 5, "no", Duration::from_secs(2)).await;
        assert_eq!(refused, KindRead::Unreachable);
        let garbage = ask(task, 200, 5, "not json at all", Duration::from_secs(2)).await;
        assert_eq!(garbage, KindRead::Guess(none()), "JSON with no spec in the text is a miss");
        let (raw, _) = stand_in(200, 5, "<<<not-json>>>".into()).await;
        let raw_read = kind_alongside(&http, &raw, &one("test-key"), task, &known, Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
        assert_eq!(raw_read, KindRead::Unreachable, "a garbled HTTP body is not a miss");
        let (base, _) = drop_after_request().await;
        let dropped = kind_alongside(&http, &base, &one("test-key"), task, &known, Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
        assert_eq!(dropped, KindRead::Unreachable);
        let no_key = kind_alongside(&http, "http://127.0.0.1:1", &one("  "), task, &known, Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
        assert_eq!(no_key, KindRead::Guess(none()), "no key is the old path, not unreachable");
    }

    /// HTTP 200 Gemini JSON that is blocked, empty, or has no JSON in the text
    /// is a miss (the old path), not a failure to reach the model.
    #[tokio::test]
    async fn a_blocked_or_empty_reply_is_the_old_path() {
        let task = "幫我訂餐廳，明晚七點";
        let bodies = [
            r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#,
            r#"{"candidates":[{"finishReason":"SAFETY","content":{"parts":[{"text":"no"}]}}]}"#,
            r#"{"candidates":[]}"#,
            r#"{"candidates":[{"content":{"parts":[{"text":""}]}}]}"#,
            r#"{"candidates":[{"content":{"parts":[{"text":"I cannot tell"}]}}]}"#,
        ];
        for body in bodies {
            let (base, _) = stand_in(200, 5, body.to_string()).await;
            let read = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), task, &crate::preflight::Known::default(), Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
            assert_eq!(read, KindRead::Guess(none()), "{body}");
        }
    }

    /// One failed attempt is tried again inside the same budget.
    #[tokio::test]
    async fn checklist_kind_of_retries_once_inside_the_budget() {
        let (base, hits) = fail_then(500, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let g = kind_alongside(
            &reqwest::Client::new(),
            &base,
            &one("test-key"),
            "幫我訂餐廳，明晚七點",
            &crate::preflight::Known::default(),
            Lang::ZhTw,
            OPEN,
            Duration::from_secs(2),
        )
        .await;
        assert_eq!(pair(guessed(g)), Some(("restaurant", "book")));
        assert!(guessed(g).sure);
        assert_eq!(*hits.lock().unwrap(), 2, "one retry");
    }

    /// The flag off, or no open spec, does not call the model.
    #[tokio::test]
    async fn checklist_kind_of_a_closed_setting_does_not_call_the_model() {
        let (base, seen) = stand_in(200, 5, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let g = kind_alongside(&reqwest::Client::new(), &base, &one("test-key"), "幫我訂餐廳，明晚七點", &crate::preflight::Known::default(), Lang::ZhTw, "off", Duration::from_secs(2)).await;
        assert_eq!(g, KindRead::Guess(none()));
        assert!(seen.lock().unwrap().is_empty(), "the model was asked");
    }

    /// Accepts one request and closes without an answer.
    async fn drop_after_request() -> (String, Arc<Mutex<String>>) {
        let seen = Arc::new(Mutex::new(String::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen_task = Arc::clone(&seen);
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if let Ok(mut slot) = seen_task.lock() {
                    *slot = String::from_utf8_lossy(&buf[..n]).into_owned();
                }
                let _ = sock.shutdown().await;
            }
        });
        (base, seen)
    }

    /// The first request is an HTTP error; the second is `body`.
    async fn fail_then(status: u16, body: String) -> (String, Arc<Mutex<u32>>) {
        let hits = Arc::new(Mutex::new(0u32));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits_task = Arc::clone(&hits);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let body = body.clone();
                let hits_task = Arc::clone(&hits_task);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let n = {
                        let mut slot = hits_task.lock().unwrap();
                        *slot += 1;
                        *slot
                    };
                    let (code, payload) = if n == 1 { (status, "no".to_string()) } else { (200, body) };
                    let resp = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (base, hits)
    }
}
