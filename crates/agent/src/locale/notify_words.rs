// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Words the owner reads (notifications, summaries, Telegram cards, the web
//! record), kept as one JSON file per core language in `data/i18n/notify/`.

use super::Lang;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::OnceLock;

/// The built-in files, English first: every other file falls back to it.
const FILES: [(Lang, &str); 9] = [
    (Lang::En, include_str!("../../data/i18n/notify/en.json")),
    (Lang::ZhTw, include_str!("../../data/i18n/notify/zh-TW.json")),
    (Lang::ZhCn, include_str!("../../data/i18n/notify/zh-CN.json")),
    (Lang::Ja, include_str!("../../data/i18n/notify/ja.json")),
    (Lang::Ko, include_str!("../../data/i18n/notify/ko.json")),
    (Lang::Es, include_str!("../../data/i18n/notify/es.json")),
    (Lang::Fr, include_str!("../../data/i18n/notify/fr.json")),
    (Lang::De, include_str!("../../data/i18n/notify/de.json")),
    (Lang::Pt, include_str!("../../data/i18n/notify/pt.json")),
];

/// Everything the owner reads that is a short phrase or a format: one value
/// per key of the files (`strings`, `lists` and `formats` side by side).
#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub struct Words {
    /// Speaker labels of the dialogue in the web record: the caller, the AI.
    pub d_caller: String,
    pub d_ai: String,
    // Notifications
    pub n_incoming: String,
    pub n_outgoing: String,
    pub n_summary: String,
    pub n_errand_ask_title: String,
    pub n_errand_ask_to: String,
    pub n_errand_ask_question: String,
    pub n_errand_ask_options: String,
    pub n_errand_ask_link: String,
    /// Appended to an errand result when they quoted a price and hung up
    /// before it was settled. Not a confirmation that it was booked.
    pub er_quote_left: String,
    pub n_blocked: String,
    pub n_voicemail: String,
    pub n_number: String,
    pub n_phone: String,
    pub n_time: String,
    pub n_reason: String,
    pub n_length: String,
    pub n_seconds: String,
    pub n_hidden: String,
    pub n_unknown: String,
    pub n_details: String,
    pub n_recording: String,
    /// `{}` = the announcement text.
    pub n_blocked_done: String,
    /// Label of the calendar suggestion line.
    pub n_calendar: String,
    pub n_test_title: String,
    pub n_test_body: String,
    /// Held-back calls of one number, in one message. `{number}` = the number,
    /// `{count}` = how many calls.
    pub n_repeat_title: String,
    pub n_repeat_body: String,
    /// The program stopped in the middle of a call.
    pub n_interrupted: String,
    // Post-call summary lines
    pub s_caller: String,
    pub s_matter: String,
    pub s_reply: String,
    pub s_todo: String,
    pub s_no_summary: String,
    pub s_ai_failed: String,
    /// The summary waits for the quota; `{time}` = when it is tried again.
    pub s_quota_wait: String,
    /// First line of a summary sent later; `{time}` = when the call was.
    pub s_late_summary: String,
    // Formats
    /// Between a label and its value ("Number: …", "號碼：…").
    pub sep: String,
    /// Between listed words.
    pub list_sep: String,
    /// Quotation marks around a quoted phrase.
    pub quote: [String; 2],
    /// chrono format of a date and time in notifications ([`super::date_time`]).
    pub dt_fmt: String,
    /// chrono format of a date alone ([`super::date_only`]).
    pub date_fmt: String,
    /// `{}` seconds / `{}` minutes ([`super::duration`]).
    pub u_sec: String,
    pub u_min: String,
    // Summaries written without the summary model. `{}` = a length
    // ([`super::duration`]) or the words that were named.
    pub s_no_service: String,
    pub s_see_transcript: String,
    pub s_no_transcript: String,
    pub s_listen_recording: String,
    pub s_unclear: String,
    pub s_ai_fail_matter: String,
    pub s_call_back_if_known: String,
    /// First line put above a summary when the AI never connected.
    pub s_ai_fail_prefix: String,
    /// `{}` = a length ([`super::duration`]): the AI never connected and the caller heard
    /// the not-available message before the system hung up.
    pub s_ai_fail_matter_played: String,
    /// Why the AI never connected, and what to do about it, when Gemini said so.
    pub s_ai_fail_why_quota: String,
    pub s_ai_fail_why_key: String,
    pub s_ai_fail_todo_quota: String,
    pub s_ai_fail_todo_key: String,
    pub s_stall_topic: String,
    pub s_stall_topic_kw: String,
    pub s_stall_reply: String,
    /// Nothing to do.
    pub s_nothing: String,
    // Voicemail (older menu flow): how the caller wants an answer. `{}` = the
    // number or address, or a length.
    pub vm_call_back_to: String,
    pub vm_call_back_unknown: String,
    pub s_numbers_said: String,
    pub vm_email_to: String,
    pub vm_email_unknown: String,
    pub vm_call_back_unchecked: String,
    pub vm_no_reply: String,
    pub vm_no_choice: String,
    pub vm_decide_callback: String,
    pub vm_length: String,
    pub vm_no_transcript: String,
    pub vm_task_failed: String,
    // Telegram task cards, their buttons and the follow-up message
    pub tc_status: String,
    pub tc_pending: String,
    pub tc_transcript: String,
    pub tc_confirm: String,
    pub tc_ignore: String,
    pub tc_confirm_ack: String,
    pub tc_ignore_ack: String,
    pub tc_task: String,
    pub tc_ignored_task: String,
    pub tc_done: String,
    pub tc_in_progress: String,
    pub tc_failed: String,
    pub tc_confirm_failed: String,
    pub tc_ignore_failed: String,
    // Why a task could not be carried out (`fulfill`, Gmail).
    // `{}` = the time that was not understood / the error.
    pub f_callback_waiting: String,
    pub f_callback_whitelist: String,
    pub f_callback_no_number: String,
    pub f_callback_send_failed: String,
    pub f_email_no_address: String,
    pub f_gmail_missing: String,
    pub f_bad_time: String,
    pub f_openclaw_failed: String,
    pub g_bad_address: String,
    pub g_no_recipient: String,
    pub g_bad_recipient: String,
    pub g_short_password: String,
    // The e-mail and the calendar event a task sends. `{}` = the caller.
    pub e_subject: String,
    pub e_summary: String,
    pub e_empty: String,
    pub e_appointment: String,
    // Appointments the AI takes on a call (`appointments`): the Telegram card,
    // its buttons and results, the summary line and the text to the caller.
    /// Weekday names, Monday first.
    pub ap_weekdays: [String; 7],
    /// chrono format of an appointment's time; `{}` = the weekday.
    pub ap_dt_fmt: String,
    /// chrono format of an end time on the same day ("15:00–16:00").
    pub ap_end_fmt: String,
    pub ap_confirm: String,
    pub ap_decline: String,
    pub ap_card_title: String,
    pub ap_what: String,
    pub ap_name: String,
    pub ap_d_phone: String,
    pub ap_d_people: String,
    pub ap_d_note: String,
    pub ap_sms: String,
    pub ap_sms_will: String,
    pub ap_sms_off: String,
    pub ap_sms_cannot: String,
    pub ap_pending: String,
    pub ap_replaced: String,
    pub ap_time_unconfirmed: String,
    pub ap_confirmed: String,
    pub ap_declined: String,
    pub ap_already: String,
    /// The link that adds an accepted appointment to the owner's calendar; `{}` = the link.
    pub ap_cal_link: String,
    /// After an accepted appointment: the others of the same call still waiting; `{}` = their times.
    pub ap_others_pending: String,
    pub ap_sms_sent: String,
    pub ap_sms_not_sent: String,
    pub ap_sms_old_app: String,
    pub ap_sms_offline: String,
    pub ap_sms_timeout: String,
    pub ap_sms_code: String,
    pub ap_done_nothing: String,
    pub ap_sms_hi_owner: String,
    pub ap_sms_hi: String,
    pub ap_sms_hi_shop: String,
    pub ap_sms_ok: String,
    pub ap_sms_no: String,
    /// The same text is already on its way.
    pub ap_sms_busy: String,
    /// An event that no longer stands could not be deleted; `{}` = when and what.
    pub ap_void_failed: String,
    /// The summary judged the call a sales call afterwards: the event the call
    /// put in the calendar was deleted; `{}` = when and what.
    pub ap_sales_voided: String,
    /// After the pending line of the summary: where to confirm; `{}` = the
    /// call's page in the web console.
    pub ap_web_confirm: String,
    /// The same without a known console address.
    pub ap_web_console: String,
    /// Label of the web link on the Telegram card.
    pub ap_web_label: String,
    // With the phone's calendar.
    /// In the calendar since the call.
    pub ap_booked: String,
    /// The button on a booked appointment's card.
    pub ap_cancel: String,
    pub ap_cancelled: String,
    pub ap_restored: String,
    /// The owner kept an appointment the caller wanted cancelled.
    pub ap_stays: String,
    pub ap_moved: String,
    /// The caller wants another time; `{}` = the one it has.
    pub ap_change_from: String,
    /// The call ended before the AI could say that it is booked.
    pub ap_unheard: String,
    /// It got into the calendar after the caller was told it waits.
    pub ap_untold: String,
    // Why a button did nothing.
    pub ap_busy_again: String,
    pub ap_open_app: String,
    pub ap_not_in_calendar: String,
    /// The owner changed the event in the calendar; `{}` = when and what.
    pub ap_event_edited: String,
    pub ap_change_failed: String,
    pub ap_past: String,
    /// Before a time kept for a caller is let go; `{}` = the time.
    pub ap_hold_ending: String,
    /// The event of a call that does not count was deleted; `{}` = when and what.
    pub ap_voided: String,
    // Texts to the caller; `{}` = the time.
    pub ap_sms_cancelled: String,
    pub ap_sms_moved: String,
    pub ap_sms_remind: String,
    pub ap_remind_missed: String,
    pub ap_remind_unknown: String,
    pub ap_on_time_off: String,
    /// `{new}` = the time that does not work, `{old}` = the one that stands.
    pub ap_sms_kept: String,
    pub ap_sms_restored: String,
    /// The phone was offline too long to do what the caller agreed; the owner decides.
    pub ap_offline_long: String,
    /// Title: a caller wants a booking cancelled.
    pub ap_wants_cancel: String,
    /// `{who}`, `{when}`: they asked after the deadline, so the owner decides.
    pub ap_late_cancel: String,
    /// `{who}`, `{when}`: they had asked that, and leave it as it is after all.
    pub ap_late_kept: String,
    /// Why a new time waits: asked after the deadline.
    pub ap_late_why: String,
    /// Agreed before the deadline and not done by itself; the owner decides.
    pub ap_said_in_time: String,
    // Lines of the call record, notifications and the note for the summary
    // model that were written in Chinese and English only.
    /// A number with its contact's name in a title; `{number}`, `{name}`.
    pub n_named_number: String,
    /// Headline of a call the phone turned away during another call;
    /// `{caller}`, `{device}`.
    pub n_cw_headline: String,
    /// What became of a blocked number's call that was declined while it rang.
    pub n_blocked_declined: String,
    /// Matter line of a call turned away during another call; `{sim}` = the
    /// SIM in brackets, or nothing.
    pub cw_matter: String,
    pub cw_end_hint: String,
    pub s_call_back_if_needed: String,
    pub bl_declined_reply: String,
    pub bl_declined_hint: String,
    pub bl_announced_hint: String,
    /// Where the middle of a long dialogue is left out for the summary model.
    pub h_clip_mark: String,
    // How the call ended, one line for the summary model.
    pub h_ai_fail_hangup: String,
    pub h_ai_fail_announced: String,
    pub h_ai_fail_voicemail: String,
    pub h_reject_hidden: String,
    pub h_reject_list: String,
    pub h_urgent_merged: String,
    pub h_urgent_failed: String,
    /// The urgent caller also said words only scammers say: the owner was not called.
    pub h_urgent_scam_words: String,
    pub h_urgent_transfer: String,
    pub h_stall_released: String,
    /// `{t}` = the kind of call.
    pub h_stall_spam: String,
    pub h_stall_spam_nokind: String,
    pub h_scam_stalling_off: String,
    pub h_ai_ended: String,
    // About a phone's call audio ([`crate::audio_fit`]): a new phone needs a test
    // call, the result, a later problem.
    pub n_fit_test_title: String,
    pub n_fit_test_body: String,
    pub n_fit_result_title: String,
    pub n_fit_failed_title: String,
    pub n_fit_ok: String,
    pub n_fit_adjusted: String,
    pub n_fit_problem: String,
    pub n_fit_unsupported: String,
    // The phone app's live call screens, their notifications and settings
    // ([`crate::live_feed`]): sent to the app in the owner's language.
    pub n_live_who_caller: String,
    pub n_live_who_ai: String,
    pub n_live_who_owner_note: String,
    pub n_live_who_carrier: String,
    pub n_live_btn_reject: String,
    pub n_live_btn_ai: String,
    pub n_live_btn_me: String,
    pub n_live_btn_hangup: String,
    pub n_live_btn_minimize: String,
    pub n_live_btn_take_over: String,
    pub n_live_btn_view: String,
    pub n_live_btn_send: String,
    pub n_live_btn_tell_ai: String,
    pub n_live_btn_collapse: String,
    pub n_live_translate: String,
    pub n_live_note_hint: String,
    pub n_live_note_hint_reply: String,
    pub n_live_ring_unknown: String,
    pub n_live_kind_mobile: String,
    pub n_live_kind_landline: String,
    pub n_live_kind_toll_free: String,
    pub n_live_kind_premium: String,
    pub n_live_kind_hidden: String,
    pub n_live_last_none: String,
    pub n_live_locked_hint: String,
    pub n_live_ai_listening: String,
    pub n_live_ai_speaking: String,
    pub n_live_verdict_delivery: String,
    pub n_live_verdict_bank_verify: String,
    pub n_live_verdict_important_notice: String,
    pub n_live_verdict_schedule_invite: String,
    pub n_live_verdict_casual_chat: String,
    pub n_live_verdict_wrong_number: String,
    pub n_live_verdict_scam: String,
    pub n_live_verdict_sales: String,
    pub n_live_advice_calm: String,
    pub n_live_advice_careful: String,
    pub n_live_advice_urgent: String,
    pub n_live_note_dropped_other: String,
    pub n_live_note_send_failed: String,
    pub n_live_overlay_need_permission: String,
    pub n_live_evt_ai_live: String,
    pub n_live_evt_important_call: String,
    pub n_live_evt_urgent: String,
    pub n_live_evt_scam: String,
    pub n_live_evt_summary: String,
    pub n_live_evt_errand_result: String,
    pub n_live_evt_ai_question: String,
    pub n_live_evt_reminder: String,
}

impl Words {
    /// The live call screens' words, by key without the `n_live_` prefix.
    pub fn live_labels(&self) -> Vec<(&'static str, &str)> {
        vec![
            ("who_caller", self.n_live_who_caller.as_str()),
            ("who_ai", self.n_live_who_ai.as_str()),
            ("who_owner_note", self.n_live_who_owner_note.as_str()),
            ("who_carrier", self.n_live_who_carrier.as_str()),
            ("btn_reject", self.n_live_btn_reject.as_str()),
            ("btn_ai", self.n_live_btn_ai.as_str()),
            ("btn_me", self.n_live_btn_me.as_str()),
            ("btn_hangup", self.n_live_btn_hangup.as_str()),
            ("btn_minimize", self.n_live_btn_minimize.as_str()),
            ("btn_take_over", self.n_live_btn_take_over.as_str()),
            ("btn_view", self.n_live_btn_view.as_str()),
            ("btn_send", self.n_live_btn_send.as_str()),
            ("btn_tell_ai", self.n_live_btn_tell_ai.as_str()),
            ("btn_collapse", self.n_live_btn_collapse.as_str()),
            ("translate", self.n_live_translate.as_str()),
            ("note_hint", self.n_live_note_hint.as_str()),
            ("note_hint_reply", self.n_live_note_hint_reply.as_str()),
            ("ring_unknown", self.n_live_ring_unknown.as_str()),
            ("kind_mobile", self.n_live_kind_mobile.as_str()),
            ("kind_landline", self.n_live_kind_landline.as_str()),
            ("kind_toll_free", self.n_live_kind_toll_free.as_str()),
            ("kind_premium", self.n_live_kind_premium.as_str()),
            ("kind_hidden", self.n_live_kind_hidden.as_str()),
            ("last_none", self.n_live_last_none.as_str()),
            ("locked_hint", self.n_live_locked_hint.as_str()),
            ("ai_listening", self.n_live_ai_listening.as_str()),
            ("ai_speaking", self.n_live_ai_speaking.as_str()),
            ("verdict_delivery", self.n_live_verdict_delivery.as_str()),
            ("verdict_bank_verify", self.n_live_verdict_bank_verify.as_str()),
            ("verdict_important_notice", self.n_live_verdict_important_notice.as_str()),
            ("verdict_schedule_invite", self.n_live_verdict_schedule_invite.as_str()),
            ("verdict_casual_chat", self.n_live_verdict_casual_chat.as_str()),
            ("verdict_wrong_number", self.n_live_verdict_wrong_number.as_str()),
            ("verdict_scam", self.n_live_verdict_scam.as_str()),
            ("verdict_sales", self.n_live_verdict_sales.as_str()),
            ("advice_calm", self.n_live_advice_calm.as_str()),
            ("advice_careful", self.n_live_advice_careful.as_str()),
            ("advice_urgent", self.n_live_advice_urgent.as_str()),
            ("note_dropped_other", self.n_live_note_dropped_other.as_str()),
            ("note_send_failed", self.n_live_note_send_failed.as_str()),
            ("overlay_need_permission", self.n_live_overlay_need_permission.as_str()),
            ("evt_ai_live", self.n_live_evt_ai_live.as_str()),
            ("evt_important_call", self.n_live_evt_important_call.as_str()),
            ("evt_urgent", self.n_live_evt_urgent.as_str()),
            ("evt_scam", self.n_live_evt_scam.as_str()),
            ("evt_summary", self.n_live_evt_summary.as_str()),
            ("evt_errand_result", self.n_live_evt_errand_result.as_str()),
            ("evt_ai_question", self.n_live_evt_ai_question.as_str()),
            ("evt_reminder", self.n_live_evt_reminder.as_str()),
        ]
    }
}

/// The `strings`, `lists` and `formats` of a file in one object; nothing
/// when the text is no JSON object.
fn flatten(text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    if let Ok(Value::Object(file)) = serde_json::from_str::<Value>(text) {
        for section in ["strings", "lists", "formats"] {
            if let Some(Value::Object(m)) = file.get(section) {
                out.extend(m.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
    }
    out
}

/// A text where English has a text, a list of texts as long as English's
/// where English has a list.
fn same_shape(en: &Value, v: &Value) -> bool {
    match (en, v) {
        (Value::String(_), Value::String(_)) => true,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && b.iter().all(Value::is_string),
        _ => false,
    }
}

/// English with the keys of `text` laid over it: keys English does not have
/// are left out, missing ones stay English.
fn load(text: &str) -> Words {
    let mut merged = flatten(FILES[0].1);
    for (k, v) in flatten(text) {
        if merged.get(&k).is_some_and(|en| same_shape(en, &v)) {
            merged.insert(k, v);
        }
    }
    serde_json::from_value(Value::Object(merged)).expect("the English notify file names every field of Words")
}

static CACHE: [OnceLock<Words>; 9] = [const { OnceLock::new() }; 9];

/// The words of a translated file (strings, lists and formats of the
/// translations' notify part) laid over English: only keys English has are
/// read, missing ones stay English.
pub(crate) fn words_over_english(text: &str) -> Words {
    load(text)
}

/// The words of a language, read from its file the first time they are
/// needed. Languages beyond the nine core ones read their translation when it
/// reaches the notify stage ([crate::locales_store]), else English.
pub fn words(lang: Lang) -> super::Held<Words> {
    if let Lang::Ext(e) = lang {
        if let Some(w) = crate::locales_store::current().words(e) {
            return super::Held::Snap(w);
        }
    }
    let i = FILES.iter().position(|(l, _)| *l == lang).unwrap_or(0);
    super::Held::Builtin(CACHE[i].get_or_init(|| load(FILES[i].1)))
}

/// The words of what the owner reads ([`super::notify_lang`]).
pub fn notify_words() -> super::Held<Words> {
    words(super::notify_lang())
}

#[cfg(test)]
mod tests {
    use super::{flatten, load, words, FILES};
    use crate::locale::{Ext, Lang, CORE};
    use serde_json::Value;
    use sha2::{Digest, Sha256};

    /// SHA-256 (of the text with LF line ends) and key count of every file.
    /// The first 124 keys were written from the old `Phrases` constants, the
    /// next 22 from the lines of the code that were Chinese and English only,
    /// `h_urgent_scam_words` came after them, then the six `s_ai_fail_` and
    /// `h_ai_fail_announced` texts on why the AI could not answer, and the eight
    /// `n_fit_` texts about a phone's call audio, then `s_quota_wait` and
    /// `s_late_summary` for a summary that waits for the quota, five
    /// `n_errand_ask_` labels for questions during a call, and the 49
    /// `n_live_` words of the phone app's live call screens, then the 20 `ap_`
    /// ones for appointments in the phone's calendar. Update the hashes here
    /// when changing the files.
    const GOLDEN: [(&str, &str, usize); 9] = [
        ("en", "72f6d0fdb6d8d5705302162955bd7a522cdd147156ba33b42747d256feb6ba3d", 256),
        ("zh-TW", "d2bce3ef38879556bf094200efb84451ec72a146c3ccfe141e487f7015549ecc", 256),
        ("zh-CN", "c7309e0891b5ebf4451c94d3755744dcbb8b8a82fa9ab2e81dbe404253cb6237", 256),
        ("ja", "3efebe0936d5cb6f81a38d16f861ef48a96bb785ef4ee1dc7f1c0732c87a92cb", 256),
        ("ko", "b0acfa8f6b3abfa1e50838ea0ba2490627e78f6a529c0d023f5b67d9a727975b", 256),
        ("es", "91056fbefdf7bbfade9e0fc2303eb1609ff0dee8ad8cf9471c057233c51596fc", 256),
        ("fr", "145e6326645c2b69118054a9ffc3f0aed217cf6ead7e33febbee139cbee7a82e", 256),
        ("de", "58087ab2ef7c69eca4d506e270f180725b98998d634b07d43f2892af2a653a17", 256),
        ("pt", "dd19c09924dba30c82fdb5674ff712cc89316894ddaaf013ac434eabb33d7272", 256),
    ];

    const META: &str = include_str!("../../data/i18n/notify/_meta.json");

    /// The lines that were Chinese-and-English-only, as the code wrote them
    /// before they moved into the files: (key, zh-TW, en). Simplified Chinese
    /// was the converter's output for the zh-TW line.
    const OLD_LINES: &[(&str, &str, &str)] = &[
        ("n_named_number", "{number}（{name}）", "{number} ({name})"),
        ("n_cw_headline", "通話中插播未接：{caller}（{device}）", "Missed while on another call: {caller} ({device})"),
        ("n_blocked_declined", "已直接拒接", "Declined"),
        ("cw_matter", "通話中插播，已拒接{sim}", "Missed during another call; declined{sim}"),
        ("cw_end_hint", "通話中插播，已拒接", "Missed during another call; declined"),
        ("s_call_back_if_needed", "有需要請回電", "Call back if needed"),
        ("bl_declined_reply", "已直接拒接", "Declined"),
        ("bl_declined_hint", "黑名單已拒接", "Blocked number declined"),
        ("bl_announced_hint", "黑名單已播語音掛斷", "Blocked number: announcement played, then hung up"),
        ("h_clip_mark", "…（中間省略）…", "… (middle left out) …"),
        ("h_ai_fail_hangup", "AI 連不上，系統直接掛斷，對方沒聽到任何回應", "the AI could not connect; the system hung up and the caller heard nothing"),
        ("h_ai_fail_voicemail", "AI 失敗，改走語音留言", "the AI failed; the call went to voicemail"),
        ("h_reject_hidden", "未顯示號碼，播拒接語音後掛斷（AI 沒有接）", "hidden number: the refusal announcement was played, then hung up (the AI did not answer)"),
        ("h_reject_list", "黑名單：播無法接通語音後掛斷（AI 沒有接）", "blocked number: the unavailable announcement was played, then hung up (the AI did not answer)"),
        ("h_urgent_merged", "來電者說有急事：手機打給主人，主人接起來後直接跟來電者通話，AI 退出；這通沒有被當成推銷或詐騙拖延時間", "the caller said it was urgent: the phone called the owner, who picked up and was put through to the caller, and the AI left; this call was not treated as a sales or scam call to stall"),
        ("h_urgent_failed", "來電者說有急事：手機打給主人但沒接通，AI 跟對方說主人會盡快回電；這通沒有被當成推銷或詐騙拖延時間，「要處理」寫盡快回電給對方", "the caller said it was urgent: the phone called the owner but did not get through, and the AI told the caller the owner would call back soon; this call was not treated as a sales or scam call to stall, so the to-do is to call them back as soon as possible"),
        ("h_urgent_transfer", "來電者說有急事，系統已馬上通知主人；這通沒有被當成推銷或詐騙拖延時間，「要處理」寫盡快回電給對方", "the caller said it was urgent and the owner was alerted at once; this call was not treated as a sales or scam call to stall, so the to-do is to call them back as soon as possible"),
        ("h_stall_released", "系統一度以為是推銷／詐騙，再確認一次是正常電話，AI 回到正常應對", "the system first took it for a sales / scam call; a second check found an ordinary call and the AI went back to talking normally"),
        ("h_stall_spam", "系統判斷是推銷／詐騙（{t}），AI 改成故意陪他聊、拖時間", "the system judged it a sales / scam call ({t}), so the AI deliberately kept the caller talking to waste their time"),
        ("h_stall_spam_nokind", "系統判斷像推銷／詐騙，AI 改成故意陪他聊、拖時間", "the system judged it a sales / scam call, so the AI deliberately kept the caller talking to waste their time"),
        ("h_scam_stalling_off", "系統判斷是推銷／詐騙（{t}）；拖延功能關著，AI 照一般方式應對", "the system judged it a sales / scam call ({t}); stalling is off, so the AI answered as usual"),
        ("h_ai_ended", "AI 接聽並對話後結束（AI 說掰掰掛斷，或對方先掛）", "the AI answered and talked; the call ended normally (the AI said goodbye and hung up, or the caller hung up first)"),
    ];

    /// The keys of [`OLD_LINES`], the ones the six other languages were added to.
    const FILLED_KEYS: &[&str] = &["n_named_number", "n_cw_headline", "n_blocked_declined", "cw_matter", "cw_end_hint", "s_call_back_if_needed", "bl_declined_reply", "bl_declined_hint", "bl_announced_hint", "h_clip_mark", "h_ai_fail_hangup", "h_ai_fail_voicemail", "h_reject_hidden", "h_reject_list", "h_urgent_merged", "h_urgent_failed", "h_urgent_transfer", "h_stall_released", "h_stall_spam", "h_stall_spam_nokind", "h_scam_stalling_off", "h_ai_ended"];

    /// Texts a language writes the way English does, as (language code, key).
    const SAME_AS_ENGLISH: &[(&str, &str)] = &[
        ("ko", "n_named_number"),
        ("es", "n_named_number"),
        ("fr", "n_named_number"),
        ("de", "n_named_number"),
        ("pt", "n_named_number"),
    ];

    const SLOTS: [(&str, &str); 6] = [
        ("number", "0912345678"),
        ("name", "陳國華"),
        ("caller", "0912345678"),
        ("device", "Pixel 9"),
        ("sim", " (SIM TW)"),
        ("t", "疑似詐騙：假冒客服"),
    ];

    /// A text with the named slots replaced, one after the other.
    fn plain(template: &str) -> String {
        SLOTS.iter().fold(template.to_string(), |s, (k, v)| s.replace(&format!("{{{k}}}"), v))
    }

    fn word(l: Lang, key: &str) -> String {
        let w = serde_json::to_value(&*words(l)).expect("serialize");
        w[key].as_str().unwrap_or_else(|| panic!("{key} is no text")).to_string()
    }

    /// Keys a language leaves empty on purpose, as (language code, key).
    const MAY_BE_EMPTY: &[(&str, &str)] = &[];

    fn lf(text: &str) -> String {
        text.replace("\r\n", "\n")
    }

    fn key_count(text: &str) -> usize {
        let v: Value = serde_json::from_str(text).expect("valid JSON");
        assert_eq!(v["schema"], 1);
        ["strings", "lists", "formats"]
            .iter()
            .map(|s| v[*s].as_object().expect("section").len())
            .sum()
    }

    /// The texts of a value: a text alone or the items of a list.
    fn texts(v: &Value) -> Vec<String> {
        match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().map(|x| x.as_str().expect("a list of texts").to_string()).collect(),
            other => panic!("neither a text nor a list: {other}"),
        }
    }

    /// The `{}` / `{name}` slots of a text, sorted.
    fn slots(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(i) = rest.find('{') {
            let after = &rest[i + 1..];
            match after.find('}') {
                Some(j) if after[..j].chars().all(|c| c.is_ascii_lowercase() || c == '_') => {
                    out.push(format!("{{{}}}", &after[..j]));
                    rest = &after[j + 1..];
                }
                _ => rest = after,
            }
        }
        out.sort();
        out
    }

    #[test]
    fn notify_files_match_their_golden_hashes() {
        for ((lang, text), (code, sha, keys)) in FILES.iter().zip(GOLDEN) {
            assert_eq!(lang.code(), code);
            let text = lf(text);
            let got = format!("{:x}", Sha256::digest(text.as_bytes()));
            assert_eq!(got, sha, "{code}.json changed; if on purpose, update GOLDEN");
            assert_eq!(key_count(&text), keys, "{code}.json");
        }
    }

    #[test]
    fn every_core_file_has_exactly_the_english_keys() {
        let en: Vec<String> = flatten(FILES[0].1).keys().cloned().collect();
        for (lang, text) in FILES {
            let keys: Vec<String> = flatten(text).keys().cloned().collect();
            assert_eq!(keys, en, "{lang:?}");
        }
    }

    #[test]
    fn every_value_is_filled_and_has_the_slots_of_english() {
        let en = serde_json::to_value(&*words(Lang::En)).expect("serialize");
        let en = en.as_object().expect("object");
        for l in CORE {
            let w = serde_json::to_value(&*words(l)).expect("serialize");
            let w = w.as_object().expect("object");
            assert_eq!(w.len(), en.len(), "{l:?}");
            for (k, v) in w {
                let (got, want) = (texts(v), texts(&en[k]));
                assert_eq!(got.len(), want.len(), "{l:?} {k}");
                for (x, e) in got.iter().zip(&want) {
                    if !MAY_BE_EMPTY.contains(&(l.code(), k.as_str())) {
                        assert!(!x.is_empty(), "{l:?} {k}");
                    }
                    assert_eq!(slots(x), slots(e), "{l:?} {k}: {x}");
                }
            }
        }
    }

    #[test]
    fn lines_that_were_chinese_and_english_only_read_as_before() {
        use crate::locale::fill_in;
        assert_eq!(OLD_LINES.len(), FILLED_KEYS.len());
        for (key, tw, en) in OLD_LINES {
            let (tw, en) = (plain(tw), plain(en));
            assert_eq!(fill_in(Lang::ZhTw, &word(Lang::ZhTw, key), &SLOTS), tw, "{key}");
            assert_eq!(fill_in(Lang::En, &word(Lang::En, key), &SLOTS), en, "{key}");
            assert_eq!(fill_in(Lang::ZhCn, &word(Lang::ZhCn, key), &SLOTS), crate::zh_convert::to_cn(&tw), "{key}");
            // Without slots the Simplified file holds the converter's output.
            assert_eq!(word(Lang::ZhCn, key), crate::zh_convert::to_cn(&word(Lang::ZhTw, key)), "{key}");
        }
    }

    #[test]
    fn the_filled_in_languages_are_written_not_left_in_english() {
        for l in [Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt] {
            for key in FILLED_KEYS {
                if !SAME_AS_ENGLISH.contains(&(l.code(), *key)) {
                    assert_ne!(word(l, key), word(Lang::En, key), "{l:?} {key}");
                }
            }
        }
    }

    #[test]
    fn urgent_lines_name_the_to_do_label_of_their_own_language() {
        for l in CORE.into_iter().filter(|l| *l != Lang::En) {
            for key in ["h_urgent_failed", "h_urgent_scam_words", "h_urgent_transfer"] {
                assert!(word(l, key).contains(words(l).s_todo.as_str()), "{l:?} {key}");
            }
        }
    }

    #[test]
    fn formats_read_as_chrono_formats() {
        use chrono::format::{Item, StrftimeItems};
        for l in CORE {
            let w = words(l);
            for f in [&w.dt_fmt, &w.date_fmt, &w.ap_dt_fmt, &w.ap_end_fmt] {
                assert!(StrftimeItems::new(f).all(|i| !matches!(i, Item::Error)), "{l:?}: {f}");
            }
        }
    }

    #[test]
    fn unknown_keys_are_left_out_and_missing_ones_read_english() {
        // Without translations every other language reads English.
        crate::locales_store::testing::use_empty();
        let en = words(Lang::En);
        let w = load(r#"{"schema":1,"strings":{"n_incoming":"X","no_such_key":"Y","n_outgoing":["Z"]},"lists":{"quote":["<",">","!"]}}"#);
        assert_eq!(w.n_incoming, "X");
        assert_eq!(w.n_outgoing, en.n_outgoing);
        assert_eq!(w.quote, en.quote);
        assert_eq!(w.n_summary, en.n_summary);
        assert_eq!(load("not JSON").n_summary, en.n_summary);
        for e in Ext::all() {
            assert!(std::ptr::eq(&*words(Lang::Ext(e)), &*en), "{e:?}");
        }
    }

    /// The live screens get every `n_live_` word, under its key without the
    /// prefix, each one once, in every core language.
    #[test]
    fn the_live_labels_are_every_n_live_word() {
        for l in CORE {
            let w = words(l);
            let all = serde_json::to_value(&*w).expect("serialize");
            let mut want: Vec<String> = all
                .as_object()
                .expect("object")
                .keys()
                .filter_map(|k| k.strip_prefix("n_live_").map(str::to_string))
                .collect();
            want.sort();
            let mut got: Vec<String> = w.live_labels().iter().map(|(k, _)| k.to_string()).collect();
            got.sort();
            assert_eq!(got, want, "{l:?}");
            for (k, v) in w.live_labels() {
                assert_eq!(all[format!("n_live_{k}")], v, "{l:?} {k}");
            }
        }
    }

    #[test]
    fn every_key_has_its_meta() {
        let meta: serde_json::Map<String, Value> = serde_json::from_str(META).expect("valid JSON");
        let en = flatten(FILES[0].1);
        assert_eq!(meta.keys().collect::<Vec<_>>(), en.keys().collect::<Vec<_>>());
        for (k, m) in &meta {
            for field in ["where", "who"] {
                assert!(m[field].as_str().is_some_and(|s| !s.trim().is_empty()), "{k} {field}");
            }
            let mut got: Vec<String> = texts(&m["placeholders"]);
            got.sort();
            let want: Vec<String> = {
                let mut s: Vec<String> = texts(&en[k]).iter().flat_map(|t| slots(t)).collect();
                s.sort();
                s
            };
            assert_eq!(got, want, "{k}");
        }
    }
}
