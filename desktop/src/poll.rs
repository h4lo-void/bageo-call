// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Background polling of Bageo every 5 seconds.

use std::sync::atomic::Ordering;
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt as _;

use crate::notify::{CallWatch, Notice, SmsWatch, SummaryWatch};
use crate::state::{lock, Shared};
use crate::status::{self, DevicesResult, Snapshot};
use crate::{config, local, toast, tray};

const INTERVAL: Duration = Duration::from_secs(5);
/// Used while waiting for a Bageo this program has just started.
const LAUNCH_INTERVAL: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(4);
/// The console address is re-read from /health once per this many rounds.
const UI_URL_EVERY: u64 = 12;
/// While no reported address has opened yet, it is tried again on the next
/// rounds, this many times, before falling back to once per UI_URL_EVERY.
const UI_URL_QUICK_TRIES: u32 = 5;
/// Failed rounds before automatic discovery starts over.
const REDISCOVER_AFTER: u32 = 3;
const TOKEN_HEADER: &str = "x-calls-token";
/// The header Bageo's console sends; Bageo signs in only requests that carry it.
const CONSOLE_HEADER: &str = "x-bageo-console";
/// The cookie of a console sign-in.
const SESSION_COOKIE: &str = "bageo_session";
/// The sign-in cookie Bageo sets when it is reached over TLS.
const HOST_SESSION_COOKIE: &str = "__Host-bageo_session";
/// After Bageo turned the saved password down, rounds before it is tried again
/// (about five minutes), so a wrong password is not guessed over and over.
const RETRY_REFUSED_AFTER: u64 = 60;

/// Whether a redirect from `from` to `to` stays with the same Bageo: same host and port, and
/// the same scheme or http to https (on the default ports that counts as the same place).
fn redirect_stays(from: &reqwest::Url, to: &reqwest::Url) -> bool {
    let scheme_ok = from.scheme() == to.scheme() || (from.scheme() == "http" && to.scheme() == "https");
    let port = |u: &reqwest::Url| match (u.port(), u.scheme()) {
        (Some(p), _) => Some(p),
        (None, "http") | (None, "https") => None,
        (None, _) => u.port_or_known_default(),
    };
    scheme_ok
        && from.host_str().is_some_and(|h| to.host_str().is_some_and(|t| t.eq_ignore_ascii_case(h)))
        && port(from) == port(to)
}

/// The client for talking to Bageo. Requests may carry the password header, which a
/// redirect would otherwise take along to another host: only redirects that stay with
/// the same Bageo are followed, any other one comes back as is.
fn http_client() -> Option<Client> {
    let same_bageo = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let ok = attempt.previous().first().is_some_and(|first| redirect_stays(first, attempt.url()));
        if ok {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    Client::builder().no_proxy().timeout(TIMEOUT).redirect(same_bageo).build().ok()
}

/// What a request carries to Bageo.
#[derive(Clone, Copy)]
enum Cred<'a> {
    Nothing,
    /// The sign-in cookie (`name=value`).
    Cookie(&'a str),
    /// The password itself: only for a Bageo from before sign-ins.
    Password(&'a str),
}

async fn get(client: &Client, url: &str, cred: Cred<'_>) -> Option<(u16, Option<Value>)> {
    let mut req = client.get(url);
    match cred {
        Cred::Nothing => {}
        Cred::Cookie(c) => req = req.header(reqwest::header::COOKIE, c),
        Cred::Password(p) => req = req.header(TOKEN_HEADER, p),
    }
    let resp = req.send().await.ok()?;
    let code = resp.status().as_u16();
    // A 403 says why (`set_password`: Bageo has no console password yet).
    let body = if code == 200 || code == 403 { resp.json::<Value>().await.ok() } else { None };
    Some((code, body))
}

/// An answer of /health: Some only for HTTP 200 with `"ok": true`.
fn health_of(got: Option<(u16, Option<Value>)>) -> Option<Value> {
    match got {
        Some((200, body)) => body.filter(|b| b.get("ok").and_then(Value::as_bool) == Some(true)),
        _ => None,
    }
}

/// GET {base}health with nothing: whether Bageo is there, and its version.
async fn health(client: &Client, base: &str) -> Option<Value> {
    health_of(get(client, &format!("{base}health"), Cred::Nothing).await)
}

fn devices_of(got: Option<(u16, Option<Value>)>) -> DevicesResult {
    match got {
        Some((200, Some(body))) => DevicesResult::Detail(body),
        Some((401, _)) => DevicesResult::Locked,
        Some((403, Some(body))) if matches!(body.get("code").and_then(Value::as_str), Some("set_password" | "need_password")) => {
            DevicesResult::SetPassword
        }
        _ => DevicesResult::Unavailable,
    }
}

async fn discover(client: &Client, candidates: &[String]) -> Option<(String, Value)> {
    for base in candidates {
        if let Some(h) = health(client, base).await {
            return Some((base.clone(), h));
        }
    }
    None
}

/// How this program gets in at one Bageo.
#[derive(Clone, Debug, PartialEq)]
enum Access {
    /// Signed in: the cookie (`name=value`) goes with every request, the password does not.
    Cookie(String),
    /// Bageo has no password.
    Open,
    /// A Bageo from before sign-ins: the password goes with every request, as it
    /// did, because the owner said so for this address.
    Password,
    /// A Bageo from before sign-ins that the owner has not said yes to: nothing
    /// is sent, the window asks first ([`Snapshot::legacy_ask`]).
    AskLegacy,
    /// Bageo turned the password down (or asked to wait) in this round: tried
    /// again after [`RETRY_REFUSED_AFTER`] rounds or when the settings change.
    Refused(u64),
}

/// The sign-in cookie a `Set-Cookie` answer sets (`name=value`).
fn session_cookie(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .find(|p| {
            p.split_once('=')
                .is_some_and(|(k, v)| matches!(k.trim(), SESSION_COOKIE | HOST_SESSION_COOKIE) && !v.trim().is_empty())
        })
        .map(str::to_string)
}

/// Trades the password for a sign-in at `base` (only ever called for a trusted
/// address). None when Bageo could not be asked (try again next time).
async fn sign_in(client: &Client, base: &str, password: &str, round: u64) -> Option<Access> {
    let resp = client
        .post(format!("{base}calls/api/login"))
        .header(TOKEN_HEADER, password)
        .header(CONSOLE_HEADER, "1")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body("{}")
        .send()
        .await
        .ok()?;
    match resp.status().as_u16() {
        200 => Some(session_cookie(resp.headers()).map(Access::Cookie).unwrap_or(Access::Open)),
        401 | 429 => Some(Access::Refused(round)),
        // No such route: a Bageo from before sign-ins (or something posing as
        // one): the password goes there with every request only once the owner says so.
        404 | 405 => Some(Access::AskLegacy),
        _ => None,
    }
}

struct Poller {
    client: Client,
    system_locale: String,
    /// Address found by discovery. Kept in memory only.
    found: Option<String>,
    failures: u32,
    last_good: Option<Snapshot>,
    round: u64,
    /// Console address Bageo reports about itself (may be empty).
    ui_url: String,
    refresh_ui_url: bool,
    /// Failed checks in a row of the shown ui_url.
    ui_url_misses: u32,
    /// Quick re-checks used while nothing is shown yet.
    ui_url_tries: u32,
    lang: String,
    calls: CallWatch,
    sms: SmsWatch,
    summary: SummaryWatch,
    calls_on: bool,
    sms_on: bool,
    summary_on: bool,
    /// The Bageo base address the watchers last looked at.
    watched_base: Option<String>,
    /// How this program gets in at the Bageo it talks to (its base address).
    access: Option<(String, Access)>,
    /// The address where the owner let an older Bageo have the password with every request.
    legacy_ok: String,
    /// The window was shown once to set the first password.
    asked_first_password: bool,
}

impl Poller {
    fn new(system_locale: String) -> Option<Self> {
        let client = http_client()?;
        let lang = status::locale_to_lang(&system_locale);
        Some(Poller {
            client,
            system_locale,
            found: None,
            failures: 0,
            last_good: None,
            round: 0,
            ui_url: String::new(),
            refresh_ui_url: true,
            ui_url_misses: 0,
            ui_url_tries: 0,
            lang,
            calls: CallWatch::default(),
            sms: SmsWatch::default(),
            summary: SummaryWatch::default(),
            calls_on: false,
            sms_on: false,
            summary_on: false,
            watched_base: None,
            access: None,
            legacy_ok: String::new(),
            asked_first_password: false,
        })
    }

    /// The credential for a request now (the password only to a Bageo from before sign-ins).
    fn cred<'a>(&'a self, password: &'a str) -> Cred<'a> {
        match self.access.as_ref().map(|(_, a)| a) {
            Some(Access::Cookie(c)) => Cred::Cookie(c),
            Some(Access::Password) => Cred::Password(password),
            _ => Cred::Nothing,
        }
    }

    /// GET `url` of `base` the way this program gets in there. With a saved
    /// password it signs in once and then sends only the sign-in cookie; it
    /// signs in again when the sign-in ended (30 days, signed out everywhere,
    /// a new password). Only called for a trusted address.
    async fn get_in(&mut self, base: &str, url: &str, password: Option<&str>) -> Option<(u16, Option<Value>)> {
        let Some(pw) = password else {
            return get(&self.client, url, Cred::Nothing).await;
        };
        if self.access.as_ref().is_some_and(|(b, _)| b != base) {
            self.access = None;
        }
        let round = self.round;
        let due = match self.access.as_ref().map(|(_, a)| a) {
            None => true,
            Some(Access::Refused(at)) => round.saturating_sub(*at) >= RETRY_REFUSED_AFTER,
            Some(_) => false,
        };
        if due {
            self.access = self.sign_in_at(base, pw, round).await;
        }
        let got = get(&self.client, url, self.cred(pw)).await;
        let ended = matches!(got, Some((401, _)))
            && !due
            && matches!(self.access.as_ref().map(|(_, a)| a), Some(Access::Cookie(_)) | Some(Access::Open));
        if !ended {
            return got;
        }
        self.access = self.sign_in_at(base, pw, round).await;
        get(&self.client, url, self.cred(pw)).await
    }

    /// [`sign_in`], and for an older Bageo the owner's answer about it.
    async fn sign_in_at(&self, base: &str, pw: &str, round: u64) -> Option<(String, Access)> {
        let access = sign_in(&self.client, base, pw, round).await?;
        let same = |a: &str| status::normalize_address(a).map(|n| n.to_lowercase());
        let access = match access {
            Access::AskLegacy if !self.legacy_ok.is_empty() && same(&self.legacy_ok) == same(base) => Access::Password,
            other => other,
        };
        Some((base.to_string(), access))
    }

    /// The address whose older Bageo waits for the owner's yes, if any.
    fn legacy_ask(&self) -> String {
        match &self.access {
            Some((base, Access::AskLegacy)) => base.clone(),
            _ => String::new(),
        }
    }

    fn forget(&mut self) {
        self.found = None;
        self.failures = 0;
        self.last_good = None;
        self.ui_url.clear();
        self.refresh_ui_url = true;
        self.ui_url_misses = 0;
        self.ui_url_tries = 0;
        self.calls.reset();
        self.sms.reset();
        self.summary.reset();
        self.watched_base = None;
        // New settings (address, password): sign in afresh.
        self.access = None;
    }

    fn address(&self, base: Option<&str>) -> String {
        match base {
            None => String::new(),
            Some(b) => status::shown_address(b, &self.ui_url, !self.ui_url.is_empty()),
        }
    }

    /// Looks for new calls, text messages and call summaries. Updates `snap.sms_supported`.
    async fn collect_notices(
        &mut self,
        cfg: &config::Config,
        base: &str,
        password: Option<&str>,
        health_json: &Value,
        snap: &mut Snapshot,
    ) -> Vec<Notice> {
        let mut notices = Vec::new();
        if self.watched_base.as_deref() != Some(base) {
            self.calls.reset();
            self.sms.reset();
            self.summary.reset();
            self.watched_base = Some(base.to_string());
        }

        if cfg.notify_calls {
            if !self.calls_on {
                self.calls.reset();
                self.calls_on = true;
            }
            match self.get_in(base, &format!("{base}calls/api/live"), password).await {
                Some((200, Some(body))) => notices.extend(self.calls.on_live(&body, &snap.phones, &snap.address)),
                Some((401, _)) => {
                    let active = status::count(health_json.get("active_call_count"));
                    notices.extend(self.calls.on_active_count(active, &snap.address));
                }
                _ => {}
            }
        } else {
            self.calls_on = false;
        }

        if cfg.notify_sms {
            if !self.sms_on {
                self.sms.reset();
                self.sms_on = true;
            }
            if self.sms.due() {
                let url = match self.sms.after() {
                    Some(id) => format!("{base}calls/api/notify/recent?after={id}"),
                    None => format!("{base}calls/api/notify/recent"),
                };
                match self.get_in(base, &url, password).await {
                    Some((200, Some(body))) => notices.extend(self.sms.on_response(&body, &snap.address)),
                    Some((404, _)) => self.sms.on_not_found(),
                    _ => self.sms.on_error(),
                }
            }
            snap.sms_supported = self.sms.supported;
        } else {
            self.sms_on = false;
            snap.sms_supported = None;
        }

        if cfg.notify_summary {
            if !self.summary_on {
                self.summary.reset();
                self.summary_on = true;
            }
            // Quiet on any failure (an older Bageo, a missing password): calls and texts go on.
            if self.summary.due() {
                if let Some((200, Some(body))) = self.get_in(base, &format!("{base}calls/api/list?limit=10"), password).await {
                    notices.extend(self.summary.on_list(&body, &snap.address, &snap.lang));
                }
            }
        } else {
            self.summary_on = false;
        }
        notices
    }

    async fn run_round(&mut self, app: &AppHandle) -> Snapshot {
        let shared = app.state::<Shared>();
        if shared.reset.swap(false, Ordering::SeqCst) {
            self.forget();
        }
        let cfg = lock(&shared.config).clone();
        let configured = status::normalize_address(&cfg.address);
        let password = lock(&shared.password).clone();
        let has_password = password.is_some();
        let round = self.round;
        self.round += 1;

        // Bageo next to this program, and whether this program is the one running it.
        let local_base = shared.local.as_ref().map(|l| l.base.as_str());
        let (managed, gave_up, connected, since_launch) = {
            let sup = lock(&shared.sup);
            (sup.managed, sup.gave_up, sup.connected, sup.since_launch())
        };

        // Step 1: is Bageo there?
        let found: Option<(String, Value)> = match (&configured, &self.found) {
            (Some(base), _) => health(&self.client, base).await.map(|h| (base.clone(), h)),
            (None, Some(base)) => health(&self.client, base).await.map(|h| (base.clone(), h)),
            (None, None) => discover(&self.client, &local::discovery_candidates(local_base, managed)).await,
        };

        let Some((base, health_json)) = found else {
            self.failures += 1;
            if configured.is_none() && self.failures >= REDISCOVER_AFTER {
                self.found = None;
            }
            // An address found by itself and never saved is not shown as Bageo's address.
            let base_for_address = configured
                .clone()
                .or_else(|| self.found.clone().filter(|b| status::is_trusted(b, None, local_base)));
            let address = self.address(base_for_address.as_deref());
            let mut snap = match local::launch_reason(managed, gave_up, connected, since_launch) {
                Some((level, reason)) => Snapshot::blank(level, reason, &self.lang, has_password, &address),
                None => status::after_failure(self.last_good.as_ref(), self.failures, &self.lang, has_password, &address),
            };
            snap.local = managed;
            snap.adb = local::adb_state(local_base.is_some(), false, true, *lock(&shared.adb_job)).to_string();
            return snap;
        };
        self.failures = 0;
        if managed {
            lock(&shared.sup).connected = true;
        }
        if configured.is_none() {
            self.found = Some(base.clone());
        }

        // The password goes only to this computer or to an address the user saved. Bageo
        // answered somewhere else by itself (a name on the network that anyone could claim):
        // ask first, and send nothing but the plain health check until the user says yes.
        if !status::is_trusted(&base, configured.as_deref(), local_base) {
            self.last_good = None;
            return Snapshot::found(&self.lang, has_password, &base);
        }
        // The password itself goes only to this computer or to an address the owner
        // typed (or saved under Settings with it in view), never to one only accepted
        // with "Connect": a name on the network that anyone could claim.
        let typed = configured.as_deref().filter(|_| cfg.address_typed);
        let password = password.filter(|_| status::is_trusted(&base, typed, local_base));
        // Not sent: the window asks for the password (and the address) under Settings.
        let has_password = password.is_some();
        self.legacy_ok = cfg.legacy_ok.clone();

        // Anyone gets only Bageo's version from /health; calls, phones and setup
        // come with the sign-in (or from this computer while Bageo has no password).
        let full_health = health_of(self.get_in(&base, &format!("{base}health"), password.as_deref()).await)
            .filter(status::is_full_health);
        let health_json = full_health.clone().unwrap_or(health_json);

        // Step 3 (before building the snapshot so the address is current).
        if self.refresh_ui_url || round % UI_URL_EVERY == 0 {
            if let Some(h) = full_health {
                // Shown only once it opens on this computer (a name this computer
                // cannot look up, a port that is closed): else the polling address.
                let reported = status::reported_console_url(&h);
                let opens = match status::normalize_address(&reported) {
                    Some(url) => health(&self.client, &url).await.is_some(),
                    None => false,
                };
                let (shown, misses) = status::next_ui_url(&self.ui_url, self.ui_url_misses, &reported, opens);
                self.ui_url = shown;
                self.ui_url_misses = misses;
                // Nothing shown yet but Bageo names an address: look again soon.
                let retry = self.ui_url.is_empty() && !reported.is_empty() && self.ui_url_tries < UI_URL_QUICK_TRIES;
                self.ui_url_tries = if opens { 0 } else if retry { self.ui_url_tries + 1 } else { self.ui_url_tries };
                self.refresh_ui_url = retry;
            }
        }

        // Fetch extra desktop strings on demand when Bageo announces an unbundled notify_language
        // (or when the computer's system locale is an extra language).
        let sys_code = {
            let norm = self.system_locale.trim().replace('_', "-").to_lowercase();
            let first = norm.split(['-', '.', '@']).next().unwrap_or("");
            match first {
                "iw" => "he",
                "in" => "id",
                other => other,
            }
            .to_string()
        };
        let wanted_ext = health_json
            .get("notify_language")
            .and_then(Value::as_str)
            .filter(|c| crate::i18n::is_valid_ext_code(c))
            .map(str::to_string)
            .or_else(|| crate::i18n::is_valid_ext_code(&sys_code).then_some(sys_code));
        if let Some(wanted) = wanted_ext {
            if !crate::i18n::has_extra(&wanted) {
                let url = format!("{base}calls/i18n/desktop/{wanted}.json");
                if let Some((200, Some(body))) = get(&self.client, &url, Cred::Nothing).await {
                    let strings = crate::i18n::parse_desktop_payload(&body);
                    if !strings.is_empty() {
                        crate::i18n::set_extra(&wanted, strings.clone());
                        config::save_i18n_cache(app, &wanted, &strings);
                    }
                }
            }
        }

        // Step 2: phone details.
        let detail = devices_of(self.get_in(&base, &format!("{base}calls/api/devices"), password.as_deref()).await);
        let address = self.address(Some(&base));
        let mut snap = status::build_snapshot(&health_json, &detail, has_password, &address, &self.system_locale);
        self.lang = snap.lang.clone();

        // Android tools on this computer, and whether quitting also stops Bageo.
        let (usb_enabled, adb_found) = status::usb_flags(&detail);
        let adb = {
            let mut job = lock(&shared.adb_job);
            if *job == local::AdbJob::Failed && (!usb_enabled || adb_found) {
                *job = local::AdbJob::Idle;
            }
            local::adb_state(local_base.is_some(), usb_enabled, adb_found, *job)
        };
        status::apply_adb(&mut snap, adb);
        snap.local = managed;
        snap.legacy_ask = self.legacy_ask();
        // The Bageo next to this program has no password yet: this window sets the
        // first one (with the setup code from its data folder), shown once for it.
        snap.can_set_password = snap.reason == status::Reason::SetPassword && first_password_here(&shared, &base);
        if snap.can_set_password {
            if !self.asked_first_password {
                self.asked_first_password = true;
                crate::window::show(app, None);
            }
        } else if local_base.is_some() && !cfg.opened_console && status::is_web_url(&snap.address) {
            // The first time Bageo answers on this computer, show the console once
            // (with the setup code, when its first password is still to be set).
            let _ = app.opener().open_url(console_url(&shared, &snap), None::<&str>);
            let mut saved = lock(&shared.config);
            saved.opened_console = true;
            let _ = config::save(app, &saved);
        }

        // Calls and text messages for desktop notifications.
        let notices = self.collect_notices(&cfg, &base, password.as_deref(), &health_json, &mut snap).await;
        self.last_good = Some(snap.clone());
        for notice in notices {
            toast::show(app, notice, &snap.lang);
        }
        snap
    }
}

/// The Bageo at `base` is the one next to this program (its address on this
/// computer) and its setup code is here: the first password can be set from here.
fn first_password_here(shared: &Shared, base: &str) -> bool {
    shared.local.as_ref().is_some_and(|local| {
        status::is_trusted(base, None, Some(&local.base)) && local.setup_code().is_some()
    })
}

/// Sets the first console password of the Bageo at `base` (on this computer) with
/// its setup code. Err: `code` (wrong setup code), `short`, `failed`.
pub async fn set_first_password(base: &str, password: &str, code: &str) -> Result<(), String> {
    let client = http_client().ok_or_else(|| "failed".to_string())?;
    let body = serde_json::json!({"password": password, "setup_code": code}).to_string();
    let resp = client
        .post(format!("{base}calls/api/initial-password"))
        .header(CONSOLE_HEADER, "1")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| "failed".to_string())?;
    let status = resp.status().as_u16();
    let code_of = resp.json::<Value>().await.ok().and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_string));
    match (status, code_of.as_deref()) {
        (200, _) => Ok(()),
        (_, Some("wrong_setup_code")) => Err("code".to_string()),
        (_, Some("password_too_short")) => Err("short".to_string()),
        _ => Err("failed".to_string()),
    }
}

/// The address to open the console at: the snapshot's, and while Bageo next to
/// this program has no console password yet, the one that sets it with the
/// setup code filled in (read from that Bageo's data folder; only for an
/// address on this computer).
pub fn console_url(shared: &Shared, snap: &Snapshot) -> String {
    if snap.reason == status::Reason::SetPassword {
        if let Some(local) = shared.local.as_ref() {
            if status::is_trusted(&snap.address, None, Some(&local.base)) {
                if let Some(code) = local.setup_code() {
                    return status::setup_url(&snap.address, &code);
                }
            }
        }
    }
    snap.address.clone()
}

/// Stores the snapshot and, when it differs from the current one, tells the window and the tray.
pub fn publish(app: &AppHandle, snap: Snapshot) {
    let shared = app.state::<Shared>();
    let (level_changed, menu_changed) = {
        let mut cur = lock(&shared.snapshot);
        if *cur == snap {
            return;
        }
        let flags = (cur.level != snap.level, cur.lang != snap.lang || cur.local != snap.local);
        *cur = snap.clone();
        flags
    };
    let _ = app.emit_to("main", "snapshot", &snap);
    tray::update(app, &snap, level_changed, menu_changed);
}

/// Changes the current snapshot in place and announces it (used between polling rounds).
pub fn patch(app: &AppHandle, change: impl FnOnce(&mut Snapshot)) {
    let mut snap = lock(&app.state::<Shared>().snapshot).clone();
    change(&mut snap);
    publish(app, snap);
}

pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let stored = tauri::async_runtime::spawn_blocking(config::read_password).await.ok().flatten();
        *lock(&app.state::<Shared>().password) = stored;

        // With Bageo next to this program: start it unless it already runs.
        local::start(&app).await;

        let locale = sys_locale::get_locale().unwrap_or_default();
        let Some(mut poller) = Poller::new(locale) else { return };
        loop {
            let snap = poller.run_round(&app).await;
            publish(&app, snap);
            let shared = app.state::<Shared>();
            let wait = if lock(&shared.sup).launching() { LAUNCH_INTERVAL } else { INTERVAL };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = shared.notify.notified() => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";

    fn moved(to: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    }

    /// A tiny HTTP server on this computer. `reply` gets the request path and returns the
    /// whole response; the head of every request it got is kept, lower-cased.
    fn serve(reply: impl Fn(&str) -> String + Send + 'static) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(head);
                let _ = s.write_all(reply(&path).as_bytes());
            }
        });
        (port, seen)
    }

    fn carried_password(heads: &[String]) -> bool {
        heads.iter().any(|h| h.contains("x-calls-token: pw-123"))
    }

    #[test]
    fn password_does_not_follow_a_redirect_to_another_host() {
        // The saved address answers 302 to a server on another port of this computer.
        let (other, other_seen) = serve(|_| OK.to_string());
        let (saved, saved_seen) = serve(move |_| moved(&format!("http://127.0.0.1:{other}/health")));
        let client = http_client().unwrap();
        let got = tauri::async_runtime::block_on(get(&client, &format!("http://127.0.0.1:{saved}/health"), Cred::Password("pw-123")));
        assert_eq!(got.map(|(code, body)| (code, body.is_some())), Some((302, false)));
        assert!(carried_password(&saved_seen.lock().unwrap()));
        assert!(other_seen.lock().unwrap().is_empty(), "the other host got a request");
    }

    #[test]
    fn redirect_within_the_same_bageo_is_still_followed() {
        let (port, seen) = serve(|path| if path == "/health" { moved("/calls/health") } else { OK.to_string() });
        let client = http_client().unwrap();
        let got = tauri::async_runtime::block_on(get(&client, &format!("http://127.0.0.1:{port}/health"), Cred::Password("pw-123")));
        assert_eq!(got.map(|(code, body)| (code, body.is_some())), Some((200, true)));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|h| h.contains("x-calls-token: pw-123")));
    }

    fn json_reply(status: &str, extra: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// A Bageo with sign-ins: `/calls/api/login` takes `pw-123` for the cookie `key`
    /// (`ended`: the first cookie stops working after one use, like after "Log out everywhere").
    fn bageo_with_sign_in(keys: &'static [&'static str]) -> (u16, Arc<Mutex<Vec<String>>>) {
        let issued = Arc::new(Mutex::new(0usize));
        let used = Arc::new(Mutex::new(Vec::<String>::new()));
        serve_heads(move |head: &str| {
            let path = head.split_whitespace().nth(1).unwrap_or("");
            if path == "/calls/api/login" {
                if !head.contains("x-calls-token: pw-123") || !head.contains("x-bageo-console: 1") {
                    return json_reply("401 Unauthorized", "", "{}");
                }
                let mut n = issued.lock().unwrap();
                let key = keys[(*n).min(keys.len() - 1)];
                *n += 1;
                return json_reply("200 OK", &format!("Set-Cookie: bageo_session={key}; Path=/; HttpOnly; SameSite=Strict\r\n"), "{\"ok\":true}");
            }
            let cookie = keys.iter().find(|k| head.contains(&format!("cookie: bageo_session={k}")));
            match cookie {
                // With a second key, the first one works once only.
                Some(k) if *k == keys[0] && keys.len() > 1 && used.lock().unwrap().contains(&k.to_string()) => {
                    json_reply("401 Unauthorized", "", "{}")
                }
                Some(k) => {
                    used.lock().unwrap().push(k.to_string());
                    json_reply("200 OK", "", "{\"ok\":true,\"phones\":[]}")
                }
                None => json_reply("401 Unauthorized", "", "{}"),
            }
        })
    }

    /// [`serve`], handing `reply` the whole lower-cased head of the request.
    fn serve_heads(reply: impl Fn(&str) -> String + Send + 'static) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                log.lock().unwrap().push(head.clone());
                let _ = s.write_all(reply(&head).as_bytes());
            }
        });
        (port, seen)
    }

    /// The saved password goes to Bageo once, for a sign-in; every request
    /// after that carries only the sign-in cookie.
    #[test]
    fn the_password_is_traded_once_for_a_sign_in() {
        let (port, seen) = bageo_with_sign_in(&["k1"]);
        let base = format!("http://127.0.0.1:{port}/");
        let mut p = Poller::new("en".into()).unwrap();
        for _ in 0..3 {
            let got = tauri::async_runtime::block_on(p.get_in(&base, &format!("{base}calls/api/devices"), Some("pw-123")));
            assert_eq!(got.map(|(c, _)| c), Some(200));
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "{seen:#?}");
        assert!(seen[0].starts_with("post /calls/api/login") && carried_password(&seen[..1]));
        assert!(!carried_password(&seen[1..]), "only the sign-in carries the password");
        assert!(seen[1..].iter().all(|h| h.contains("cookie: bageo_session=k1")));
    }

    /// A sign-in that ended (30 days, "Log out everywhere") is made again once.
    #[test]
    fn an_ended_sign_in_is_made_again() {
        let (port, seen) = bageo_with_sign_in(&["k1", "k2"]);
        let base = format!("http://127.0.0.1:{port}/");
        let mut p = Poller::new("en".into()).unwrap();
        let url = format!("{base}calls/api/devices");
        assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(200));
        assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(200));
        let seen = seen.lock().unwrap();
        let logins = seen.iter().filter(|h| h.starts_with("post /calls/api/login")).count();
        assert_eq!(logins, 2, "{seen:#?}");
        assert!(seen.last().unwrap().contains("cookie: bageo_session=k2"));
    }

    /// A wrong saved password is not tried again on every round.
    #[test]
    fn a_refused_password_waits_before_it_is_tried_again() {
        let (port, seen) = serve_heads(|_| json_reply("401 Unauthorized", "", "{}"));
        let base = format!("http://127.0.0.1:{port}/");
        let mut p = Poller::new("en".into()).unwrap();
        let url = format!("{base}calls/api/devices");
        for _ in 0..5 {
            assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(401));
        }
        let logins = seen.lock().unwrap().iter().filter(|h| h.starts_with("post /calls/api/login")).count();
        assert_eq!(logins, 1);
        p.round += RETRY_REFUSED_AFTER;
        let _ = tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123")));
        let logins = seen.lock().unwrap().iter().filter(|h| h.starts_with("post /calls/api/login")).count();
        assert_eq!(logins, 2);
    }

    /// An older Bageo without sign-ins still gets the password with each request;
    /// a Bageo without a password gets nothing.
    #[test]
    fn older_and_open_bageo_still_work() {
        let (port, seen) = serve_heads(|head| {
            if head.starts_with("post /calls/api/login") {
                json_reply("404 Not Found", "", "{}")
            } else if head.contains("x-calls-token: pw-123") {
                json_reply("200 OK", "", "{\"ok\":true}")
            } else {
                json_reply("401 Unauthorized", "", "{}")
            }
        });
        let base = format!("http://127.0.0.1:{port}/");
        let mut p = Poller::new("en".into()).unwrap();
        let url = format!("{base}calls/api/devices");
        // An older Bageo (or something posing as one): nothing more goes there until the owner says yes.
        for _ in 0..2 {
            assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(401));
        }
        assert_eq!(p.legacy_ask(), base);
        assert!(!carried_password(&seen.lock().unwrap()[1..]), "only the sign-in carried it");
        p.legacy_ok = base.clone();
        p.access = None;
        for _ in 0..2 {
            assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(200));
        }
        assert_eq!(p.legacy_ask(), "");
        assert_eq!(seen.lock().unwrap().iter().filter(|h| h.starts_with("post /calls/api/login")).count(), 2);

        let (port, seen) = serve_heads(|head| {
            if head.starts_with("post /calls/api/login") {
                json_reply("200 OK", "", "{\"ok\":true,\"password_set\":false}")
            } else {
                json_reply("200 OK", "", "{\"ok\":true}")
            }
        });
        let base = format!("http://127.0.0.1:{port}/");
        let mut p = Poller::new("en".into()).unwrap();
        let url = format!("{base}calls/api/devices");
        for _ in 0..2 {
            assert_eq!(tauri::async_runtime::block_on(p.get_in(&base, &url, Some("pw-123"))).map(|g| g.0), Some(200));
        }
        assert_eq!(seen.lock().unwrap().iter().filter(|h| h.starts_with("post /calls/api/login")).count(), 1);
        assert!(!carried_password(&seen.lock().unwrap()[1..]));
        // Without a saved password nothing is traded at all.
        let mut p = Poller::new("en".into()).unwrap();
        let before = seen.lock().unwrap().len();
        let _ = tauri::async_runtime::block_on(p.get_in(&base, &url, None));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), before + 1);
        assert!(!seen[before].starts_with("post ") && !carried_password(&seen[before..]));
    }

    #[test]
    fn the_sign_in_cookie_is_read_from_its_answer() {
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "pca_lang=ja; Path=/".parse().unwrap());
        h.append(reqwest::header::SET_COOKIE, "bageo_session=abc123; Path=/; HttpOnly; SameSite=Strict".parse().unwrap());
        assert_eq!(session_cookie(&h).as_deref(), Some("bageo_session=abc123"));
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "bageo_session=; Max-Age=0".parse().unwrap());
        assert_eq!(session_cookie(&h), None);
        // Over TLS Bageo sets the __Host- one.
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "__Host-bageo_session=tls1; Path=/; Secure; HttpOnly".parse().unwrap());
        assert_eq!(session_cookie(&h).as_deref(), Some("__Host-bageo_session=tls1"));
    }

    #[test]
    fn redirect_stays_only_on_the_same_host_and_port() {
        let u = |s: &str| reqwest::Url::parse(s).unwrap();
        assert!(redirect_stays(&u("http://bageo.local/health"), &u("https://Bageo.local/health")));
        assert!(redirect_stays(&u("http://192.168.1.20:8787/a"), &u("http://192.168.1.20:8787/b")));
        assert!(!redirect_stays(&u("http://192.168.1.20:8787/a"), &u("http://192.168.1.21:8787/a")));
        assert!(!redirect_stays(&u("http://192.168.1.20:8787/a"), &u("http://192.168.1.20:8788/a")));
        assert!(!redirect_stays(&u("https://bageo.example/a"), &u("http://bageo.example/a")));
        assert!(!redirect_stays(&u("http://bageo.local/a"), &u("http://bageo.local.example/a")));
    }
}
