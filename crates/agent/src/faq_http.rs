// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! HTTP for the "things people ask" book. Phone-only builds only
//! ([`crate::call_snap::reads_faq`]): every other build answers 404. Writes
//! take JSON, a sign-in, and `rev`, the same way a booking change does.
//! Nothing here is written to the log: not prices, not an address, not a
//! closure reason.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::calls_http::{api_error, unauthorized, CallsState, TokenQuery};
use crate::faq::import::{ExportOpts, SettingChange};
use crate::faq::{
    clip, clip_line, DayHours, Faq, HoursBook, Info, Item, Kind, Loaded, Rules, Store, ADDON_LINES, DETAIL_MAX, FILE_VERSION,
    IMPORT_MAX_BYTES, LINE_MAX, MAX_ITEMS, NAME_MAX, NOTE_MAX, PRICE_LINES, REFUSE_MAX, REFUSE_MAX_CHARS, SHORT_MAX,
};
use crate::locale::Lang;

pub fn router() -> Router<CallsState> {
    Router::new()
        .route("/api/faq", get(faq_get))
        .route("/api/faq/guide", get(faq_guide))
        .route("/api/faq/export", get(faq_export))
        .route("/api/faq/items", post(faq_item_save))
        .route("/api/faq/items/{id}", axum::routing::delete(faq_item_delete))
        .route("/api/faq/import/preview", post(faq_import_preview))
        .route("/api/faq/import/apply", post(faq_import_apply))
        .route("/api/faq/import/undo", post(faq_import_undo))
        .route("/api/faq/{block}", put(faq_put_block))
}

#[derive(Deserialize)]
struct ReadQuery {
    lang: Option<String>,
    include_contacts: Option<String>,
    kind: Option<String>,
}

fn data_root(state: &CallsState) -> PathBuf {
    state
        .settings_store
        .storage_path()
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(&state.settings.calls_data_dir))
}

fn store_of(state: &CallsState) -> Store {
    Store::new(data_root(state))
}

fn open(state: &CallsState, headers: &HeaderMap, token: Option<&str>) -> Result<(), Response> {
    if !crate::call_snap::reads_faq() {
        return Err(api_error(StatusCode::NOT_FOUND, "not_found", "not_found"));
    }
    if !crate::calls_http::token_ok_parts(&state.settings, headers, token) {
        return Err(unauthorized());
    }
    Ok(())
}

fn json_request(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

fn write_open(state: &CallsState, headers: &HeaderMap, token: Option<&str>) -> Result<(), Response> {
    open(state, headers, token)?;
    if !json_request(headers) {
        return Err(api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json"));
    }
    Ok(())
}

fn bad() -> Response {
    api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request")
}

fn too_large() -> Response {
    api_error(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "too_large")
}

fn object(body: &[u8]) -> Result<Value, Response> {
    match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(bad()),
    }
}

fn rev_of(v: &Value) -> Result<u64, Response> {
    match v.get("rev").and_then(Value::as_u64) {
        Some(n) => Ok(n),
        None => Err(bad()),
    }
}

fn changed(rev: u64) -> Response {
    (StatusCode::CONFLICT, Json(json!({"ok": false, "code": "just_changed", "error": "just_changed", "rev": rev}))).into_response()
}

fn newer(version: u32) -> Response {
    (StatusCode::CONFLICT, Json(json!({"ok": false, "code": "newer", "error": "newer", "version": version}))).into_response()
}

fn save_response(err: crate::faq::SaveError) -> Response {
    match err {
        crate::faq::SaveError::Changed { current } => changed(current),
        crate::faq::SaveError::Newer { version } => newer(version),
        crate::faq::SaveError::Rejected("too_large") => too_large(),
        crate::faq::SaveError::Rejected(code) => {
            let status = if code == "nothing" || code == "newer_text" { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST };
            api_error(status, code, code)
        }
        crate::faq::SaveError::Io(_) => {
            tracing::warn!("faq not saved");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "io", "not saved")
        }
    }
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

fn lang_of(state: &CallsState, asked: Option<&str>) -> Lang {
    match asked.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Lang::parse(s),
        None => state.settings_store.snapshot().lang(),
    }
}

fn wants_contacts(v: Option<&str>) -> bool {
    v.is_some_and(|s| {
        let s = s.trim();
        s == "1" || s.eq_ignore_ascii_case("true")
    })
}

fn import_settings(state: &CallsState) -> crate::faq::ImportSettings {
    let rt = state.settings_store.snapshot();
    crate::faq::ImportSettings {
        hours: rt.appointment_hours.clone(),
        minutes: rt.appointment_minutes,
        buffer_minutes: rt.appointment_buffer_minutes,
        min_notice_minutes: rt.appointment_min_notice_minutes,
        horizon_days: rt.appointment_horizon_days,
        parcel: rt.about_parcel.clone(),
        // This branch has no cancel-ahead setting. Preview still lists a change; apply does not write it.
        cancel_notice_minutes: 0,
        knowledge_chars: crate::faq::grapheme_len(&rt.knowledge_notes),
        booking_on: rt.appointment_calendar && crate::appointments::Mode::parse(&rt.appointment_mode) != crate::appointments::Mode::Off,
        closures: closure_notes(state),
    }
}

fn closure_notes(state: &CallsState) -> Vec<crate::faq::ClosureNote> {
    let file = crate::closures::path(state.task_store.root());
    let day = today();
    crate::closures::notes(&file).into_iter().filter(|c| c.to >= day).collect()
}

fn omitted_ids(state: &CallsState, faq: &Faq, lang: Lang) -> Vec<String> {
    let rt = state.settings_store.snapshot();
    let notes = closure_notes(state);
    rt.faq_prompt(faq, &notes, today(), lang, true).omitted
}

fn undo_ready(store: &Store) -> bool {
    let reads = |path: &std::path::Path| {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<crate::faq::import::UndoSnapshot>(&b).ok()).is_some()
    };
    reads(&store.pending_undo_path()) || reads(&store.undo_path())
}

struct Shown {
    loaded: Loaded,
    faq: Faq,
}

fn shown(store: &Store) -> Shown {
    let loaded = store.load();
    let faq = match &loaded {
        Loaded::Ready(faq) => faq.clone(),
        Loaded::Newer { .. } => std::fs::read(store.faq_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(Faq::empty),
        Loaded::Empty | Loaded::Unreadable => Faq::empty(),
    };
    Shown { loaded, faq }
}

fn state_name(loaded: &Loaded) -> &'static str {
    match loaded {
        Loaded::Empty => "empty",
        Loaded::Ready(_) => "ready",
        Loaded::Newer { .. } => "newer",
        Loaded::Unreadable => "unreadable",
    }
}

fn hours_json(h: &HoursBook) -> Value {
    json!({
        "week": h.week.iter().map(|d| json!({"day": d.day, "closed": d.closed, "periods": d.periods})).collect::<Vec<_>>(),
        "last_order": h.last_order,
        "holiday": h.holiday,
        "note": h.note,
    })
}

fn rules_json(r: &Rules) -> Value {
    json!({"late_hold": r.late_hold, "other": r.other})
}

fn info_json(i: &Info) -> Value {
    json!({"address": i.address, "parking": i.parking, "payment": i.payment, "returns": i.returns})
}

fn item_json(item: &Item, day: NaiveDate, omitted: &[String]) -> Value {
    let visible = item_visible(item, day, omitted);
    json!({
        "id": item.id,
        "kind": item.kind,
        "group": item.group,
        "name": item.name,
        "prices": item.prices,
        "addons": item.addons,
        "detail": item.detail,
        "from": item.from,
        "until": item.until,
        "contacts_only": item.contacts_only,
        "updated_at": item.updated_at,
        "unsure": item.unsure(),
        "expired": !item.on_sale(day),
        "visible": visible,
    })
}

fn item_visible(item: &Item, day: NaiveDate, omitted: &[String]) -> bool {
    item.on_sale(day) && !item.name_only() && !omitted.iter().any(|id| id == &item.id)
}

fn book_json(state: &CallsState, shown: &Shown, lang: Lang) -> Value {
    let day = today();
    let omitted = if matches!(shown.loaded, Loaded::Unreadable) { Vec::new() } else { omitted_ids(state, &shown.faq, lang) };
    let items: Vec<Value> = shown.faq.items.iter().map(|item| item_json(item, day, &omitted)).collect();
    let version = match shown.loaded {
        Loaded::Newer { version } => version,
        Loaded::Ready(_) => shown.faq.version,
        Loaded::Empty | Loaded::Unreadable => FILE_VERSION,
    };
    let rev = match shown.loaded {
        Loaded::Ready(_) | Loaded::Newer { .. } => shown.faq.rev,
        Loaded::Empty | Loaded::Unreadable => 0,
    };
    json!({
        "ok": true,
        "state": state_name(&shown.loaded),
        "writable": shown.loaded.writable(),
        "version": version,
        "rev": rev,
        "updated_at": shown.faq.updated_at,
        "hours": hours_json(&shown.faq.hours),
        "rules": rules_json(&shown.faq.rules),
        "info": info_json(&shown.faq.info),
        "items": items,
        "refuse": shown.faq.refuse,
        "omitted": omitted,
        "undo": undo_ready(&store_of(state)),
    })
}

fn current_for_write(store: &Store, expected: u64) -> Result<Faq, Response> {
    match store.load() {
        Loaded::Newer { version } => Err(newer(version)),
        Loaded::Ready(faq) if faq.rev != expected => Err(changed(faq.rev)),
        Loaded::Empty | Loaded::Unreadable if expected != 0 => Err(changed(0)),
        Loaded::Ready(faq) => Ok(faq),
        Loaded::Empty | Loaded::Unreadable => Ok(Faq::empty()),
    }
}

fn saved(state: &CallsState, store: &Store, faq: &Faq, expected: u64) -> Result<Faq, Response> {
    match store.save(faq, expected) {
        Ok(faq) => Ok(faq),
        Err(e) => {
            let _ = state;
            Err(save_response(e))
        }
    }
}

async fn faq_get(State(state): State<CallsState>, headers: HeaderMap, Query(token): Query<TokenQuery>, Query(q): Query<ReadQuery>) -> Response {
    if let Err(r) = open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let lang = lang_of(&state, q.lang.as_deref());
    Json(book_json(&state, &shown(&store_of(&state)), lang)).into_response()
}

async fn faq_guide(State(state): State<CallsState>, headers: HeaderMap, Query(token): Query<TokenQuery>, Query(q): Query<ReadQuery>) -> Response {
    if let Err(r) = open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let kind = q.kind.as_deref().unwrap_or("full");
    if !matches!(kind, "full" | "changes" | "with_current") {
        return bad();
    }
    let lang = lang_of(&state, q.lang.as_deref());
    let day = today();
    let text = if kind == "full" {
        crate::faq::guide(lang, day)
    } else {
        let shown = shown(&store_of(&state));
        let current = export_text(&state, &shown.faq, lang, wants_contacts(q.include_contacts.as_deref()));
        if kind == "changes" {
            crate::faq::guide_changes(lang, day, &current)
        } else {
            crate::faq::guide_with_current(lang, day, &current)
        }
    };
    Json(json!({"ok": true, "kind": kind, "lang": lang.code(), "text": text})).into_response()
}

fn export_text(state: &CallsState, faq: &Faq, lang: Lang, include_contacts: bool) -> String {
    let settings = import_settings(state);
    let notes = closure_notes(state);
    crate::faq::export(faq, &ExportOpts { lang, include_contacts, settings: &settings, closures: &notes })
}

async fn faq_export(State(state): State<CallsState>, headers: HeaderMap, Query(token): Query<TokenQuery>, Query(q): Query<ReadQuery>) -> Response {
    if let Err(r) = open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let lang = lang_of(&state, q.lang.as_deref());
    let include = wants_contacts(q.include_contacts.as_deref());
    let shown = shown(&store_of(&state));
    let text = export_text(&state, &shown.faq, lang, include);
    Json(json!({"ok": true, "lang": lang.code(), "include_contacts": include, "text": text})).into_response()
}

fn clock(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn period_ok(from: &str, to: &str) -> bool {
    let (Some(a), Some(b)) = (clock(from), clock(to)) else {
        return false;
    };
    a < b || (b == 0 && a != 0)
}

fn clean_hours(raw: HoursBook) -> Result<HoursBook, Response> {
    let mut week: Vec<DayHours> = Vec::new();
    for day in raw.week {
        if !(1..=7).contains(&day.day) || day.periods.len() > 2 {
            return Err(api_error(StatusCode::BAD_REQUEST, "bad_time", "bad_time"));
        }
        let periods = if day.closed {
            Vec::new()
        } else {
            for (a, b) in &day.periods {
                if !period_ok(a, b) {
                    return Err(api_error(StatusCode::BAD_REQUEST, "bad_time", "bad_time"));
                }
            }
            day.periods
        };
        let next = DayHours { day: day.day, closed: day.closed, periods };
        if let Some(have) = week.iter_mut().find(|d| d.day == day.day) {
            *have = next;
        } else {
            week.push(next);
        }
    }
    week.sort_by_key(|d| d.day);
    Ok(HoursBook {
        week,
        last_order: clip_line(&raw.last_order, SHORT_MAX),
        holiday: clip_line(&raw.holiday, SHORT_MAX),
        note: clip(&raw.note, NOTE_MAX),
    })
}

fn clean_rules(raw: Rules) -> Rules {
    Rules { late_hold: clip_line(&raw.late_hold, SHORT_MAX), other: clip_line(&raw.other, NOTE_MAX) }
}

fn clean_info(raw: Info) -> Info {
    Info {
        address: clip_line(&raw.address, NOTE_MAX),
        parking: clip_line(&raw.parking, NOTE_MAX),
        payment: clip_line(&raw.payment, NOTE_MAX),
        returns: clip_line(&raw.returns, NOTE_MAX),
    }
}

fn clean_refuse(raw: &[Value]) -> Result<Vec<String>, Response> {
    if raw.len() > REFUSE_MAX {
        return Err(api_error(StatusCode::BAD_REQUEST, "too_many", "too_many"));
    }
    let mut out = Vec::new();
    for v in raw {
        let Some(s) = v.as_str() else {
            return Err(bad());
        };
        let s = clip_line(s, REFUSE_MAX_CHARS);
        if !s.is_empty() {
            out.push(s);
        }
    }
    Ok(out)
}

fn lines_of(v: Option<&Value>, max_n: usize) -> Result<Vec<String>, Response> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let Some(list) = v.as_array() else {
        return Err(bad());
    };
    if list.len() > max_n {
        return Err(api_error(StatusCode::BAD_REQUEST, "too_many", "too_many"));
    }
    let mut out = Vec::new();
    for item in list {
        let Some(s) = item.as_str() else {
            return Err(bad());
        };
        let s = clip_line(s, LINE_MAX);
        if !s.is_empty() {
            out.push(s);
        }
    }
    Ok(out)
}

fn date_of(v: Option<&Value>) -> Result<Option<String>, Response> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(s) = v.as_str() else {
        return Err(api_error(StatusCode::BAD_REQUEST, "bad_date", "bad_date"));
    };
    if s.is_empty() {
        return Ok(None);
    }
    let Ok(day) = NaiveDate::parse_from_str(s, "%Y-%m-%d") else {
        return Err(api_error(StatusCode::BAD_REQUEST, "bad_date", "bad_date"));
    };
    if day.format("%Y-%m-%d").to_string() != s {
        return Err(api_error(StatusCode::BAD_REQUEST, "bad_date", "bad_date"));
    }
    Ok(Some(s.to_string()))
}

fn item_from(v: &Value, previous: Option<&Item>) -> Result<Item, Response> {
    let Some(obj) = v.as_object() else {
        return Err(bad());
    };
    let kind = match obj.get("kind").and_then(Value::as_str) {
        Some("price") => Kind::Price,
        Some("qa") => Kind::Qa,
        _ => return Err(bad()),
    };
    let name = clip_line(obj.get("name").and_then(Value::as_str).unwrap_or(""), NAME_MAX);
    if name.is_empty() {
        return Err(bad());
    }
    let group = clip_line(obj.get("group").and_then(Value::as_str).unwrap_or(""), NAME_MAX);
    let contacts_only = if obj.contains_key("contacts_only") {
        obj.get("contacts_only").and_then(Value::as_bool).ok_or_else(bad)?
    } else {
        previous.is_some_and(|p| p.contacts_only)
    };
    Ok(Item {
        id: String::new(),
        kind,
        group,
        name,
        prices: lines_of(obj.get("prices"), PRICE_LINES)?,
        addons: lines_of(obj.get("addons"), ADDON_LINES)?,
        detail: clip_line(obj.get("detail").and_then(Value::as_str).unwrap_or(""), DETAIL_MAX),
        from: date_of(obj.get("from"))?,
        until: date_of(obj.get("until"))?,
        contacts_only,
        updated_at: crate::faq::now_stamp(),
    })
}

fn fingerprint(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn settings_fp(state: &CallsState) -> String {
    let s = import_settings(state);
    let mut lines: Vec<String> = s.hours.iter().map(|h| format!("h:{}:{}:{}", h.days, h.from, h.to)).collect();
    lines.sort();
    lines.push(format!("m:{}", s.minutes));
    lines.push(format!("b:{}", s.buffer_minutes));
    lines.push(format!("n:{}", s.min_notice_minutes));
    lines.push(format!("z:{}", s.horizon_days));
    lines.push(format!("p:{}", s.parcel));
    lines.push(format!("c:{}", s.cancel_notice_minutes));
    fingerprint(lines.join("\n").as_bytes())
}

fn closures_fp(state: &CallsState) -> String {
    let mut lines: Vec<String> = closure_notes(state)
        .iter()
        .map(|c| format!("{}|{}|{}", c.from, c.to, c.reason.as_deref().unwrap_or("")))
        .collect();
    lines.sort();
    fingerprint(lines.join("\n").as_bytes())
}

fn put_answer(state: &CallsState, faq: &Faq, block: &str, body: Value) -> Response {
    let lang = state.settings_store.snapshot().lang();
    let mut answer = json!({"ok": true, "rev": faq.rev, "omitted": omitted_ids(state, faq, lang)});
    answer[block] = body;
    Json(answer).into_response()
}

async fn faq_put_block(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    UrlPath(block): UrlPath<String>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    if !matches!(block.as_str(), "hours" | "rules" | "info" | "refuse") {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not_found");
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(rev) = rev_of(&v) else {
        return bad();
    };
    let store = store_of(&state);
    let mut faq = match current_for_write(&store, rev) {
        Ok(faq) => faq,
        Err(r) => return r,
    };
    let saved_block = match block.as_str() {
        "hours" => {
            let Some(raw) = v.get("hours") else {
                return bad();
            };
            let Ok(raw) = serde_json::from_value::<HoursBook>(raw.clone()) else {
                return bad();
            };
            let hours = match clean_hours(raw) {
                Ok(h) => h,
                Err(r) => return r,
            };
            faq.hours = hours;
            hours_json(&faq.hours)
        }
        "rules" => {
            let Some(raw) = v.get("rules") else {
                return bad();
            };
            let Ok(raw) = serde_json::from_value::<Rules>(raw.clone()) else {
                return bad();
            };
            faq.rules = clean_rules(raw);
            rules_json(&faq.rules)
        }
        "info" => {
            let Some(raw) = v.get("info") else {
                return bad();
            };
            let Ok(raw) = serde_json::from_value::<Info>(raw.clone()) else {
                return bad();
            };
            faq.info = clean_info(raw);
            info_json(&faq.info)
        }
        "refuse" => {
            let Some(raw) = v.get("refuse").and_then(Value::as_array) else {
                return bad();
            };
            let refuse = match clean_refuse(raw) {
                Ok(list) => list,
                Err(r) => return r,
            };
            faq.refuse = refuse;
            json!(faq.refuse)
        }
        _ => return api_error(StatusCode::NOT_FOUND, "not_found", "not_found"),
    };
    match saved(&state, &store, &faq, rev) {
        Ok(faq) => put_answer(&state, &faq, &block, saved_block),
        Err(r) => r,
    }
}

fn item_answer(state: &CallsState, faq: &Faq, item: &Item) -> Response {
    let lang = state.settings_store.snapshot().lang();
    let omitted = omitted_ids(state, faq, lang);
    let visible = item_visible(item, today(), &omitted);
    Json(json!({
        "ok": true,
        "rev": faq.rev,
        "item": item_json(item, today(), &omitted),
        "visible": visible,
        "omitted": omitted,
    }))
    .into_response()
}

async fn faq_item_save(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(rev) = rev_of(&v) else {
        return bad();
    };
    let Some(raw) = v.get("item") else {
        return bad();
    };
    let store = store_of(&state);
    let mut faq = match current_for_write(&store, rev) {
        Ok(faq) => faq,
        Err(r) => return r,
    };
    let asked = raw.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let previous = asked.as_deref().and_then(|id| faq.item(id));
    if asked.is_some() && previous.is_none() {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not_found");
    }
    if asked.is_none() && faq.items.len() >= MAX_ITEMS {
        return api_error(StatusCode::BAD_REQUEST, "too_many", "too_many");
    }
    let mut item = match item_from(raw, previous) {
        Ok(item) => item,
        Err(r) => return r,
    };
    if let Some(id) = asked {
        item.id = id.clone();
        if let Some(have) = faq.items.iter_mut().find(|i| i.id == id) {
            *have = item.clone();
        }
    } else {
        item.id = faq.alloc_id();
        faq.items.push(item.clone());
    }
    match saved(&state, &store, &faq, rev) {
        Ok(faq) => {
            let item = faq.item(&item.id).cloned().unwrap_or(item);
            item_answer(&state, &faq, &item)
        }
        Err(r) => r,
    }
}

async fn faq_item_delete(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    UrlPath(id): UrlPath<String>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(rev) = rev_of(&v) else {
        return bad();
    };
    let store = store_of(&state);
    let mut faq = match current_for_write(&store, rev) {
        Ok(faq) => faq,
        Err(r) => return r,
    };
    if !faq.items.iter().any(|i| i.id == id) {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not_found");
    }
    faq.items.retain(|i| i.id != id);
    match saved(&state, &store, &faq, rev) {
        Ok(faq) => Json(json!({"ok": true, "rev": faq.rev, "deleted": id, "visible": false})).into_response(),
        Err(r) => r,
    }
}

fn text_of(v: &Value) -> Result<String, Response> {
    match v.get("text").and_then(Value::as_str) {
        Some(s) => Ok(s.to_string()),
        None => Err(bad()),
    }
}

fn preview_of(state: &CallsState, text: &str) -> crate::faq::import::Preview {
    let store = store_of(state);
    let cur = shown(&store).faq;
    let parsed = crate::faq::parse(text);
    crate::faq::diff(&cur, &import_settings(state), &parsed, today())
}

fn preview_json(state: &CallsState, preview: &crate::faq::import::Preview) -> Value {
    let day = today();
    let omitted = &preview.omitted;
    let items = |list: &[Item]| list.iter().map(|item| item_json(item, day, omitted)).collect::<Vec<_>>();
    let changes = preview.setting_changes.iter().filter_map(|c| serde_json::to_value(c).ok()).collect::<Vec<_>>();
    let errors = preview
        .errors
        .iter()
        .map(|e| json!({"line": e.line, "kind": e.kind, "text": e.text}))
        .collect::<Vec<_>>();
    let not_applied = preview
        .not_applied
        .iter()
        .map(|n| json!({"field": n.field, "reason": n.reason, "detail": n.detail}))
        .collect::<Vec<_>>();
    let closures = preview
        .closures_to_add
        .iter()
        .map(|c| json!({"from": c.from.format("%Y-%m-%d").to_string(), "to": c.to.format("%Y-%m-%d").to_string(), "reason": c.reason}))
        .collect::<Vec<_>>();
    json!({
        "ok": true,
        "saved": false,
        "added": items(&preview.added),
        "modified": items(&preview.modified),
        "deleted": items(&preview.deleted),
        "price_changes": preview.price_changes,
        "setting_changes": changes,
        "rejected_settings": preview.rejected_settings,
        "unknown_fields": preview.unknown_fields,
        "not_applied": not_applied,
        "errors": errors,
        "closures_to_add": closures,
        "omitted": preview.omitted,
        "slow": preview.slow,
        "incomplete": preview.incomplete,
        "too_large": preview.too_large,
        "format_newer": preview.format_newer,
        "hours_skipped": preview.hours_skipped,
        "can_delete": preview.can_delete,
        "last_item": preview.last_item,
        "delete_ids": preview.delete_ids,
        "assumed_contacts": preview.assumed_contacts,
        "settings_fp": settings_fp(state),
        "closures_fp": closures_fp(state),
    })
}

async fn faq_import_preview(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    if body.len() > IMPORT_MAX_BYTES {
        return too_large();
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(text) = text_of(&v) else {
        return bad();
    };
    if text.len() > IMPORT_MAX_BYTES {
        return too_large();
    }
    let preview = preview_of(&state, &text);
    if preview.too_large {
        return too_large();
    }
    Json(preview_json(&state, &preview)).into_response()
}

fn persistable(changes: &[SettingChange]) -> (Vec<SettingChange>, Vec<String>) {
    let mut keep = Vec::new();
    let mut skipped = Vec::new();
    for change in changes {
        match change {
            SettingChange::CancelNoticeMinutes { .. } => skipped.push(change.key_name().to_string()),
            other => keep.push(other.clone()),
        }
    }
    (keep, skipped)
}

fn patch_of(changes: &[SettingChange]) -> Value {
    let mut map = serde_json::Map::new();
    for change in changes {
        match change {
            SettingChange::AppointmentHours { new, .. } => {
                map.insert("appointment_hours".into(), serde_json::to_value(new).unwrap_or(Value::Null));
            }
            SettingChange::AppointmentMinutes { new, .. } => {
                map.insert("appointment_minutes".into(), json!(new));
            }
            SettingChange::AppointmentBuffer { new, .. } => {
                map.insert("appointment_buffer_minutes".into(), json!(new));
            }
            SettingChange::AppointmentMinNotice { new, .. } => {
                map.insert("appointment_min_notice_minutes".into(), json!(new));
            }
            SettingChange::AppointmentHorizon { new, .. } => {
                map.insert("appointment_horizon_days".into(), json!(new));
            }
            SettingChange::AboutParcel { new, .. } => {
                map.insert("about_parcel".into(), json!(new));
            }
            SettingChange::CancelNoticeMinutes { .. } => {}
        }
    }
    Value::Object(map)
}

fn write_settings(state: &CallsState, changes: &[SettingChange]) -> (Vec<String>, Vec<String>) {
    if changes.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let keys: Vec<String> = changes.iter().map(SettingChange::key_name).map(str::to_string).collect();
    match state.settings_store.apply_patch(&patch_of(changes)) {
        Ok(_) => (keys, Vec::new()),
        Err(_) => {
            tracing::warn!("faq import settings not saved");
            (Vec::new(), keys)
        }
    }
}

fn closure_already(have: &[crate::faq::ClosureNote], note: &crate::faq::ClosureNote) -> bool {
    let today = today();
    have.iter().any(|c| {
        if c.to != note.to {
            return false;
        }
        if c.from == note.from {
            return true;
        }
        c.from <= today && note.from == today && c.to >= today
    })
}

fn add_closures(state: &CallsState, notes: &[crate::faq::ClosureNote]) -> (u32, u32) {
    let file = crate::closures::path(state.task_store.root());
    let day = today();
    let mut added = 0u32;
    let mut failed = 0u32;
    let existing = closure_notes(state);
    for note in notes {
        if closure_already(&existing, note) {
            continue;
        }
        let from = note.from.format("%Y-%m-%d").to_string();
        let to = note.to.format("%Y-%m-%d").to_string();
        match crate::closures::add_with_reason(&file, &from, &to, note.reason.as_deref(), Vec::new(), day) {
            Ok(Ok(_)) => added += 1,
            _ => {
                tracing::warn!("faq import closure not added");
                failed += 1;
            }
        }
    }
    (added, failed)
}

async fn faq_import_apply(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    if body.len() > IMPORT_MAX_BYTES {
        return too_large();
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(rev) = rev_of(&v) else {
        return bad();
    };
    let Ok(text) = text_of(&v) else {
        return bad();
    };
    if text.len() > IMPORT_MAX_BYTES {
        return too_large();
    }
    let delete_missing = v.get("delete_missing").and_then(Value::as_bool).unwrap_or(false);
    let (Some(settings_sent), Some(closures_sent)) = (
        v.get("settings_fp").and_then(Value::as_str),
        v.get("closures_fp").and_then(Value::as_str),
    ) else {
        return bad();
    };
    if settings_sent != settings_fp(&state) || closures_sent != closures_fp(&state) {
        return api_error(StatusCode::CONFLICT, "stale_preview", "stale_preview");
    }
    let store = store_of(&state);
    if let Err(r) = current_for_write(&store, rev) {
        return r;
    }
    let preview = preview_of(&state, &text);
    if preview.too_large {
        return too_large();
    }
    if preview.format_newer {
        return api_error(StatusCode::CONFLICT, "newer_text", "newer_text");
    }
    let (keep, skipped) = persistable(&preview.setting_changes);
    let mut writing = preview.clone();
    writing.setting_changes = keep.clone();
    let saved = match crate::faq::apply(&store, &writing, delete_missing, rev) {
        Ok(snap) => snap.faq_after,
        Err(e) => return save_response(e),
    };
    let (settings_saved, settings_failed) = write_settings(&state, &keep);
    let (closures_added, closures_failed) = add_closures(&state, &preview.closures_to_add);
    let lang = state.settings_store.snapshot().lang();
    Json(json!({
        "ok": true,
        "rev": saved.rev,
        "faq_saved": true,
        "settings_saved": settings_saved,
        "settings_failed": settings_failed,
        "settings_skipped": skipped,
        "closures_added": closures_added,
        "closures_failed": closures_failed,
        "undo": undo_ready(&store),
        "omitted": omitted_ids(&state, &saved, lang),
    }))
    .into_response()
}

fn remove_closures(state: &CallsState, notes: &[crate::faq::ClosureNote]) -> u32 {
    let file = crate::closures::path(state.task_store.root());
    let day = today();
    let mut removed = 0u32;
    for note in notes {
        let from = note.from.format("%Y-%m-%d").to_string();
        let to = note.to.format("%Y-%m-%d").to_string();
        let list = crate::closures::list(&file, NaiveDate::MIN);
        let same = |c: &crate::closures::Closure| c.from == from && c.to == to && c.reason == note.reason;
        // The period this import added has no cancellation list. Do not remove
        // an older one that still has calls waiting to be told.
        let Some(id) = list.iter().find(|c| same(c) && c.cancel.is_empty()).map(|c| c.id.clone()) else {
            continue;
        };
        if crate::closures::remove(&file, &id, day).is_ok() {
            removed += 1;
        } else {
            tracing::warn!("faq undo closure not removed");
        }
    }
    removed
}

async fn faq_import_undo(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(token): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(r) = write_open(&state, &headers, token.token.as_deref()) {
        return r;
    }
    let Ok(v) = object(&body) else {
        return bad();
    };
    let Ok(rev) = rev_of(&v) else {
        return bad();
    };
    let store = store_of(&state);
    if let Err(r) = current_for_write(&store, rev) {
        return r;
    }
    let settings = import_settings(&state);
    let notes = closure_notes(&state);
    let plan = match crate::faq::undo(&store, &Faq::empty(), &settings, &notes, rev) {
        Ok(plan) => plan,
        Err(e) => return save_response(e),
    };
    let (settings_restored, settings_failed) = write_settings(&state, &plan.settings);
    let closures_removed = remove_closures(&state, &plan.closures_to_remove);
    if settings_failed.is_empty() {
        let _ = crate::faq::finish_undo(&store);
    }
    let mut kept = plan.kept_manual;
    kept.extend(settings_failed);
    Json(json!({
        "ok": true,
        "rev": store.load().faq().map(|f| f.rev).unwrap_or(0),
        "kept_manual": kept,
        "settings_restored": settings_restored,
        "closures_removed": closures_removed,
        "undo": undo_ready(&store),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::{store_of, CallsState, IMPORT_MAX_BYTES};
    use crate::locale::Lang;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    fn root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bageo-faq-http-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("config")).unwrap();
        dir
    }

    fn state_of(root: &Path, password: &str) -> CallsState {
        let mut base = crate::config::Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.calls_ui_token = password.into();
        base.telegram_bot_token = String::new();
        base.telegram_chat_id = String::new();
        CallsState {
            settings: base.clone(),
            store: crate::calls::CallStore::new(root.join("calls"), true, false),
            settings_store: crate::settings_store::SettingsStore::load(base),
            task_store: crate::tasks::TaskStore::new(root.join("tasks")),
            http: reqwest::Client::new(),
            control: crate::callback::ControlRegistry::new(),
            ambience: std::sync::Arc::new(crate::ambience::AmbienceLibrary::load(root, 16000)),
            previews: std::sync::Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
            phones: crate::calls_http::PhoneDevices::new(),
            contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
            errands: crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory()),
            sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
        }
    }

    async fn serve(state: CallsState) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = crate::calls_http::router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://127.0.0.1:{port}")
    }

    async fn call(state: &CallsState, base: &str, on: bool, method: &str, path: &str, token: bool, json: bool, body: Vec<u8>) -> (u16, Value) {
        state.settings_store.attach_faq(on);
        let once = send(base, method, path, token, json, body.clone()).await;
        if on && once.0 == 404 {
            state.settings_store.attach_faq(true);
            send(base, method, path, token, json, body).await
        } else if !on && once.0 != 404 {
            state.settings_store.attach_faq(false);
            send(base, method, path, token, json, body).await
        } else {
            once
        }
    }

    async fn send(base: &str, method: &str, path: &str, token: bool, json_body: bool, body: Vec<u8>) -> (u16, Value) {
        let method = match method {
            "GET" => reqwest::Method::GET,
            "PUT" => reqwest::Method::PUT,
            "POST" => reqwest::Method::POST,
            _ => reqwest::Method::DELETE,
        };
        let client = reqwest::Client::new();
        let mut req = client.request(method, format!("{base}{path}"));
        if token {
            req = req.bearer_auth("faq-test-pw");
        }
        if json_body {
            req = req.header("content-type", "application/json");
        }
        if json_body || !body.is_empty() {
            req = req.body(body);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let value = res.json().await.unwrap_or(Value::Null);
        (status, value)
    }

    fn import_text() -> String {
        format!(
            "{header}\n\n[{hours}]\nTuesday: 11:00-21:00\n{last}: before close\n\n[{rules}]\n{length}: 90 minutes\n{late}: 10 minutes\n\n[{prices}]\n{name}: black tea\n{price}: large 40\n\n[{end}]\n",
            header = crate::faq::label(Lang::En, "header"),
            hours = crate::faq::label(Lang::En, "section.hours"),
            last = crate::faq::label(Lang::En, "hours.last_order"),
            rules = crate::faq::label(Lang::En, "section.rules"),
            length = crate::faq::label(Lang::En, "rules.length"),
            late = crate::faq::label(Lang::En, "rules.late"),
            prices = crate::faq::label(Lang::En, "section.prices"),
            name = crate::faq::label(Lang::En, "item.name"),
            price = crate::faq::label(Lang::En, "item.price"),
            end = crate::faq::label(Lang::En, "end"),
        )
    }

    #[tokio::test]
    async fn calls_http_book_each_route_returns_200() {
        let dir = root("ok");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let (status, v) = call(&state, &base, true, "GET", "/api/faq", true, false, Vec::new()).await;
        assert_eq!((status, v["state"].as_str(), v["rev"].as_u64()), (200, Some("empty"), Some(0)), "{v}");

        let hours = json!({"rev": 0, "hours": {"week": [{"day": 2, "closed": false, "periods": [["11:00", "21:00"]]}], "last_order": "before close", "holiday": "", "note": ""}});
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/hours", true, true, serde_json::to_vec(&hours).unwrap()).await;
        assert_eq!((status, v["rev"].as_u64(), v["hours"]["week"][0]["day"].as_u64()), (200, Some(1), Some(2)), "{v}");

        let rules = json!({"rev": 1, "rules": {"late_hold": "10 minutes", "other": ""}});
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/rules", true, true, serde_json::to_vec(&rules).unwrap()).await;
        assert_eq!((status, v["rules"]["late_hold"].as_str()), (200, Some("10 minutes")), "{v}");

        let info = json!({"rev": 2, "info": {"address": "1 Example Road", "parking": "", "payment": "cash", "returns": ""}});
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/info", true, true, serde_json::to_vec(&info).unwrap()).await;
        assert_eq!((status, v["info"]["address"].as_str()), (200, Some("1 Example Road")), "{v}");

        let refuse = json!({"rev": 3, "refuse": ["cost"]});
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/refuse", true, true, serde_json::to_vec(&refuse).unwrap()).await;
        assert_eq!((status, &v["refuse"]), (200, &json!(["cost"])), "{v}");

        let item = json!({"rev": 4, "item": {"kind": "price", "name": "black tea", "prices": ["large 40"]}});
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/items", true, true, serde_json::to_vec(&item).unwrap()).await;
        assert_eq!((status, v["item"]["id"].as_str(), v["visible"].as_bool()), (200, Some("i1"), Some(true)), "{v}");

        let (status, v) = call(&state, &base, true, "DELETE", "/api/faq/items/i1", true, true, serde_json::to_vec(&json!({"rev": 5})).unwrap()).await;
        assert_eq!((status, v["deleted"].as_str()), (200, Some("i1")), "{v}");

        let text = import_text();
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/import/preview", true, true, serde_json::to_vec(&json!({"text": text})).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(v["saved"], false);
        assert!(v["added"].as_array().is_some_and(|a| !a.is_empty()), "{v}");

        let (status, v) = call(&state, &base, true, "POST", "/api/faq/import/apply", true, true, serde_json::to_vec(&json!({"rev": 6, "text": text, "delete_missing": false, "settings_fp": v["settings_fp"], "closures_fp": v["closures_fp"]})).unwrap()).await;
        assert_eq!((status, v["faq_saved"].as_bool()), (200, Some(true)), "{v}");
        let rev = v["rev"].as_u64().unwrap();

        let (status, v) = call(&state, &base, true, "GET", "/api/faq/export", true, false, Vec::new()).await;
        assert_eq!(status, 200, "{v}");
        assert!(v["text"].as_str().unwrap_or("").contains("black tea"), "{v}");
        assert_eq!(v["include_contacts"], false);

        let (status, v) = call(&state, &base, true, "GET", "/api/faq/guide?kind=full", true, false, Vec::new()).await;
        assert_eq!(status, 200, "{v}");
        assert!(v["text"].as_str().unwrap_or("").contains("Bageo"), "{v}");
        let (status, v) = call(&state, &base, true, "GET", "/api/faq/guide?kind=changes", true, false, Vec::new()).await;
        assert_eq!((status, v["kind"].as_str()), (200, Some("changes")), "{v}");
        let (status, v) = call(&state, &base, true, "GET", "/api/faq/guide?kind=with_current", true, false, Vec::new()).await;
        assert_eq!(status, 200, "{v}");
        assert!(v["text"].as_str().unwrap_or("").contains("black tea"), "{v}");

        let (status, v) = call(&state, &base, true, "POST", "/api/faq/import/undo", true, true, serde_json::to_vec(&json!({"rev": rev})).unwrap()).await;
        assert_eq!((status, v["undo"].as_bool()), (200, Some(false)), "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_wants_a_sign_in() {
        let dir = root("auth");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let (status, v) = call(&state, &base, true, "GET", "/api/faq", false, false, Vec::new()).await;
        assert_eq!((status, v["code"].as_str()), (401, Some("unauthorized")), "{v}");
        let (status, _) = call(&state, &base, true, "PUT", "/api/faq/hours", false, true, br#"{"rev":0,"hours":{}}"#.to_vec()).await;
        assert_eq!(status, 401);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_is_missing_off_the_phone() {
        let dir = root("off");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let (status, v) = call(&state, &base, false, "GET", "/api/faq", true, false, Vec::new()).await;
        assert_eq!((status, v["code"].as_str()), (404, Some("not_found")), "{v}");
        let (status, v) = call(&state, &base, false, "POST", "/api/faq/items", true, true, br#"{"rev":0,"item":{"kind":"price","name":"x"}}"#.to_vec()).await;
        assert_eq!((status, v["code"].as_str()), (404, Some("not_found")), "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_stale_rev_conflicts() {
        let dir = root("rev");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let body = serde_json::to_vec(&json!({"rev": 0, "rules": {"late_hold": "10 minutes", "other": ""}})).unwrap();
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/rules", true, true, body.clone()).await;
        assert_eq!(status, 200, "{v}");
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/rules", true, true, body).await;
        assert_eq!((status, v["code"].as_str(), v["rev"].as_u64()), (409, Some("just_changed"), Some(1)), "{v}");
        assert_eq!(store_of(&state).load().faq().unwrap().rules.late_hold, "10 minutes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_preview_rejects_a_huge_body() {
        let dir = root("big");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let mut body = vec![b'x'; IMPORT_MAX_BYTES + 1];
        body[0] = b'{';
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/import/preview", true, true, body).await;
        assert_eq!((status, v["code"].as_str()), (413, Some("too_large")), "{v}");
        assert!(!store_of(&state).faq_path().exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_rejects_bad_json() {
        let dir = root("json");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/items", true, true, b"{".to_vec()).await;
        assert_eq!((status, v["code"].as_str()), (400, Some("bad_request")), "{v}");
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/items", true, false, br#"{"rev":0,"item":{"kind":"price","name":"tea"}}"#.to_vec()).await;
        assert_eq!(status, 400, "{v}");
        assert!(v["error"].as_str().unwrap_or("").contains("application/json"), "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_newer_file_is_read_only() {
        let dir = root("newer");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let path = store_of(&state).faq_path();
        let body = br#"{"version":9,"rev":3,"items":[{"id":"i1","kind":"price","name":"view only tea","prices":["large 40"]}]}"#;
        std::fs::write(&path, body).unwrap();
        let (status, v) = call(&state, &base, true, "GET", "/api/faq", true, false, Vec::new()).await;
        assert_eq!((status, v["state"].as_str(), v["writable"].as_bool(), v["items"][0]["name"].as_str()), (200, Some("newer"), Some(false), Some("view only tea")), "{v}");
        let put = serde_json::to_vec(&json!({"rev": 3, "rules": {"late_hold": "nope", "other": ""}})).unwrap();
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/rules", true, true, put).await;
        assert_eq!((status, v["code"].as_str(), v["version"].as_u64()), (409, Some("newer"), Some(9)), "{v}");
        assert_eq!(std::fs::read(&path).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_broken_file_is_renamed_not_overwritten() {
        let dir = root("broken");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let path = store_of(&state).faq_path();
        // Attach first. Attaching reads the file, and a broken file is renamed
        // aside on that read, so the bad bytes have to be written after.
        state.settings_store.attach_faq(true);
        std::fs::write(&path, b"{").unwrap();
        let (status, v) = send(&base, "GET", "/api/faq", true, false, Vec::new()).await;
        assert_eq!((status, v["state"].as_str()), (200, Some("unreadable")), "{v}");
        let kept = path.with_file_name("faq.json.unreadable");
        assert_eq!(std::fs::read(&kept).unwrap(), b"{");
        assert!(!path.exists());
        let put = serde_json::to_vec(&json!({"rev": 0, "refuse": ["cost"]})).unwrap();
        let (status, _) = call(&state, &base, true, "PUT", "/api/faq/refuse", true, true, put).await;
        assert_eq!(status, 200);
        assert_eq!(std::fs::read(&kept).unwrap(), b"{", "the unreadable copy is not overwritten");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_two_writes_do_not_overwrite() {
        let dir = root("race");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        state.settings_store.attach_faq(true);
        let one = json!({"rev": 0, "rules": {"late_hold": "alpha-note", "other": ""}});
        let two = json!({"rev": 0, "rules": {"late_hold": "beta-note", "other": ""}});
        let (a, b) = tokio::join!(
            send(&base, "PUT", "/api/faq/rules", true, true, serde_json::to_vec(&one).unwrap()),
            send(&base, "PUT", "/api/faq/rules", true, true, serde_json::to_vec(&two).unwrap()),
        );
        let codes = [a.0, b.0];
        assert!(codes.contains(&200) && codes.contains(&409), "{a:?} {b:?}");
        let kept = store_of(&state).load().faq().unwrap().rules.late_hold.clone();
        assert!(kept == "alpha-note" || kept == "beta-note", "{kept}");
        assert_ne!(kept.contains("alpha-note") && kept.contains("beta-note"), true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_export_leaves_out_contact_items() {
        let dir = root("export");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let public = json!({"rev": 0, "item": {"kind": "price", "name": "black tea", "prices": ["large 40"], "contacts_only": false}});
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/items", true, true, serde_json::to_vec(&public).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let private = json!({"rev": 1, "item": {"kind": "price", "name": "friends cake", "prices": ["55"], "contacts_only": true}});
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/items", true, true, serde_json::to_vec(&private).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let (status, v) = call(&state, &base, true, "GET", "/api/faq/export", true, false, Vec::new()).await;
        assert_eq!(status, 200, "{v}");
        let text = v["text"].as_str().unwrap_or("");
        assert!(text.contains("black tea"), "{text}");
        assert!(!text.contains("friends cake"), "{text}");
        let (status, v) = call(&state, &base, true, "GET", "/api/faq/export?include_contacts=false", true, false, Vec::new()).await;
        assert!(!v["text"].as_str().unwrap_or("").contains("friends cake"), "{v}");
        assert_eq!(status, 200);
        let (status, v) = call(&state, &base, true, "GET", "/api/faq/export?include_contacts=1", true, false, Vec::new()).await;
        assert_eq!(status, 200, "{v}");
        assert!(v["text"].as_str().unwrap_or("").contains("friends cake"), "{v}");
        assert_eq!(v["include_contacts"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_book_undo_keeps_a_later_edit() {
        let dir = root("undo");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        state.settings_store.apply_patch(&json!({"appointment_minutes": 60})).unwrap();
        let text = import_text();
        let (status, preview) = call(&state, &base, true, "POST", "/api/faq/import/preview", true, true, serde_json::to_vec(&json!({"text": text})).unwrap()).await;
        assert_eq!(status, 200, "{preview}");
        assert!(preview["setting_changes"].as_array().unwrap().iter().any(|c| c["key"] == "appointment_minutes" && c["old"] == 60 && c["new"] == 90), "{preview}");
        let (status, applied) = call(&state, &base, true, "POST", "/api/faq/import/apply", true, true, serde_json::to_vec(&json!({"rev": 0, "text": text, "settings_fp": preview["settings_fp"], "closures_fp": preview["closures_fp"]})).unwrap()).await;
        assert_eq!(status, 200, "{applied}");
        let rev = applied["rev"].as_u64().unwrap();
        let snap = std::fs::read(store_of(&state).undo_path()).unwrap();
        let snap: Value = serde_json::from_slice(&snap).unwrap();
        assert!(snap["settings"].as_array().unwrap().iter().any(|c| c["key"] == "appointment_minutes" && c["old"] == 60 && c["new"] == 90), "{snap}");
        let hours = json!({"rev": rev, "hours": {"week": [], "last_order": "manual hold", "holiday": "", "note": ""}});
        let (status, v) = call(&state, &base, true, "PUT", "/api/faq/hours", true, true, serde_json::to_vec(&hours).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        state.settings_store.apply_patch(&json!({"appointment_minutes": 45})).unwrap();
        let (status, undone) = call(&state, &base, true, "POST", "/api/faq/import/undo", true, true, serde_json::to_vec(&json!({"rev": rev + 1})).unwrap()).await;
        assert_eq!(status, 200, "{undone}");
        assert!(undone["kept_manual"].as_array().unwrap().iter().any(|k| k == "hours"), "{undone}");
        assert!(undone["kept_manual"].as_array().unwrap().iter().any(|k| k == "appointment_minutes"), "{undone}");
        assert!(!undone["settings_restored"].as_array().unwrap().iter().any(|k| k == "appointment_minutes"), "{undone}");
        let book = store_of(&state).load().faq().unwrap().clone();
        assert_eq!(book.hours.last_order, "manual hold");
        assert!(book.items.iter().all(|i| i.name != "black tea"), "an item not edited since the import is put back");
        assert_eq!(state.settings_store.snapshot().appointment_minutes, 45);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_apply_rejects_a_stale_settings_fingerprint() {
        let dir = root("fp");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let text = "[Prices]\nItem: tea\nPrice: 40\n[End]";
        let (status, preview) = call(&state, &base, true, "POST", "/api/faq/import/preview", true, true, serde_json::to_vec(&json!({"text": text})).unwrap()).await;
        assert_eq!(status, 200, "{preview}");
        assert!(preview["settings_fp"].as_str().is_some_and(|s| !s.is_empty()));
        state.settings_store.apply_patch(&json!({"appointment_minutes": 15})).unwrap();
        let body = json!({"rev": 0, "text": text, "settings_fp": preview["settings_fp"], "closures_fp": preview["closures_fp"]});
        let (status, v) = call(&state, &base, true, "POST", "/api/faq/import/apply", true, true, serde_json::to_vec(&body).unwrap()).await;
        assert_eq!((status, v["code"].as_str()), (409, Some("stale_preview")), "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_closure_reason_rejects_a_number() {
        let dir = root("reason");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        let file = crate::closures::path(state.task_store.root());
        crate::closures::add(&file, "2027-04-01", "2027-04-02", Vec::new(), chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()).unwrap().unwrap();
        let id = crate::closures::list(&file, chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap())[0].id.clone();
        let body = json!({"id": id, "reason": 12});
        let (status, v) = call(&state, &base, true, "PUT", "/api/booking/closures", true, true, serde_json::to_vec(&body).unwrap()).await;
        assert_eq!(status, 400, "{v}");
        let kept = crate::closures::list(&file, chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert!(kept[0].reason.is_none(), "{:?}", kept[0].reason);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn calls_http_closures_old_request_keeps_the_reason() {
        let dir = root("reason");
        let state = state_of(&dir, "faq-test-pw");
        let base = serve(state.clone()).await;
        state.settings_store.attach_faq(true);
        let day = |n: i64| (chrono::Local::now().date_naive() + chrono::Duration::days(n)).format("%Y-%m-%d").to_string();
        let add = json!({"from": day(2), "to": day(4), "cancel": false, "reason": "holiday"});
        let (status, v) = send(&base, "POST", "/api/booking/closures", true, true, serde_json::to_vec(&add).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let id = v["closures"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(v["closures"][0]["reason"], "holiday");
        let old = json!({"from": day(6), "to": day(6), "cancel": false});
        let (status, v) = send(&base, "POST", "/api/booking/closures", true, true, serde_json::to_vec(&old).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let first = v["closures"].as_array().unwrap().iter().find(|c| c["id"].as_str() == Some(id.as_str())).unwrap();
        assert_eq!(first["reason"], "holiday", "an old add without a reason does not clear one already saved: {v}");
        let (status, v) = send(&base, "PUT", "/api/booking/closures", true, true, serde_json::to_vec(&json!({"id": id.clone()})).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let first = v["closures"].as_array().unwrap().iter().find(|c| c["id"].as_str() == Some(id.as_str())).unwrap();
        assert_eq!(first["reason"], "holiday", "a request that omits reason does not clear it");
        let long = "字".repeat(50);
        let (status, v) = send(&base, "PUT", "/api/booking/closures", true, true, serde_json::to_vec(&json!({"id": id.clone(), "reason": long})).unwrap()).await;
        assert_eq!(status, 200, "{v}");
        let reason = v["closures"].as_array().unwrap().iter().find(|c| c["id"].as_str() == Some(id.as_str())).unwrap()["reason"].as_str().unwrap();
        assert_eq!(crate::faq::grapheme_len(reason), crate::faq::REASON_MAX);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
