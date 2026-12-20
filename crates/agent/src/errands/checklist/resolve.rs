// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which checklist spec an errand is, before it dials.
//!
//! The literal read ([kind_of]) and the small model run side by side: the
//! literal read does not wait for the model. Account and complaint words win
//! over the model. When the two disagree, or the action would move a booking
//! already made (`cancel`, `reschedule`), [KindGuess::sure] is false so the
//! owner confirms it on the card. When they agree, the model's code is the
//! one kept. A timeout, an offline model, or a code that is not on the open
//! list falls back to the literal read. Still nothing: [KindGuess::spec] is
//! [None] and the caller keeps the old path.

use std::time::Duration;

use crate::core_pack::words::errand_cues::{
    ACCOUNT_ACTION_WORDS, ASK_WORDS, BOOK_WORDS, CANCEL_WORDS, COMPLAINT_WORDS, HOLD_WORDS, NOT_BOOK_WORDS, NOT_CANCEL_WORDS, NOT_CHANGE_WORDS, ORDER_WORDS, REPORT_WORDS,
    RESCHEDULE_WORDS, RESTAURANT_CUES, TRACK_WORDS,
};
use crate::core_pack::words::preflight::{BEAUTY_WORDS, BOOK_WORDS as PLACE_BOOK, CLINIC_WORDS, EATING_WORDS, PLACE_WORDS, REPAIR_WORDS, RESTAURANT_WORDS};
use crate::locale::Lang;
use crate::preflight::has_word;

use super::{enabled, spec, SpecId};

/// A guessed spec. `sure` is false when the owner should confirm the kind
/// on the card (the two reads disagreed, or the action moves a booking).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindGuess {
    pub spec: Option<SpecId>,
    pub sure: bool,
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

/// Literal read and the small model, started so the literal read is already
/// done before the model is awaited. `limit` is the model's budget
/// ([crate::preflight::MODEL_TIMEOUT] on the real path). An empty open list
/// does not call the model: nothing is guessed, the old path stands.
#[allow(clippy::too_many_arguments)]
pub async fn kind_alongside(
    http: &reqwest::Client,
    base: &str,
    key: &str,
    task: &str,
    known: &crate::preflight::Known,
    lang: Lang,
    setting: &str,
    limit: Duration,
) -> KindGuess {
    let literal = kind_of(task, lang);
    let specs = open_codes(setting);
    if specs.is_empty() {
        return none();
    }
    let refs: Vec<&str> = specs.iter().map(String::as_str).collect();
    let local = crate::preflight::local_with(task, known);
    let code = crate::preflight::model_spec_code(http, base, key, task, &local, known, lang, &refs, limit).await;
    let model = code.as_deref().and_then(|c| in_list(c, &refs));
    decide(literal, model, task)
}

fn decide(literal: KindGuess, model: Option<SpecId>, task: &str) -> KindGuess {
    if forbidden(task) {
        return none();
    }
    match model {
        Some(picked) => {
            let same = literal.spec.is_some_and(|s| s.place == picked.place && s.action == picked.action);
            KindGuess { spec: Some(picked), sure: same && !moves_booking(picked.action) }
        }
        None => {
            let mut guess = literal;
            if guess.spec.is_some_and(|s| moves_booking(s.action)) {
                guess.sure = false;
            }
            guess
        }
    }
}

fn none() -> KindGuess {
    KindGuess { spec: None, sure: false }
}

fn moves_booking(action: &str) -> bool {
    action == "cancel" || action == "reschedule"
}

fn forbidden(task: &str) -> bool {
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
    let not_book = hit(low, &NOT_BOOK_WORDS);
    let cancel = hit(low, &CANCEL_WORDS) && !not_cancel;
    let reschedule = hit(low, &RESCHEDULE_WORDS) && !not_change;
    let ask = hit(low, &ASK_WORDS) || not_change || not_book;
    let order = hit(low, &ORDER_WORDS);
    let hold = hit(low, &HOLD_WORDS);
    let track = hit(low, &TRACK_WORDS);
    let report = hit(low, &REPORT_WORDS);
    let book = hit(low, &BOOK_WORDS) && !not_book;
    let flagged = [cancel, reschedule, ask, order, hold, track, report, book].into_iter().filter(|on| *on).count();
    Cues { cancel, reschedule, ask, order, hold, track, report, book, contested: flagged > 1, explicit: flagged > 0 }
}

/// Place before action. [PLACE_WORDS] first, so a change word does not throw
/// the shop away. A restaurant is not in that list; the table words name it.
fn place_of(low: &str) -> Option<&'static str> {
    if let Some(&(place, _)) = PLACE_WORDS.iter().find(|(_, words)| words.iter().any(|w| has_word(low, w))) {
        return Some(place);
    }
    if restaurant(low) {
        return Some("restaurant");
    }
    if has_any(low, &CLINIC_WORDS) {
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

fn restaurant(low: &str) -> bool {
    has_any(low, &RESTAURANT_WORDS) || hit(low, &RESTAURANT_CUES) || (has_any(low, &EATING_WORDS) && has_any(low, &PLACE_BOOK))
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
        "shop_order" => "hold",
        "tracking" => "track",
        "customer_service" | "government_school" | "inquiry" => "ask",
        _ => return None,
    })
}

fn hit(low: &str, table: &[(&str, &[&str])]) -> bool {
    table.iter().flat_map(|(_, words)| words.iter()).any(|w| has_word(low, w))
}

fn has_any(low: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(low, w))
}

fn in_list(code: &str, allowed: &[&str]) -> Option<SpecId> {
    let code = code.trim();
    if !allowed.iter().any(|s| *s == code) {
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

    async fn ask(task: &str, status: u16, delay_ms: u64, answer: &str, limit: Duration) -> KindGuess {
        let (base, _) = stand_in(status, delay_ms, gemini(answer)).await;
        kind_alongside(&reqwest::Client::new(), &base, "test-key", task, &crate::preflight::Known::default(), Lang::ZhTw, OPEN, limit).await
    }

    #[tokio::test]
    async fn checklist_kind_of_model_agrees_and_disagrees() {
        let agreed = ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"restaurant.book"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(agreed), Some(("restaurant", "book")));
        assert!(agreed.sure, "the two reads agree, and it is not a move");
        let split = ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"restaurant.ask"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(split), Some(("restaurant", "ask")), "the model wins, the owner confirms");
        assert!(!split.sure);
    }

    #[tokio::test]
    async fn checklist_kind_of_forbidden_overrides_the_model() {
        let g = ask("我要投訴這家餐廳", 200, 5, r#"{"spec":"restaurant.book"}"#, Duration::from_secs(2)).await;
        assert_eq!(g.spec, None);
        assert!(!g.sure);
    }

    #[tokio::test]
    async fn checklist_kind_of_cancel_is_not_sure() {
        let g = ask("取消餐廳的訂位", 200, 5, r#"{"spec":"restaurant.cancel"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(g), Some(("restaurant", "cancel")));
        assert!(!g.sure);
        let moved = ask("餐廳訂位改到下週三", 200, 5, r#"{"spec":"restaurant.reschedule"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(moved), Some(("restaurant", "reschedule")));
        assert!(!moved.sure);
    }

    #[tokio::test]
    async fn checklist_kind_of_model_miss_timeout_and_offline_use_the_literal_read() {
        let missed = ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"clinic.book"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(missed), Some(("restaurant", "book")), "a code off the list is not a guess");
        let unknown = ask("幫我訂餐廳，明晚七點", 200, 5, r#"{"spec":"nope"}"#, Duration::from_secs(2)).await;
        assert_eq!(pair(unknown), Some(("restaurant", "book")));

        let t0 = Instant::now();
        let late = ask("幫我訂餐廳，明晚七點", 200, 800, r#"{"spec":"restaurant.ask"}"#, Duration::from_millis(80)).await;
        assert_eq!(pair(late), Some(("restaurant", "book")));
        assert!(t0.elapsed() < Duration::from_millis(500), "the literal read waited for the model: {} ms", t0.elapsed().as_millis());

        let offline = kind_alongside(
            &reqwest::Client::new(),
            "http://127.0.0.1:1",
            "test-key",
            "幫我訂餐廳，明晚七點",
            &crate::preflight::Known::default(),
            Lang::ZhTw,
            OPEN,
            Duration::from_secs(2),
        )
        .await;
        assert_eq!(pair(offline), Some(("restaurant", "book")));
    }

    #[tokio::test]
    async fn checklist_kind_of_request_hides_sensitive_values() {
        let task = "幫我訂餐廳。電話 0912000111。生日 1990-01-15。地址 123 Fake Street。證件號 A123456789。Birthday 15 January 1990. Address 99 Other Road. +1 202 555 0199";
        let (base, seen) = stand_in(200, 5, gemini(r#"{"spec":"restaurant.book"}"#)).await;
        let _ = kind_alongside(&reqwest::Client::new(), &base, "test-key", task, &crate::preflight::Known::default(), Lang::ZhTw, OPEN, Duration::from_secs(2)).await;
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
}
