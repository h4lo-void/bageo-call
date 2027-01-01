//! Event replay for [`run_session`]: a fake Live server on 127.0.0.1 answers
//! from a fixed script, keeps every message the session sends, and the tests
//! lock what goes out, in what order, how the session ends and whether it asks
//! for the hangup. No key, no network. The expected values are what `main`
//! does today.
//!
//! The clock is the real one while the fake server talks: each script waits
//! for the session's messages before it answers. A test whose script is over
//! and that waits for one of the session's long timers (tens of seconds) then
//! pauses tokio's clock ([`fast_clock`]), which jumps to the next timer.

mod together;
mod only_money;
mod told_right;
mod unagreed;
mod unasked;
mod call_side;
mod call_side_day;

use super::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex as StdMutex;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// Where [`ws_url`] connects in tests; `None` = the real endpoint.
pub(super) static TEST_WS_BASE: StdMutex<Option<String>> = StdMutex::new(None);

/// Fake [`crate::stall_review::Review`] answers injected by replay tests so
/// model-reviewed paths (such as `Scenario::ScheduleInvite`) run without a key.
static TEST_REVIEWS: StdMutex<Vec<(crate::stall_review::Purpose, crate::stall_review::Review)>> = StdMutex::new(Vec::new());

/// Pops the first injected review matching `purpose`, if any.
pub(super) fn take_review(purpose: crate::stall_review::Purpose) -> Option<crate::stall_review::Review> {
    let mut g = TEST_REVIEWS.lock().ok()?;
    let pos = g.iter().position(|(p, _)| *p == purpose)?;
    Some(g.remove(pos).1)
}

/// Clears injected reviews on drop so a panicking test cannot leak them.
struct ReviewsGuard;

impl ReviewsGuard {
    fn set(plan: Vec<(crate::stall_review::Purpose, crate::stall_review::Review)>) -> Self {
        *TEST_REVIEWS.lock().unwrap() = plan;
        ReviewsGuard
    }
}

impl Drop for ReviewsGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = TEST_REVIEWS.lock() {
            g.clear();
        }
    }
}

/// Reply-latency lines the live loop measured, for a replay that checks pairing.
/// Cleared by the test that reads it. One replay at a time.
pub(super) static MEASURED: StdMutex<Vec<(u64, &'static str, u64)>> = StdMutex::new(Vec::new());

/// The live loop notes one measured reply. No-op for the numbers; tests read [`MEASURED`].
pub(super) fn note_measured(reply_ms: u64, end: &'static str, wait_ms: u64) {
    if let Ok(mut v) = MEASURED.lock() {
        v.push((reply_ms, end, wait_ms));
    }
}

fn take_measured() -> Vec<(u64, &'static str, u64)> {
    MEASURED.lock().unwrap().drain(..).collect()
}

/// What the owner typed on a replay's call, standing in for
/// [`crate::live_feed`] (its hub lives on the phone only): `(serial, nid,
/// text)`, the first one next. One replay at a time.
static OWNER_NOTES: StdMutex<Vec<(String, String, String)>> = StdMutex::new(Vec::new());
/// The `nid`s passed on to the AI, in order.
static OWNER_NOTES_SENT: StdMutex<Vec<String>> = StdMutex::new(Vec::new());

/// The note to pass on next on `serial`'s call, if a replay typed one.
pub(super) fn owner_note_next(serial: &str) -> Option<(String, String)> {
    let g = OWNER_NOTES.lock().ok()?;
    g.iter().find(|(s, _, _)| s == serial).map(|(_, nid, text)| (nid.clone(), text.clone()))
}

/// Note `nid` reached the AI.
pub(super) fn owner_note_sent(serial: &str, nid: &str) {
    let Ok(mut g) = OWNER_NOTES.lock() else { return };
    if let Some(i) = g.iter().position(|(s, n, _)| s == serial && n == nid) {
        g.remove(i);
        OWNER_NOTES_SENT.lock().unwrap().push(nid.to_string());
    }
}

/// The notes still waiting on `serial`'s call are dropped.
pub(super) fn owner_notes_drop(serial: &str) {
    if let Ok(mut g) = OWNER_NOTES.lock() {
        g.retain(|(s, _, _)| s != serial);
    }
}

/// The owner types `text` on the replay's call.
fn owner_types(nid: &str, text: &str) {
    OWNER_NOTES.lock().unwrap().push(("replay-serial".into(), nid.into(), text.into()));
}

fn owner_notes_passed_on() -> Vec<String> {
    OWNER_NOTES_SENT.lock().unwrap().clone()
}

fn clear_owner_notes() {
    if let Ok(mut g) = OWNER_NOTES.lock() {
        g.clear();
    }
    if let Ok(mut g) = OWNER_NOTES_SENT.lock() {
        g.clear();
    }
}

type SendPlan = Vec<(&'static str, u32)>;
type SendLog = Vec<(String, bool)>;

thread_local! {
    /// Sends to fail, by label, and every label tried with whether it was let
    /// through. Per thread: a replay's session runs on its test's thread.
    static SENDS: RefCell<(SendPlan, SendLog)> = const { RefCell::new((Vec::new(), Vec::new())) };
    /// Which stream end the session took: `"error"` or `"eof"`. Empty until one.
    static WS_END: Cell<&'static str> = const { Cell::new("") };
}

/// The live read loop notes which end it took, so a replay can tell a socket
/// error from a stream end. Same outcome either way; the note is the difference.
pub(super) fn note_ws_end(kind: &'static str) {
    WS_END.with(|c| c.set(kind));
}

fn ws_end() -> &'static str {
    WS_END.with(|c| c.get())
}

fn clear_ws_end() {
    WS_END.with(|c| c.set(""));
}

/// [`send_text_before_deadline`] asks before each send: true = fail this one.
pub(super) fn send_fails(label: &str) -> bool {
    SENDS.with(|s| {
        let mut s = s.borrow_mut();
        let fail = match s.0.iter_mut().find(|(l, n)| *l == label && *n > 0) {
            Some((_, n)) => {
                *n -= 1;
                true
            }
            None => false,
        };
        s.1.push((label.to_string(), !fail));
        fail
    })
}

fn fail_sends(plan: &[(&'static str, u32)]) {
    SENDS.with(|s| *s.borrow_mut() = (plan.to_vec(), Vec::new()));
}

/// The labels tried that contain `part`, `!` before the ones failed.
fn sends_tried(part: &str) -> Vec<String> {
    SENDS.with(|s| {
        s.borrow().1.iter().filter(|(l, _)| l.contains(part)).map(|(l, ok)| if *ok { l.clone() } else { format!("!{l}") }).collect()
    })
}

/// From here on the clock only moves when every task waits, straight to the
/// next timer. Only once the fake server has nothing more to say.
fn fast_clock() {
    tokio::time::pause();
}

/// A function answer waits here until [`release_tools`]. One replay at a time.
/// The task that answers a tool is not the session's thread, so this is not
/// thread-local.
static HOLD_TOOLS: AtomicBool = AtomicBool::new(false);
static TOOL_RELEASE: Notify = Notify::const_new();

/// [`run_session`] awaits this after a function has its answer, before the
/// session is told. No-op unless a test is holding tools open.
pub(super) async fn hold_tool_answer() {
    let wait = TOOL_RELEASE.notified();
    if !HOLD_TOOLS.load(Ordering::Acquire) {
        return;
    }
    wait.await;
}

/// How long the check of an offer takes in a test, in milliseconds.
static CHECK_TAKES: AtomicU64 = AtomicU64::new(0);

/// [`run_session`] awaits this after it has looked at an offer. No-op unless a test makes it slow.
pub(super) async fn check_takes() {
    let ms = CHECK_TAKES.load(Ordering::Acquire);
    if ms > 0 {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

fn hold_tools() {
    HOLD_TOOLS.store(true, Ordering::Release);
}

fn release_tools() {
    HOLD_TOOLS.store(false, Ordering::Release);
    TOOL_RELEASE.notify_waiters();
}

/// `GEMINI_TEST_ROTATE_AFTER_SECS` for this test, cleared on drop.
struct RotateAfter(u64);

impl RotateAfter {
    fn secs(n: u64) -> Self {
        std::env::set_var("GEMINI_TEST_ROTATE_AFTER_SECS", n.to_string());
        RotateAfter(n)
    }
}

impl Drop for RotateAfter {
    fn drop(&mut self) {
        std::env::remove_var("GEMINI_TEST_ROTATE_AFTER_SECS");
        let _ = self.0;
    }
}

/// One replay at a time: [`TEST_WS_BASE`] and the refused-declaration flags
/// are process-wide.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const SYS: &str = "REPLAY-SYS";
/// Long: the first replay of a process loads everything, on a machine that may be busy.
const WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
struct Got {
    conn: usize,
    kind: String,
    v: Value,
}

enum Step {
    Send(Value),
    /// Wait until this connection has received `n` messages of this kind.
    Await(&'static str, usize),
    /// Wait until a note with these words has come in.
    AwaitText(&'static str),
    AwaitSignal(tokio::sync::oneshot::Receiver<()>),
    /// A pong confirms that the preceding websocket messages were processed.
    Sync(tokio::sync::oneshot::Sender<()>),
    Pause(u64),
    /// A close frame.
    Close,
    /// The socket goes away without a close frame.
    Drop,
    /// TCP reset: the client's read is a websocket error, not a clean end.
    Reset,
}

/// How a connection of [`LiveServer`] goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// "You exceeded your current quota", then the close.
    Quota,
    /// A close frame before the setup is through.
    Closed,
    /// The socket goes away.
    Dropped,
    /// A websocket error.
    Broken,
    /// Setup is through, then nothing until the end of the call.
    Up,
}

/// A fake Live server for the call-flow tests of the crate root. One at a time.
pub(crate) struct LiveServer {
    fake: Fake,
    _one: tokio::sync::MutexGuard<'static, ()>,
}

impl LiveServer {
    pub(crate) async fn start(lines: &[Line]) -> Self {
        let one = ONE_AT_A_TIME.lock().await;
        reset_refused_flags();
        let scripts = lines
            .iter()
            .map(|l| {
                let mut s = vec![Step::Await("setup", 1)];
                s.extend(match l {
                    Line::Quota => vec![Step::Send(server_error(429, "RESOURCE_EXHAUSTED", "You exceeded your current quota.")), Step::Close],
                    Line::Closed => vec![Step::Close],
                    Line::Dropped => vec![Step::Drop],
                    Line::Broken => vec![Step::Reset],
                    Line::Up => vec![Step::Send(setup_complete()), Step::Pause(60_000)],
                });
                s
            })
            .collect();
        LiveServer { fake: Fake::start(scripts).await, _one: one }
    }

    pub(crate) fn connections(&self) -> u64 {
        self.fake.connections()
    }

    /// The setup message of connection `conn`.
    pub(crate) fn setup(&self, conn: usize) -> Option<Value> {
        self.fake.of(conn, "setup").into_iter().next()
    }

    /// What asked the model to speak on connection `conn`.
    pub(crate) fn asked_to_speak(&self, conn: usize) -> usize {
        self.fake.count(conn, "clientContent")
    }
}

fn kind_of(v: &Value) -> String {
    let Some(o) = v.as_object() else {
        return "?".into();
    };
    let top = o.keys().next().cloned().unwrap_or_default();
    if top == "realtimeInput" {
        if let Some(k) = o["realtimeInput"].as_object().and_then(|r| r.keys().next()) {
            return format!("realtimeInput.{k}");
        }
    }
    top
}

fn count(got: &StdMutex<Vec<Got>>, conn: usize, kind: &str) -> usize {
    got.lock().unwrap().iter().filter(|g| g.conn == conn && g.kind == kind).count()
}

async fn wait_until(mut ok: impl FnMut() -> bool) -> bool {
    let t0 = tokio::time::Instant::now();
    while t0.elapsed() < WAIT {
        if ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    ok()
}

struct Fake {
    got: Arc<StdMutex<Vec<Got>>>,
    accepted: Arc<AtomicU64>,
    accepted_at: Arc<StdMutex<Vec<tokio::time::Instant>>>,
    /// Server messages actually written, so a test can wait until a goAway left.
    sent: Arc<AtomicU64>,
    conns: Arc<StdMutex<Vec<JoinHandle<()>>>>,
    /// The key each connection came with (`?key=`), in order.
    keys: Arc<StdMutex<Vec<String>>>,
    server: JoinHandle<()>,
}

impl Fake {
    /// One script per connection, in the order the session connects.
    async fn start(scripts: Vec<Vec<Step>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        *TEST_WS_BASE.lock().unwrap() = Some(format!("ws://127.0.0.1:{port}/live"));
        let got: Arc<StdMutex<Vec<Got>>> = Arc::default();
        let accepted = Arc::new(AtomicU64::new(0));
        let accepted_at: Arc<StdMutex<Vec<tokio::time::Instant>>> = Arc::default();
        let sent = Arc::new(AtomicU64::new(0));
        let conns: Arc<StdMutex<Vec<JoinHandle<()>>>> = Arc::default();
        let keys: Arc<StdMutex<Vec<String>>> = Arc::default();
        let keys_c = keys.clone();
        let (g, a, at, sent_c, cs) = (got.clone(), accepted.clone(), accepted_at.clone(), sent.clone(), conns.clone());
        let server = tokio::spawn(async move {
            let total = scripts.len();
            let mut listener = Some(listener);
            for (conn, script) in scripts.into_iter().enumerate() {
                let Some(l) = listener.take() else { return };
                let Ok((sock, _)) = l.accept().await else { return };
                // No script left: a later connection is refused, not left hanging.
                if conn + 1 < total {
                    listener = Some(l);
                }
                let std_sock = match sock.into_std() {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let mut raw = std_sock.try_clone().ok();
                if std_sock.set_nonblocking(true).is_err() {
                    return;
                }
                let Ok(sock) = tokio::net::TcpStream::from_std(std_sock) else { return };
                let keys_c = keys_c.clone();
                let note_key = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                                     resp: tokio_tungstenite::tungstenite::handshake::server::Response|
                      -> Result<
                    tokio_tungstenite::tungstenite::handshake::server::Response,
                    tokio_tungstenite::tungstenite::handshake::server::ErrorResponse,
                > {
                    let key = req.uri().query().unwrap_or("").split('&').find_map(|p| p.strip_prefix("key=")).unwrap_or("");
                    keys_c.lock().unwrap().push(key.to_string());
                    Ok(resp)
                };
                let Ok(ws) = tokio_tungstenite::accept_hdr_async(sock, note_key).await else { return };
                at.lock().unwrap().push(tokio::time::Instant::now());
                a.fetch_add(1, Ordering::Relaxed);
                let g = g.clone();
                let sent_c = sent_c.clone();
                // Each connection on its own: the session opens the next one (a
                // rotation) while the last is still up.
                cs.lock().unwrap().push(tokio::spawn(async move {
                    let (mut tx, mut rx) = ws.split();
                    let g2 = g.clone();
                    let reader = tokio::spawn(async move {
                        while let Some(Ok(m)) = rx.next().await {
                            let text = match m {
                                WsMessage::Text(t) => t.to_string(),
                                WsMessage::Binary(b) => String::from_utf8_lossy(&b).into_owned(),
                                WsMessage::Pong(_) => {
                                    g2.lock().unwrap().push(Got { conn, kind: "pong".into(), v: Value::Null });
                                    continue;
                                }
                                WsMessage::Close(_) => break,
                                _ => continue,
                            };
                            let v: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
                            g2.lock().unwrap().push(Got { conn, kind: kind_of(&v), v });
                        }
                    });
                    let mut dropped = false;
                    for step in script {
                        match step {
                            Step::Send(v) => {
                                if tx.send(WsMessage::Text(v.to_string().into())).await.is_ok() {
                                    sent_c.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            Step::Await(kind, n) => {
                                wait_until(|| count(&g, conn, kind) >= n).await;
                            }
                            Step::AwaitText(words) => {
                                wait_until(|| g.lock().unwrap().iter().any(|m| m.conn == conn && m.kind == "clientContent" && cc_text(&m.v).contains(words))).await;
                            }
                            Step::AwaitSignal(signal) => {
                                let _ = signal.await;
                            }
                            Step::Sync(done) => {
                                let n = count(&g, conn, "pong");
                                if tx.send(WsMessage::Ping(Vec::new().into())).await.is_ok()
                                    && wait_until(|| count(&g, conn, "pong") > n).await
                                {
                                    let _ = done.send(());
                                }
                            }
                            Step::Pause(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
                            Step::Close => {
                                let _ = tx.send(WsMessage::Close(None)).await;
                            }
                            Step::Drop => {
                                dropped = true;
                                break;
                            }
                            Step::Reset => {
                                // A reserved opcode, so the client's read is a protocol
                                // error rather than a clean end of the stream.
                                if let Some(raw) = raw.as_mut() {
                                    let _ = std::io::Write::write_all(raw, &[0x83, 0x01, 0x00]);
                                    let _ = raw.shutdown(std::net::Shutdown::Both);
                                }
                                drop(raw);
                                dropped = true;
                                break;
                            }
                        }
                    }
                    if dropped {
                        reader.abort();
                        let _ = reader.await;
                        drop(tx);
                    } else {
                        let _ = reader.await;
                    }
                }));
            }
        });
        Fake { got, accepted, accepted_at, sent, conns, keys, server }
    }

    /// The key each connection came with, in order.
    fn keys(&self) -> Vec<String> {
        self.keys.lock().unwrap().clone()
    }

    fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    fn kinds(&self, conn: usize) -> Vec<String> {
        self.got().into_iter().filter(|g| g.conn == conn).map(|g| g.kind).collect()
    }

    fn of(&self, conn: usize, kind: &str) -> Vec<Value> {
        self.got().into_iter().filter(|g| g.conn == conn && g.kind == kind).map(|g| g.v).collect()
    }

    fn count(&self, conn: usize, kind: &str) -> usize {
        count(&self.got, conn, kind)
    }

    fn connections(&self) -> u64 {
        self.accepted.load(Ordering::Relaxed)
    }

    fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Time between the first connection and connection `n`.
    fn connected_after(&self, n: usize) -> Duration {
        let at = self.accepted_at.lock().unwrap();
        at[n].saturating_duration_since(at[0])
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.server.abort();
        for c in self.conns.lock().unwrap().iter() {
            c.abort();
        }
        *TEST_WS_BASE.lock().unwrap() = None;
        fail_sends(&[]);
        clear_ws_end();
        release_tools();
        clear_owner_notes();
        if let Ok(mut v) = MEASURED.lock() {
            v.clear();
        }
    }
}

// ------------------------------------------------------------ server lines

fn setup_complete() -> Value {
    json!({ "setupComplete": {} })
}

/// `ms` of a 440 Hz tone at 24 kHz, as the model's audio comes.
fn model_audio(ms: u32) -> Value {
    let n = 24 * ms as usize;
    let mut pcm = Vec::with_capacity(n * 2);
    for i in 0..n {
        let s = ((i as f32 * 440.0 * std::f32::consts::TAU / 24_000.0).sin() * 3000.0) as i16;
        pcm.extend_from_slice(&s.to_le_bytes());
    }
    json!({ "serverContent": { "modelTurn": { "parts": [
        { "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": B64.encode(&pcm) } }
    ] } } })
}

fn out_text(t: &str) -> Value {
    json!({ "serverContent": { "outputTranscription": { "text": t } } })
}

fn turn_complete() -> Value {
    json!({ "serverContent": { "turnComplete": true } })
}

fn tool_call(id: &str, name: &str, args: Value) -> Value {
    json!({ "toolCall": { "functionCalls": [{ "id": id, "name": name, "args": args }] } })
}

fn tool_cancel(id: &str) -> Value {
    json!({ "toolCallCancellation": { "ids": [id] } })
}

fn ask_owner(id: &str, question: &str) -> Value {
    tool_call(id, crate::errands::ASK_OWNER, json!({ "question": question, "options": ["yes", "no"] }))
}

fn server_error(code: u16, status: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "status": status, "message": message } })
}

// ------------------------------------------------------------ the session

struct Opts {
    persona: bool,
    /// false = ConnectAtAnswer warm hold until the test opens the audio.
    audio_open: bool,
    callback: bool,
    /// The audio opened this long ago (the first-delivery window starts there).
    opened_ago: Option<Duration>,
    appointments: Option<crate::appointments::ApptSession>,
    errand: Option<Arc<crate::errands::CallHooks>>,
    stall: Option<StallCfg>,
    /// Bytes left queued on the play head, so a pause-triggered switch cannot
    /// fire until a test drops them. The session's own player never drains it.
    hold_queue: bool,
    /// The call's transcript, when a test wants rotation history.
    transcript: Option<Arc<StdMutex<String>>>,
    /// Gemini decides when the caller stopped. Default false: local activityEnd.
    server_vad: bool,
    /// The call's languages. Default: the setting's language, no extra base.
    lang_plan: CallLangPlan,
    /// System prompt. Default [`SYS`]. A language test puts the follow-note in it.
    system: Option<String>,
    /// The keys, main first. Default: one key.
    keys: Option<Vec<String>>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            keys: None,
            persona: false,
            audio_open: true,
            callback: false,
            opened_ago: None,
            appointments: None,
            errand: None,
            stall: None,
            hold_queue: false,
            transcript: None,
            server_vad: false,
            lang_plan: CallLangPlan::default(),
            system: None,
        }
    }
}

struct Call {
    cancel: Arc<AtomicBool>,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: Arc<StdMutex<Option<tokio::time::Instant>>>,
    setup_ready: Arc<AtomicBool>,
    force_hangup: Arc<AtomicBool>,
    downlink: Arc<AtomicU64>,
    /// The phone's play head. Empty unless a test sets a speech tail, so a
    /// path that waits for playout waits 0 here unless the test asks it to.
    play_head: Arc<DownlinkPlayHead>,
    uplink: Option<mpsc::UnboundedSender<Vec<u8>>>,
    task: JoinHandle<Result<SessionEndReason>>,
}

impl Call {
    fn start(o: Opts) -> Self {
        let (up_tx, up_rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let audio_open = Arc::new(AtomicBool::new(o.audio_open));
        let audio_opened_at = Arc::new(StdMutex::new(o.opened_ago.map(|d| tokio::time::Instant::now() - d)));
        let setup_ready = Arc::new(AtomicBool::new(false));
        let force_hangup = Arc::new(AtomicBool::new(false));
        let delivered = Arc::new(AtomicU64::new(0));
        let downlink = Arc::new(AtomicU64::new(0));
        let play_head = DownlinkPlayHead::new();
        if o.hold_queue {
            // Above one frame, so `drained_for` stays false and a rotation waits
            // for its deadline instead of the first quiet moment.
            play_head.enqueue(64_000);
        }
        let task = {
            let (cancel, audio_open, audio_opened_at, setup_ready, force_hangup) =
                (cancel.clone(), audio_open.clone(), audio_opened_at.clone(), setup_ready.clone(), force_hangup.clone());
            let (delivered_cb, downlink_cb) = (delivered.clone(), downlink.clone());
            let play_head = play_head.clone();
            let system = o.system.clone().unwrap_or_else(|| SYS.to_string());
            let lang_plan = o.lang_plan.clone();
            let keys = o.keys.clone().unwrap_or_else(|| vec!["replay-key".to_string()]);
            tokio::spawn(async move {
                run_session(
                    &keys,
                    "",
                    &system,
                    16_000,
                    up_rx,
                    // The media side: every byte handed over counts as delivered.
                    move |pcm: Vec<u8>| {
                        delivered_cb.fetch_add(pcm.len() as u64, Ordering::Relaxed);
                        downlink_cb.fetch_add(pcm.len() as u64, Ordering::Relaxed);
                    },
                    cancel,
                    "replay-serial",
                    o.transcript,
                    audio_open,
                    audio_opened_at,
                    setup_ready,
                    "",
                    200,
                    Some(force_hangup),
                    delivered,
                    play_head,
                    o.persona,
                    300,
                    o.stall,
                    o.server_vad,
                    Arc::new(AtomicBool::new(false)),
                    "",
                    Box::new(|| false),
                    o.appointments,
                    lang_plan,
                    o.callback,
                    o.errand,
                    0,
                    Arc::new(crate::TrtcTalkMetrics::default()),
                )
                .await
            })
        };
        Call { cancel, audio_open, audio_opened_at, setup_ready, force_hangup, downlink, play_head, uplink: Some(up_tx), task }
    }

    fn open_audio(&self) {
        *self.audio_opened_at.lock().unwrap() = Some(tokio::time::Instant::now());
        self.audio_open.store(true, Ordering::Relaxed);
    }

    async fn end(self) -> (Result<SessionEndReason>, bool) {
        self.end_within(Duration::from_secs(30)).await
    }

    async fn end_within(self, limit: Duration) -> (Result<SessionEndReason>, bool) {
        let force = self.force_hangup.clone();
        let _keep_uplink = self.uplink;
        let r = tokio::time::timeout(limit, self.task)
            .await
            .expect("the session ends")
            .expect("the session task does not panic");
        (r, force.load(Ordering::Relaxed))
    }

    /// The caller's audio, as the phone sends it.
    fn say(&self, frames: Vec<Vec<u8>>) {
        let up = self.uplink.as_ref().expect("uplink");
        for f in frames {
            let _ = up.send(f);
        }
    }

    async fn hang_up(self) -> (Result<SessionEndReason>, bool) {
        self.cancel.store(true, Ordering::Relaxed);
        self.end().await
    }
}

fn reason(r: &Result<SessionEndReason>) -> String {
    match r {
        Ok(r) => r.as_str().to_string(),
        Err(e) => format!("Err: {e:#}"),
    }
}

fn kinds(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn sent_prompt(setup: &Value) -> String {
    setup.pointer("/setup/systemInstruction/parts/0/text").and_then(Value::as_str).unwrap_or("").to_string()
}

/// The declared functions in order, each with its `behavior` when it has one.
/// None declared: empty. Declared: exactly one tool group — the same names in
/// the same order split across groups used to match a flattened list.
fn declared(setup: &Value) -> Vec<String> {
    let Some(tools) = setup.pointer("/setup/tools").and_then(Value::as_array) else {
        return Vec::new();
    };
    assert_eq!(tools.len(), 1, "one tool group, not one group per function: {setup}");
    tools[0]
        .get("functionDeclarations")
        .and_then(Value::as_array)
        .expect("functionDeclarations")
        .iter()
        .map(|f| {
            let name = f.get("name").and_then(Value::as_str).unwrap_or("?");
            match f.get("behavior").and_then(Value::as_str) {
                Some(b) => format!("{name}:{b}"),
                None => name.to_string(),
            }
        })
        .collect()
}

/// `ask_owner` as one declaration: name, the question it requires, and the
/// option list. Not compared with the generator that builds the setup.
fn assert_ask_owner(setup: &Value) {
    let tools = setup.pointer("/setup/tools").and_then(Value::as_array).expect("tools");
    assert_eq!(tools.len(), 1, "{setup}");
    let decls = tools[0].get("functionDeclarations").and_then(Value::as_array).expect("functionDeclarations");
    assert_eq!(decls.len(), 2, "{decls:?}");
    assert_eq!(decls[1]["name"], crate::errands::CHECK_PROPOSAL);
    let f = &decls[0];
    assert_eq!(f["name"], "ask_owner", "{f}");
    assert_eq!(f["parameters"]["type"], "OBJECT", "{f}");
    assert_eq!(f["parameters"]["required"], json!(["question"]), "{f}");
    assert_eq!(f["parameters"]["properties"]["question"]["type"], "STRING", "{f}");
    assert_eq!(f["parameters"]["properties"]["options"]["type"], "ARRAY", "{f}");
    assert_eq!(f["parameters"]["properties"]["options"]["items"]["type"], "STRING", "{f}");
    if live_family(DEFAULT_MODEL).explicit_blocking() {
        assert_eq!(f["behavior"], "BLOCKING", "{f}");
    } else {
        assert!(f.get("behavior").is_none(), "{f}");
    }
}

/// An opening: one finished user turn of one text part (its wording is picked
/// per call, so not compared).
fn assert_opening_turn(cc: &Value) {
    let c = &cc["clientContent"];
    assert_eq!(c["turnComplete"], true, "{cc}");
    let turns = c["turns"].as_array().expect("turns");
    assert_eq!(turns.len(), 1, "{cc}");
    assert_eq!(turns[0]["role"], "user", "{cc}");
    let parts = turns[0]["parts"].as_array().expect("parts");
    assert_eq!(parts.len(), 1, "{cc}");
    assert!(!parts[0]["text"].as_str().unwrap_or("").is_empty(), "{cc}");
}

fn reset_refused_flags() {
    for f in NON_BLOCKING_REFUSED.iter().chain(END_CALL_REFUSED.iter()) {
        f.store(false, Ordering::Relaxed);
    }
}

/// Kinds with repeats folded: `realtimeInput.audio x38`.
fn runs(kinds: &[String]) -> Vec<String> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for k in kinds {
        match out.last_mut() {
            Some((last, n)) if last == k => *n += 1,
            _ => out.push((k.clone(), 1)),
        }
    }
    out.into_iter().map(|(k, n)| if n == 1 { k } else { format!("{k} x{n}") }).collect()
}

fn report(name: &str, fake: &Fake, r: &Result<SessionEndReason>, force: bool) {
    eprintln!(
        "REPLAY {name} conns={} kinds={:?} end={} force_hangup={force}",
        fake.connections(),
        (0..fake.connections() as usize).map(|c| runs(&fake.kinds(c))).collect::<Vec<_>>(),
        reason(r)
    );
}

// ------------------------------------------------------------ E01–E04 openings

/// E01: warm hold — the opening goes once setupComplete is in (`KICK_SEND_TIMEOUT`),
/// its audio is held and played at pickup, and no second opening follows.
#[tokio::test]
async fn replay_e01_warm_opening_is_sent_once_while_it_rings() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(call.downlink.load(Ordering::Relaxed), 0, "nothing plays while it rings");
    assert!(call.setup_ready.load(Ordering::Relaxed));
    call.open_audio();
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the held opening plays at pickup");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (r, force) = call.hang_up().await;
    report("e01", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    let setup = &fake.of(0, "setup")[0];
    let prompt = sent_prompt(setup);
    assert!(prompt.starts_with(SYS), "the system prompt goes out as given: {prompt:?}");
    assert_opening_turn(&fake.of(0, "clientContent")[0]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E02: a warm opening answered with words only is asked for again before pickup,
/// up to `WARM_TEXT_ONLY_REKICKS`; one more and the opening is asked for at pickup.
#[tokio::test]
async fn replay_e02_text_only_warm_opening_is_asked_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut script = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    for n in 1..=(WARM_TEXT_ONLY_REKICKS as usize + 1) {
        script.push(Step::Await("clientContent", n));
        script.push(Step::Send(out_text("Hello?")));
        script.push(Step::Send(turn_complete()));
    }
    script.push(Step::Await("clientContent", WARM_TEXT_ONLY_REKICKS as usize + 2));
    script.push(Step::Send(model_audio(400)));
    script.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    let warm = WARM_TEXT_ONLY_REKICKS as usize + 1;
    assert!(wait_until(|| fake.count(0, "clientContent") == warm).await);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(fake.count(0, "clientContent"), warm, "no more re-kicks while it rings");
    call.open_audio();
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let (r, force) = call.hang_up().await;
    report("e02", &fake, &r, force);
    let ccs = fake.of(0, "clientContent");
    assert_eq!(ccs.len(), warm + 1, "the opening is asked for once more at pickup");
    assert!(ccs.iter().all(|c| c == &ccs[0]), "every re-kick is the same opening");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E03 (and E07 late): setupComplete after the setup wait (`SETUP_TIMEOUT`) while it
/// rings: setup_ready stays false until it comes, and the opening goes on its arrival.
#[tokio::test]
async fn replay_e03_late_setup_complete_kicks_on_arrival() {
    let _one = ONE_AT_A_TIME.lock().await;
    let late = SETUP_TIMEOUT.as_millis() as u64 + 700;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Pause(late),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
    ]])
    .await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "setup") == 1).await);
    tokio::time::sleep(SETUP_TIMEOUT + Duration::from_millis(300)).await;
    assert!(!call.setup_ready.load(Ordering::Relaxed), "no setupComplete yet");
    assert_eq!(fake.count(0, "clientContent"), 0, "no opening before setupComplete");
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    assert!(call.setup_ready.load(Ordering::Relaxed));
    let (r, force) = call.hang_up().await;
    report("e03", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E04: cold path — the opening goes after setup, within the first-delivery window.
#[tokio::test]
async fn replay_e04_cold_opening_is_sent_after_setup() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    assert!(call.setup_ready.load(Ordering::Relaxed));
    let (r, force) = call.hang_up().await;
    report("e04", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    let setup = &fake.of(0, "setup")[0];
    let prompt = sent_prompt(setup);
    assert!(prompt.starts_with(SYS), "the system prompt goes out as given: {prompt:?}");
    assert_opening_turn(&fake.of(0, "clientContent")[0]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E04: a call-back says nothing first — no opening goes out.
#[tokio::test]
async fn replay_e04_call_back_sends_no_opening() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { callback: true, ..Opts::default() });
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let (r, force) = call.hang_up().await;
    report("e04_callback", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E04: the first-delivery window is already over when the opening is due: the
/// send fails and `run_session` returns the error (`?`).
#[tokio::test]
async fn replay_e04_opening_past_its_window_fails_the_session() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { opened_ago: Some(FIRST_DELIVERY_TIMEOUT + Duration::from_secs(1)), ..Opts::default() });
    let (r, force) = call.end().await;
    report("e04_past", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.contains("gemini post-unmute greets kick send absolute deadline elapsed before send"), "{e}");
    assert!(!force);
}

// ------------------------------------------------------------ E05–E06 re-kicks

/// E05: no audio after the opening: asked once more at `FIRST_DELIVERY_RETRY_AFTER`,
/// then the session fails at `FIRST_DELIVERY_TIMEOUT`.
#[tokio::test]
async fn replay_e05_no_first_audio_kicks_once_more_then_fails() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let t0 = tokio::time::Instant::now();
    let call = Call::start(Opts::default());
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    // The script is done. The retry and the timeout are the session's own timers.
    fast_clock();
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    // The session can finish before the peer reads the retry it wrote.
    // Let the socket reader catch up on real time before checking the wire.
    tokio::time::resume();
    assert!(wait_until(|| fake.count(0, "clientContent") == 2).await, "the peer received both openings");
    report("e05", &fake, &r, force);
    let ccs = fake.of(0, "clientContent");
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "clientContent"]));
    assert_opening_turn(&ccs[0]);
    assert_opening_turn(&ccs[1]);
    assert_eq!(ccs[0], ccs[1], "the retry is the same opening");
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.starts_with("gemini first delivered audio timeout after retry"), "{e}");
    assert!(took >= FIRST_DELIVERY_TIMEOUT, "fails at the window's end: {took:?}");
    assert!(!force);
}

/// E05: the retry itself fails to send. The session returns that send error,
/// does not put a second opening on the wire, and does not ask for a hangup.
#[tokio::test]
async fn replay_e05_retry_kick_send_failure_returns_that_error() {
    let _one = ONE_AT_A_TIME.lock().await;
    fail_sends(&[("gemini first-delivery retry kick send", 1)]);
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    fast_clock();
    let (r, force) = call.end().await;
    report("e05_send_fail", &fake, &r, force);
    let tried = sends_tried("kick");
    eprintln!("REPLAY e05_send_fail tried={tried:?}");
    assert_eq!(fake.count(0, "clientContent"), 1, "the failed retry never leaves");
    assert_opening_turn(&fake.of(0, "clientContent")[0]);
    assert!(tried.iter().any(|s| s == "!gemini first-delivery retry kick send"), "{tried:?}");
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.contains("gemini first-delivery retry kick send: replay send failure"), "{e}");
    assert!(!force);
}

/// E06: the opening turn comes back as words only: asked again at once; a second
/// one fails the session.
#[tokio::test]
async fn replay_e06_text_only_opening_turn_is_asked_again_then_fails() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(out_text("Hello?")),
        Step::Send(turn_complete()),
        Step::Await("clientContent", 2),
        Step::Send(out_text("Hello?")),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts::default());
    let (r, force) = call.end().await;
    report("e06", &fake, &r, force);
    let ccs = fake.of(0, "clientContent");
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "clientContent"]));
    assert_eq!(ccs[0], ccs[1]);
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.starts_with("gemini transcript-only turn (0 audio) after re-kick"), "{e}");
    assert!(!force);
}

// ------------------------------------------------------------ E07–E08 setup

/// E07: setup refused outright (not for a declaration): one try, the error goes back.
#[tokio::test]
async fn replay_e07_setup_refused_fails_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(server_error(403, "PERMISSION_DENIED", "The caller does not have permission")),
    ]])
    .await;
    let call = Call::start(Opts::default());
    let setup_ready = call.setup_ready.clone();
    let (r, force) = call.end().await;
    report("e07_refused", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.starts_with("gemini setup error:"), "{e}");
    assert!(!setup_ready.load(Ordering::Relaxed));
    assert!(!force);
}

/// E07: the socket closes before setupComplete: the error goes back.
#[tokio::test]
async fn replay_e07_closed_before_setup_fails() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Close]]).await;
    let call = Call::start(Opts::default());
    let setup_ready = call.setup_ready.clone();
    let (r, force) = call.end().await;
    report("e07_closed", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.starts_with("gemini ws closed before setup"), "{e}");
    assert!(!setup_ready.load(Ordering::Relaxed));
    assert!(!force);
}

/// E07: cold path, setupComplete never comes: after `SETUP_TIMEOUT` the session
/// marks itself ready and sends the opening anyway.
#[tokio::test]
async fn replay_e07_cold_without_setup_complete_goes_on() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| fake.count(0, "setup") == 1).await);
    tokio::time::sleep(SETUP_TIMEOUT - Duration::from_millis(1500)).await;
    assert!(!call.setup_ready.load(Ordering::Relaxed));
    assert_eq!(fake.count(0, "clientContent"), 0);
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    assert!(call.setup_ready.load(Ordering::Relaxed));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let (r, force) = call.hang_up().await;
    report("e07_never", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E08: a setup refused for its declarations is sent again: first without
/// NON_BLOCKING, then without end_call; only this model family's flags are set.
#[tokio::test]
async fn replay_e08_declaration_refused_retries_without_it() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let refused = || server_error(400, "INVALID_ARGUMENT", "Invalid JSON payload received. Unknown name \"behavior\" at 'setup.tools[0].function_declarations[0]'");
    let fake = Fake::start(vec![
        vec![Step::Await("setup", 1), Step::Send(refused())],
        vec![Step::Await("setup", 1), Step::Send(refused())],
        vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(model_audio(400))],
    ])
    .await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let (r, force) = call.hang_up().await;
    report("e08", &fake, &r, force);
    let fam = live_family(DEFAULT_MODEL).idx();
    let nb: Vec<bool> = NON_BLOCKING_REFUSED.iter().map(|f| f.load(Ordering::Relaxed)).collect();
    let ec: Vec<bool> = END_CALL_REFUSED.iter().map(|f| f.load(Ordering::Relaxed)).collect();
    reset_refused_flags();
    let decl: Vec<Vec<String>> = (0..3).map(|c| declared(&fake.of(c, "setup")[0])).collect();
    eprintln!("REPLAY e08 declared={decl:?} nb={nb:?} ec={ec:?}");
    assert_eq!(fake.connections(), 3);
    assert_eq!(decl[0], kinds(&["end_call:NON_BLOCKING"]));
    assert_eq!(decl[1], kinds(&["end_call:BLOCKING"]));
    assert!(decl[2].is_empty());
    assert!(fake.of(2, "setup")[0].pointer("/setup/tools").is_none());
    for i in 0..nb.len() {
        assert_eq!(nb[i], i == fam, "NON_BLOCKING refused only for family {fam}");
        assert_eq!(ec[i], i == fam, "end_call refused only for family {fam}");
    }
    assert_eq!(fake.kinds(2), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ E09 declarations

/// The setup a session sends, then hung up before setupComplete.
async fn setup_for(o: Opts) -> Value {
    let fake = Fake::start(vec![vec![Step::Await("setup", 1)]]).await;
    let call = Call::start(o);
    assert!(wait_until(|| fake.count(0, "setup") == 1).await);
    let (r, force) = call.hang_up().await;
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    fake.of(0, "setup").remove(0)
}

/// Reserved fictional NANP number, not a dialable mobile. `for_call` keeps it
/// as the caller id and does not check the shape.
const FIXTURE_CALLER: &str = "555-0100";

fn appt_session() -> crate::appointments::ApptSession {
    let mut rt = crate::settings_store::RuntimeSettings::from_base(&crate::config::Settings::from_env());
    rt.appointment_mode = "confirm".into();
    crate::appointments::ApptSession::for_call(&rt, FIXTURE_CALLER).expect("fixture caller is accepted")
}

/// Local `YYYY-MM-DDTHH:MM:SS` this many days from now, 15:00. A fixed calendar
/// date goes stale: a start more than 30 minutes ago is refused, and one more
/// than 400 days ahead is too far.
fn local_stamp(days: i64) -> String {
    let day = chrono::Local::now().date_naive() + chrono::Duration::days(days);
    day.and_hms_opt(15, 0, 0).expect("15:00").format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// E09: which functions each kind of session declares, in what order.
#[tokio::test]
async fn replay_e09_declared_functions_by_kind_of_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let persona = setup_for(Opts { persona: true, ..Opts::default() }).await;
    let persona_appt = setup_for(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() }).await;
    let plain = setup_for(Opts::default()).await;
    let callback = setup_for(Opts { persona: true, callback: true, ..Opts::default() }).await;
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let errand = setup_for(Opts { persona: true, errand: Some(store.attach_call("replay-errand", "")), ..Opts::default() }).await;
    let _ = std::fs::remove_dir_all(&root);
    eprintln!(
        "REPLAY e09 persona={:?} persona_appt={:?} plain={:?} callback={:?} errand={:?}",
        declared(&persona),
        declared(&persona_appt),
        declared(&plain),
        declared(&callback),
        declared(&errand)
    );
    assert_eq!(declared(&persona), kinds(&["end_call:NON_BLOCKING"]));
    assert_eq!(
        declared(&persona_appt),
        kinds(&["check_availability:BLOCKING", "propose_appointment:NON_BLOCKING", "end_call:NON_BLOCKING"])
    );
    assert!(plain.pointer("/setup/tools").is_none());
    assert!(callback.pointer("/setup/tools").is_none());
    assert_ask_owner(&errand);
}

// ------------------------------------------------------------ E10 function answers

/// E10: end_call is answered at once with a toolResponse for its id.
#[tokio::test]
async fn replay_e10_end_call_is_answered_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(out_text("Okay, bye.")),
        Step::Send(tool_call("call-1", crate::end_call::NAME, json!({ "reason": "caller_done" }))),
        Step::Await("toolResponse", 1),
    ]])
    .await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let (r, force) = call.hang_up().await;
    report("e10_end_call", &fake, &r, force);
    let resp = fake.of(0, "toolResponse").remove(0);
    eprintln!("REPLAY e10 toolResponse={resp}");
    // Called right after the first words: refused as too early, the answer
    // (non-blocking setup) waits for the model to be idle.
    let list = resp.pointer("/toolResponse/functionResponses").and_then(Value::as_array).expect("functionResponses");
    assert_eq!(list.len(), 1);
    let f = &list[0];
    assert_eq!(f["id"], "call-1");
    assert_eq!(f["name"], crate::end_call::NAME);
    assert_eq!(f["scheduling"], "WHEN_IDLE");
    assert_eq!(f["response"]["status"], "not_ended");
    assert_eq!(f["response"]["reason"], "too_early");
    assert!(f["response"]["next"].is_string());
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "toolResponse"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A persona call, opened, then one function call: the session's answer to it,
/// and what it sent on that connection by 300 ms after the answer.
async fn answer_to(name: &str, args: Value, o: Opts) -> (Value, Vec<String>) {
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(tool_call("call-1", name, args)),
        Step::Await("toolResponse", 1),
    ]])
    .await;
    let call = Call::start(o);
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "{name} is answered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (r, force) = call.hang_up().await;
    report(name, &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    let resp = fake.of(0, "toolResponse").remove(0);
    eprintln!("REPLAY e10 {name} toolResponse={resp} after={:?}", fake.of(0, "clientContent").get(1));
    let list = resp.pointer("/toolResponse/functionResponses").and_then(Value::as_array).expect("functionResponses");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "call-1");
    assert_eq!(list[0]["name"], name);
    (list[0].clone(), fake.kinds(0))
}

/// E10: check_availability (blocking): answered on its task, no scheduling.
#[tokio::test]
async fn replay_e10_check_availability_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    // No `start`: refused with bad_start (the answer shell is what is locked).
    let (f, sent) = answer_to(
        "check_availability",
        json!({ "date": "2030-01-15" }),
        Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() },
    )
    .await;
    assert_eq!(sent, kinds(&["setup", "clientContent", "toolResponse"]));
    assert_eq!(f["response"]["error"], "bad_start", "{f}");
    assert!(f.get("scheduling").is_none(), "{f}");
}

/// E10: propose_appointment (NON_BLOCKING): its answer carries a scheduling.
#[tokio::test]
async fn replay_e10_propose_appointment_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (f, sent) = answer_to(
        crate::appointments::PROPOSE,
        json!({ "start": local_stamp(410), "minutes": 30, "title": "Haircut", "caller_name": "Alex" }),
        Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() },
    )
    .await;
    // More than 400 days ahead: refused (start_too_far); after the answer goes a
    // context note (turnComplete false) with the appointment part again.
    assert_eq!(sent, kinds(&["setup", "clientContent", "toolResponse", "clientContent"]));
    assert_eq!(f["response"]["error"], "start_too_far", "{f}");
    assert_eq!(f["scheduling"], "WHEN_IDLE", "{f}");
    assert!(f["response"].get("status").is_none(), "{f}");
}

/// E10: ask_owner on an errand (blocking): no scheduling on its answer.
#[tokio::test]
async fn replay_e10_ask_owner_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    // No chat takes the question here: answered at once that the owner cannot answer.
    let (f, sent) = answer_to(
        crate::errands::ASK_OWNER,
        json!({ "question": "Is 7 pm fine?", "options": ["yes", "no"] }),
        Opts { persona: true, errand: Some(store.attach_call("replay-errand", "")), ..Opts::default() },
    )
    .await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(sent, kinds(&["setup", "clientContent", "toolResponse"]));
    assert_eq!(f["response"]["owner_available"], false, "{f}");
    assert!(f["response"]["answer"].is_null(), "{f}");
    assert!(f.get("scheduling").is_none(), "{f}");
}

/// The opening, then their turn and an owner question.
fn owner_question_steps(heard: &str, question: &str) -> Vec<Step> {
    vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(in_text(heard)),
        Step::Send(tool_call("a1", crate::errands::ASK_OWNER, json!({ "question": question }))),
        Step::Await("toolResponse", 1),
    ]
}

fn replay_errand_store(path: std::path::PathBuf, id: &str) -> Arc<crate::errands::ErrandStore> {
    use crate::errands::{Errand, ErrandStore, SimBook, DIALING};
    let store = ErrandStore::open(path, SimBook::in_memory());
    store.insert(Errand {
        id: id.into(),
        task: "訂位".into(),
        number: "0223456799".into(),
        status: DIALING.into(),
        attempts: 1,
        brief: Some(Default::default()),
        ..Default::default()
    });
    store
}

fn errand_replay_root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()))
}

/// An errand page open on a screen is no proof (plan §5.5): with no poll
/// after the question and no notification, the AI is told the owner cannot
/// answer, never that it is asking.
#[tokio::test]
async fn errand_delivery_open_page_alone_is_no_proof() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (ask, asked) = tokio::sync::oneshot::channel();
    let mut steps = owner_question_steps("要不要包廂？", "要包廂嗎？");
    let at = steps.len() - 3;
    steps.insert(at, Step::AwaitSignal(asked));
    let fake = Fake::start(vec![steps]).await;
    let root = errand_replay_root();
    let store = replay_errand_store(root.join("errands.json"), "replay-open");
    let call = Call::start(errand_opts(&store, "replay-open"));
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    store.live_view("replay-open", 0).unwrap();
    ask.send(()).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let (r, force) = call.hang_up().await;
    report("errand_delivery_open", &fake, &r, force);
    let questions = store.replay_questions("replay-open");
    let _ = std::fs::remove_dir_all(&root);
    let f = &fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0];
    eprintln!("REPLAY errand_delivery_open resp={f} questions={questions:?}");
    assert!(f["response"].get("sent").is_none(), "{f}");
    assert_eq!(f["response"]["owner_available"], false, "{f}");
    assert_eq!(questions[0].1.as_deref(), Some("absent"));
}

/// The page's poll returns the question: that is the proof, and only then
/// does the AI hear it was sent (plan §5.5; ja, zh-TW).
#[tokio::test]
async fn errand_delivery_poll_is_the_proof() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    for (heard, question) in [("個室はご希望ですか", "個室にしますか？"), ("要不要包廂？", "要包廂嗎？")] {
        // The page counts as open for a few seconds after a poll, and the first call of
        // a process may take that long to load: asked only once the call is up.
        let (ask, asked) = tokio::sync::oneshot::channel();
        let mut steps = owner_question_steps(heard, question);
        let at = steps.len() - 3;
        steps.insert(at, Step::AwaitSignal(asked));
        let fake = Fake::start(vec![steps]).await;
        let root = errand_replay_root();
        let store = replay_errand_store(root.join("errands.json"), "replay-poll");
        let call = Call::start(errand_opts(&store, "replay-poll"));
        assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
        store.live_view("replay-poll", 0).unwrap();
        ask.send(()).unwrap();
        assert!(wait_until(|| store.replay_questions("replay-poll").len() == 1).await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(fake.count(0, "toolResponse"), 0, "{heard}: nothing before the proof: {:?} {:?}", fake.of(0, "toolResponse"), store.replay_questions("replay-poll"));
        assert!(store.live_view("replay-poll", 0).unwrap()["question"]["id"].is_string());
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "{heard}");
        let (r, force) = call.hang_up().await;
        report("errand_delivery_poll", &fake, &r, force);
        let _ = std::fs::remove_dir_all(&root);
        let f = &fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0];
        assert_eq!(f["response"]["sent"], true, "{heard}: {f}");
    }
}

// ------------------------------------------------------------ E11 exits

/// A cold call that has opened and played its first audio.
fn opened() -> Vec<Step> {
    vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]
}

/// E11 (12799): the uplink closes (the call's media went away): Cancelled, no hangup asked.
#[tokio::test]
async fn replay_e11_uplink_closed_is_cancelled() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let mut call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.uplink = None;
    let (r, force) = call.end().await;
    report("e11_uplink", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E11: a close frame mid-call (not persona): WsClosed, no hangup asked.
#[tokio::test]
async fn replay_e11_close_mid_call_is_ws_closed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Close);
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts::default());
    let (r, force) = call.end().await;
    report("e11_close", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

/// E11 (12025–12035): the socket drops without a close frame (not persona):
/// WsClosed, no hangup asked (no closing was armed).
#[tokio::test]
async fn replay_e11_socket_drop_mid_call_is_ws_closed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Drop);
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts::default());
    let (r, force) = call.end().await;
    report("e11_drop", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

/// E11: a TCP reset is the websocket-error exit, not a clean stream end.
#[tokio::test]
async fn replay_e11_socket_reset_is_a_websocket_error() {
    let _one = ONE_AT_A_TIME.lock().await;
    clear_ws_end();
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Reset);
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts::default());
    let (r, force) = call.end().await;
    report("e11_reset", &fake, &r, force);
    eprintln!("REPLAY e11_reset ws_end={}", ws_end());
    assert_eq!(ws_end(), "error", "a reset must be the error branch, not eof");
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

/// E11: dropping the socket without a close frame yields a WebSocket read error.
#[tokio::test]
async fn replay_e11_socket_drop_without_a_close_is_a_read_error() {
    let _one = ONE_AT_A_TIME.lock().await;
    clear_ws_end();
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Drop);
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts::default());
    let (r, force) = call.end().await;
    report("e11_drop_error", &fake, &r, force);
    eprintln!("REPLAY e11_drop_error ws_end={}", ws_end());
    assert_eq!(ws_end(), "error", "a drop without a close frame is a WebSocket read error");
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

/// E11 (8870–8880): persona, the socket closes and the fresh session cannot be
/// reached: the call ends WsClosed (no closing armed: no hangup asked).
#[tokio::test]
async fn replay_e11_persona_close_then_rotation_fails() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Close);
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    let (r, force) = call.end().await;
    report("e11_rotate_fail", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

// ------------------------------------------------------------ more lines and callers

fn in_text(t: &str) -> Value {
    json!({ "serverContent": { "inputTranscription": { "text": t } } })
}

fn go_away(left: &str) -> Value {
    json!({ "goAway": { "timeLeft": left } })
}

/// The caller's turn in 20 ms frames at 16 kHz: line noise, `ms` of a loud
/// tone (voice to the local VAD), then a second of line noise (the turn ends).
fn caller_turn(ms: u32) -> Vec<Vec<u8>> {
    let frame = |tone: bool| -> Vec<u8> {
        let mut pcm = Vec::with_capacity(640);
        for i in 0..320 {
            let s = if tone {
                ((i as f32 * 220.0 * std::f32::consts::TAU / 16_000.0).sin() * 6000.0) as i16
            } else if i % 2 == 0 {
                20
            } else {
                -20
            };
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        pcm
    };
    let mut out: Vec<Vec<u8>> = (0..10).map(|_| frame(false)).collect();
    out.extend((0..ms / 20).map(|_| frame(true)));
    out.extend((0..50).map(|_| frame(false)));
    out
}

/// A persona call's stalling / whitelist-urgent settings for a replay.
fn stall_cfg(urgent: Option<Arc<crate::urgent_call::CallCtl>>, force_start: bool) -> StallCfg {
    StallCfg {
        engaged: Arc::new(AtomicBool::new(false)),
        force_start,
        system_prompt: "REPLAY-STALL".into(),
        model: String::new(),
        max_secs: 600,
        caller_context: None,
        play_along: force_start,
        review_without_keywords: false,
        judgement: Arc::default(),
        urgent_transfer: None,
        urgent_call: urgent,
        shop: false,
    }
}

// ------------------------------------------------------------ E11 more exits

/// E11 (8360–8365): whitelist urgent call, the owner is on: Handed, no hangup asked.
#[tokio::test]
async fn replay_e11_urgent_call_handed_leaves_without_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let ctl = Arc::new(crate::urgent_call::CallCtl::default());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(Some(ctl.clone()), false)), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    ctl.hand_over();
    let (r, force) = call.end().await;
    report("e11_handed", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Handed);
    assert!(!force);
}

/// E11 (9148–9155, paused clock): an AI call-back nobody speaks on ends at
/// `CALLBACK_RING_MAX`: CantCommunicate, hangup asked, nothing sent but setup.
#[tokio::test]
async fn replay_e11_call_back_nobody_speaks_ends_at_ring_max() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let t0 = tokio::time::Instant::now();
    let call = Call::start(Opts { persona: true, callback: true, ..Opts::default() });
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await);
    fast_clock();
    let (r, force) = call.end_within(CALLBACK_RING_MAX + Duration::from_secs(30)).await;
    let took = t0.elapsed();
    report("e11_callback_ring_max", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    assert!(force);
    assert!(took >= CALLBACK_RING_MAX && took < CALLBACK_RING_MAX + Duration::from_secs(2), "{took:?}");
}

/// E11 (9532–9542, paused clock): persona, the caller never makes a sound:
/// one idle nudge at `PERSONA_IDLE_NUDGE_SECS`, then CantCommunicate at
/// `LIVE_NO_CALLER_VOICE_SECS` after the first audio, hangup asked.
#[tokio::test]
async fn replay_e11_persona_no_caller_voice_is_cant_communicate() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("e11_no_caller_voice", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    assert!(force);
    let cap = Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

/// An opening longer than the no-voice wait: the wait starts when the phone has
/// played it, so a caller who listens to the end still gets all of it.
#[tokio::test]
async fn replay_no_voice_wait_starts_after_a_long_opening_has_played() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    let opening = Duration::from_secs(27);
    call.play_head.set_speech_tail(t0 + opening);
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("no_voice_long_opening", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    assert!(force);
    let cap = opening + Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

/// The AI says more later: the wait starts again when that has played too.
#[tokio::test]
async fn replay_no_voice_wait_starts_again_after_later_words() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    tokio::time::sleep(Duration::from_secs(10)).await;
    call.play_head.set_speech_tail(t0 + Duration::from_secs(30));
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("no_voice_later_words", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    let cap = Duration::from_secs(30 + LIVE_IDLE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

/// A dead line: the "still there?" only pauses the wait while it plays, it does
/// not start it over.
#[tokio::test]
async fn replay_no_voice_wait_is_only_paused_by_the_still_there_nudge() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut script = opened();
    script.push(Step::Await("clientContent", 2));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    while fake.count(0, "clientContent") < 2 {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let nudge = Duration::from_secs(3);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + nudge);
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("no_voice_nudge", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    let cap = nudge + Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

/// E11 (9702–9719, paused clock): not persona, quiet line: no nudge, the idle
/// end at `LIVE_IDLE_SECS` comes first: CantCommunicate (no caller voice), hangup asked.
#[tokio::test]
async fn replay_e11_plain_idle_line_is_cant_communicate() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("e11_plain_idle", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    assert!(force);
    let cap = Duration::from_secs(LIVE_IDLE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

/// A call whose caller is known by `id`, played from `script`, with its transcript.
async fn number_call(script: Vec<Step>, id: &str) -> (Fake, Call, Arc<StdMutex<String>>) {
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let fake = Fake::start(vec![script]).await;
    let mut cfg = stall_cfg(None, false);
    let number = id.to_string();
    cfg.caller_context = Some(CallerContextFn(Arc::new(move || crate::stall_review::CallerContext { number: number.clone(), ..Default::default() })));
    let words: Arc<StdMutex<String>> = Arc::default();
    let call = Call::start(Opts { stall: Some(cfg), transcript: Some(words.clone()), ..lang_opts(en_plan(&[])) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    call.say(caller_turn(600));
    (fake, call, words)
}

/// The stopped reply ends once the session has asked for `n` turns, and `reply` follows.
fn then_replies(s: &mut Vec<Step>, n: usize, reply: &str) {
    s.extend([
        Step::Await("clientContent", n),
        Step::Send(interrupted()),
        Step::Send(turn_complete()),
        Step::Pause(400),
        Step::Send(model_audio(300)),
        Step::Send(out_text(reply)),
        Step::Send(turn_complete()),
    ]);
}

/// The number they left was heard one digit off the one they call from: the reply is
/// stopped before it reads that out, and asked for again with the right digits, once.
#[tokio::test]
async fn replay_a_number_heard_wrong_is_put_right_before_it_is_read_out() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.extend([Step::Send(in_text("My number is 202 555 0193. Read it back, please.")), Step::Send(model_audio(200)), Step::Send(out_text("Got it,"))]);
    then_replies(&mut s, 2, "So that is 202 555 0143, right?");
    let (fake, call, words) = number_call(s, "+12025550143").await;
    let read = wait_until(|| words.lock().unwrap().contains("0143, right?")).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let notes = notes_with(&fake, "Number check");
    let asked = asks_at_once(&fake, 0, "Number check");
    let written = words.lock().unwrap().clone();
    let (r, force) = call.hang_up().await;
    report("number_heard_wrong", &fake, &r, force);
    assert!(read, "{written}");
    assert_eq!((notes.len(), asked), (1, 1), "{notes:?}");
    assert!(notes[0].contains("2 0 2 5 5 5 0 1 4 3") && notes[0].contains("has not heard it"), "{notes:?}");
    assert!(!written.contains("Got it"), "nobody heard it: {written}");
}

/// They said it right and the AI reads it back wrong: put right at once, while that reply
/// still goes on or as it ends, and twice a call at most.
#[tokio::test]
async fn replay_a_number_read_out_wrong_is_put_right_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (first, over, second, asks) in [
        ("It is two oh two, five five five, oh one nine three. Is there anything", false, "Sorry, not 0193, it is 202 555 0143. Right?", 1),
        ("It is 202 555 0193.", true, "Sorry, it is 202 555 0143. Right?", 1),
        ("It is 202 555 0193.", true, "Sorry, it is 202 555 0173.", 2),
    ] {
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.extend([Step::Send(in_text("My number is 202 555 0143. Read it back, please.")), Step::Send(model_audio(300)), Step::Send(out_text(first))]);
        if over {
            s.push(Step::Send(json!({ "serverContent": { "generationComplete": true } })));
        }
        then_replies(&mut s, 2, second);
        if asks == 2 {
            then_replies(&mut s, 3, "Sorry, 202 555 0173.");
        }
        let (fake, call, words) = number_call(s, "+12025550143").await;
        assert!(wait_until(|| asks_at_once(&fake, 0, "Number check") == asks).await, "{first}: {:?}", client_texts(&fake, 0));
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let notes = notes_with(&fake, "read their number out wrong");
        let written = words.lock().unwrap().clone();
        let (r, force) = call.hang_up().await;
        report("number_read_wrong", &fake, &r, force);
        assert_eq!(notes.len(), asks, "{first}: {notes:?}");
        assert!(notes.iter().all(|n| n.contains("2 0 2 5 5 5 0 1 4 3")), "{notes:?}");
        assert!(written.contains("Sorry"), "{written}");
    }
}

/// Another number, or one far off, read back as they gave it: nothing is stopped.
#[tokio::test]
async fn replay_a_number_of_another_phone_is_let_be() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut s = opened();
    said_and_answered(&mut s, 1, "Call my office, 415 555 0199.", "Sure, 415 555 0199. Is there anything else?");
    let (fake, call, words) = number_call(s, "+12025550143").await;
    assert!(wait_until(|| words.lock().unwrap().contains("anything else")).await);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let notes = notes_with(&fake, "Number check");
    let (r, force) = call.hang_up().await;
    report("number_of_another", &fake, &r, force);
    assert!(notes.is_empty(), "{notes:?}");
}

/// Only the beginning of the number was heard: in the pause after the AI's answer it is told
/// so once, as a note that asks for no turn. The same number: that it is settled. A hidden
/// number, a stalled call: nothing.
#[tokio::test]
async fn replay_a_number_cut_short_is_told_in_the_next_pause() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (said, ai, id, stalled, told) in [
        ("My number is 202 555 0.", "Got it.", "+12025550143", false, Some("2 0 2 5 5 5 0 1 4 3")),
        ("My number is 202 555 0143. Read it back, please.", "I have your number.", "+12025550143", false, Some("every one of these digits")),
        ("My number is 202 555 0143.", "It is 202 555 0143.", "+12025550143", false, None),
        ("My number is 202 555 0193.", "Got it.", "", false, None),
        ("My number is 202 555 0193.", "Got it.", "+12025550143", true, None),
    ] {
        reset_refused_flags();
        let script = || {
            let mut s = opened();
            s.push(Step::Await("realtimeInput.activityEnd", 1));
            s.extend([Step::Send(in_text(said)), Step::Send(model_audio(300)), Step::Send(out_text(ai)), Step::Send(turn_complete())]);
            s
        };
        let fake = Fake::start(vec![script(), script()]).await;
        let mut cfg = stall_cfg(None, stalled);
        let number = id.to_string();
        cfg.caller_context = Some(CallerContextFn(Arc::new(move || crate::stall_review::CallerContext { number: number.clone(), ..Default::default() })));
        let call = Call::start(Opts { persona: true, stall: Some(cfg), transcript: Some(Arc::default()), ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        tokio::time::sleep(Duration::from_millis(700)).await;
        call.say(caller_turn(600));
        tokio::time::sleep(Duration::from_millis(4500)).await;
        let notes: Vec<String> = client_texts(&fake, 0).into_iter().filter(|t| t.contains("Number check") || t.contains("號碼核對")).collect();
        let (r, force) = call.hang_up().await;
        report("number_check", &fake, &r, force);
        assert_eq!(notes.len(), usize::from(told.is_some()), "{said} {id}: {notes:?}");
        if told.is_some_and(|t| t.starts_with('2')) {
            assert!(notes[0].contains(told.unwrap()), "{notes:?}");
        }
    }
}

/// Setting `gemini_caller_number` off: nothing is compared. Neither the number heard wrong,
/// cut short, read out wrong nor the very same one brings a note, and no digit of the number
/// goes out on the line.
#[tokio::test]
async fn replay_a_number_the_owner_keeps_is_never_compared() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (said, ai) in [
        ("My number is 202 555 0193. Read it back, please.", "It is 202 555 0193."),
        ("My number is 202 555 0.", "Got it."),
        ("Call me on the number you see.", "It is 202 555 0193."),
    ] {
        reset_refused_flags();
        crate::locales_store::testing::use_builtin();
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.extend([Step::Send(in_text(said)), Step::Send(model_audio(300)), Step::Send(out_text(ai)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let mut cfg = stall_cfg(None, false);
        cfg.caller_context = Some(CallerContextFn(Arc::new(|| crate::stall_review::CallerContext { number: "+12025550143".into(), number_withheld: true, ..Default::default() })));
        let words: Arc<StdMutex<String>> = Arc::default();
        let call = Call::start(Opts { persona: true, stall: Some(cfg), transcript: Some(words.clone()), ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        tokio::time::sleep(Duration::from_millis(700)).await;
        call.say(caller_turn(600));
        tokio::time::sleep(Duration::from_millis(4500)).await;
        let sent = client_texts(&fake, 0);
        let written = words.lock().unwrap().clone();
        let (r, force) = call.hang_up().await;
        report("number_withheld", &fake, &r, force);
        assert!(written.contains(ai), "{written}");
        assert!(!sent.iter().any(|t| t.contains("Number check") || t.contains("號碼核對") || crate::said_number::gives_away(t, "+12025550143")), "{sent:?}");
    }
}

/// Persona: opened, the caller says something (no goodbye), the AI answers
/// with its own goodbye; then `then`.
fn ai_says_bye(then: Vec<Step>) -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I wanted to ask about your opening hours.")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Okay, goodbye!")));
    s.push(Step::Send(turn_complete()));
    s.extend(then);
    s
}

/// The persona call of [`ai_says_bye`], up to just after the AI's goodbye played.
async fn call_until_ai_bye(fake: &Fake) -> Call {
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller's turn ends");
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the AI's goodbye plays");
    tokio::time::sleep(Duration::from_millis(400)).await;
    call
}

/// E11 (9344–9353): persona, the AI said goodbye and the caller stays quiet
/// `PERSONA_BYE_SILENCE`: the goodbye clock ends it, Goodbye, hangup asked.
#[tokio::test]
async fn replay_e11_ai_goodbye_then_quiet_hangs_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![ai_says_bye(vec![])]).await;
    let call = call_until_ai_bye(&fake).await;
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    report("e11_goodbye_clock", &fake, &r, force);
    assert_eq!(fake.count(0, "clientContent"), 1);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(took + Duration::from_secs(1) >= PERSONA_BYE_SILENCE, "the line waits for their bye: {took:?}");
}

/// E11 (8342–8354 / 9728–9753): hung up while the goodbye is pending: Goodbye
/// (not Cancelled), hangup asked.
#[tokio::test]
async fn replay_e11_cancel_while_goodbye_pending_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![ai_says_bye(vec![])]).await;
    let call = call_until_ai_bye(&fake).await;
    let (r, force) = call.hang_up().await;
    report("e11_cancel_goodbye", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E11 (9757–9773): persona, the socket closes while the goodbye is pending:
/// no rotation, Goodbye — but no hangup asked: 9766 signals it only when
/// `end_reason` is still WsClosed, and arming the closing already set Goodbye
/// (the drop path below signals it either way). Locked as `main` does it.
#[tokio::test]
async fn replay_e11_close_while_goodbye_pending_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![ai_says_bye(vec![Step::Pause(1500), Step::Close])]).await;
    let call = call_until_ai_bye(&fake).await;
    let (r, force) = call.end().await;
    report("e11_close_goodbye", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(!force);
}

/// E11 (12029–12052): persona, the socket drops (no close frame) while the
/// goodbye is pending: no rotation, Goodbye, hangup asked.
#[tokio::test]
async fn replay_e11_drop_while_goodbye_pending_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![ai_says_bye(vec![Step::Pause(1500), Step::Drop])]).await;
    let call = call_until_ai_bye(&fake).await;
    let (r, force) = call.end().await;
    report("e11_drop_goodbye", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

// ------------------------------------------------------------ E12 the call goes on

/// E12 (9316–9343): the AI's goodbye goes on into a question: the closing is
/// called off when the clock would fire, the call goes on (hung up later: Cancelled).
#[tokio::test]
async fn replay_e12_goodbye_followed_by_a_question_keeps_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I wanted to ask about your opening hours.")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Okay, goodbye!")));
    s.push(Step::Send(out_text(" Oh wait, one more thing: which day suits you best?")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = call_until_ai_bye(&fake).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "the call goes on");
    let (r, force) = call.hang_up().await;
    report("e12_bye_then_question", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ E09 stalling setup

/// E09: stalling starts (Force-Stall list): the session switches to the stall
/// prompt at the first pause, and that setup declares no functions.
#[tokio::test]
async fn replay_e09_stall_switch_setup_has_no_tools() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![opened(), vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts {
        persona: true,
        appointments: Some(appt_session()),
        stall: Some(stall_cfg(None, true)),
        ..Opts::default()
    });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "switched to the stall session");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (r, force) = call.hang_up().await;
    report("e09_stall_switch", &fake, &r, force);
    let (first, second) = (fake.of(0, "setup").remove(0), fake.of(1, "setup").remove(0));
    eprintln!("REPLAY e09_stall first={:?} second={:?} second_prompt={:?}", declared(&first), declared(&second), sent_prompt(&second));
    assert_eq!(
        declared(&first),
        kinds(&["check_availability:BLOCKING", "propose_appointment:NON_BLOCKING", "end_call:NON_BLOCKING"])
    );
    assert!(second.pointer("/setup/tools").is_none(), "{second}");
    assert!(sent_prompt(&second).contains("REPLAY-STALL"));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ openings: sends that fail

/// E01 (7686–7699): the warm opening's send fails: swallowed, and the next
/// 40 ms tick sends it (7836–7851); one opening reaches the server.
#[tokio::test]
async fn replay_e01_warm_opening_send_failure_is_retried_on_the_tick() {
    let _one = ONE_AT_A_TIME.lock().await;
    fail_sends(&[("gemini warm greets kick send", 1)]);
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tried = sends_tried("kick");
    let (r, force) = call.hang_up().await;
    report("e01_send_fail", &fake, &r, force);
    eprintln!("REPLAY e01_send_fail tried={tried:?}");
    assert_eq!(tried, kinds(&["!gemini warm greets kick send", "gemini warm greets kick ready send"]));
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E03 (7836–7851): the tick's send fails too: tried again on the next tick.
#[tokio::test]
async fn replay_e03_warm_opening_tick_send_failure_is_retried() {
    let _one = ONE_AT_A_TIME.lock().await;
    fail_sends(&[("gemini warm greets kick send", 1), ("gemini warm greets kick ready send", 1)]);
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tried = sends_tried("kick");
    let (r, force) = call.hang_up().await;
    report("e03_send_fail", &fake, &r, force);
    eprintln!("REPLAY e03_send_fail tried={tried:?}");
    assert_eq!(
        tried,
        kinds(&["!gemini warm greets kick send", "!gemini warm greets kick ready send", "gemini warm greets kick ready send"])
    );
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E02 (7796–7813): the text-only re-kick's send fails: only logged, it still
/// counts as a re-kick, nothing more goes out while it rings; at pickup the
/// opening is asked for once.
#[tokio::test]
async fn replay_e02_warm_rekick_send_failure_only_warns() {
    let _one = ONE_AT_A_TIME.lock().await;
    fail_sends(&[("gemini warm text-only re-kick send", 1)]);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(out_text("Hello?")),
        Step::Send(turn_complete()),
        Step::Await("clientContent", 2),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts { audio_open: false, ..Opts::default() });
    assert!(wait_until(|| !sends_tried("re-kick").is_empty()).await);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(fake.count(0, "clientContent"), 1, "nothing more while it rings");
    call.open_audio();
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let tried = sends_tried("kick");
    let (r, force) = call.hang_up().await;
    report("e02_send_fail", &fake, &r, force);
    eprintln!("REPLAY e02_send_fail tried={tried:?}");
    assert_eq!(&tried[..2], &kinds(&["gemini warm greets kick send", "!gemini warm text-only re-kick send"])[..]);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ doubts found in review

/// Doubt: force-start stalling switches at the first pause, before a later
/// goAway is on the wire. This does not reach the "rotate_due already set, so
/// a shorter goAway is ignored" branch; that one is the test below.
#[tokio::test]
async fn replay_q2_stall_switches_at_the_first_pause_before_go_away() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![
        vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Await("clientContent", 1),
            Step::Pause(400),
            Step::Send(go_away("3s")),
        ],
        vec![Step::Await("setup", 1), Step::Send(setup_complete())],
    ])
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(None, true)), ..Opts::default() });
    // The opening leaves a pause before this audio is read, so the switch fires
    // then. The goAway is still 400ms away.
    call.say(caller_turn(12_000));
    assert!(wait_until(|| fake.connections() == 2).await, "the switch happens");
    let gap = fake.connected_after(1);
    let sent_at_switch = fake.sent();
    let (r, force) = call.hang_up().await;
    report("q2_go_away", &fake, &r, force);
    eprintln!("REPLAY q2_first_pause switch_after={gap:?} sent={sent_at_switch}");
    assert!(gap < Duration::from_millis(400), "switched before the goAway was sent: {gap:?}");
    assert_eq!(sent_at_switch, 1, "setupComplete only; the goAway at 400ms had not gone out");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Doubt: a stall switch is already due, the line stays busy, and a shorter
/// goAway arrives. The switch still waits for the original deadline.
#[tokio::test]
async fn replay_q2_shorter_go_away_does_not_pull_an_existing_switch_forward() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![
        vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Await("clientContent", 1),
            Step::Send(model_audio(200)),
            Step::Send(turn_complete()),
            Step::Pause(100),
            Step::Send(go_away("3s")),
        ],
        vec![Step::Await("setup", 1), Step::Send(setup_complete())],
    ])
    .await;
    let call = Call::start(Opts {
        persona: true,
        stall: Some(stall_cfg(None, true)),
        hold_queue: true,
        ..Opts::default()
    });
    // setupComplete, audio, turnComplete, goAway.
    assert!(wait_until(|| fake.sent() >= 4).await, "the goAway was written");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(fake.connections(), 1, "still busy, so the first pause cannot switch");
    let t0 = tokio::time::Instant::now();
    fast_clock();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(fake.connections(), 1, "a 3s goAway must not pull the 8s switch forward");
    assert!(wait_until(|| fake.connections() == 2).await, "the original deadline still switches");
    let gap = t0.elapsed();
    let due = Duration::from_secs(STALL_PROMPT_SWITCH_FORCE_SECS);
    eprintln!("REPLAY q2_go_away_ignored switch_after={gap:?} due={due:?}");
    // Setup already used some of the 8s before the clock was paused. Still far
    // past a 3s goAway's 1s lead, and not past the original deadline.
    assert!(gap >= Duration::from_secs(6), "switched on the goAway lead, not the 8s deadline: {gap:?}");
    assert!(gap < due + Duration::from_secs(2), "switched later than the original deadline: {gap:?}");
    let (r, force) = call.hang_up().await;
    report("q2_go_away_ignored", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Doubt (8366–8388): the urgent call's "did not answer" line fails to send:
/// `model_turn_pending` stays set, so a later switch (goAway) is a forced one
/// that asks the new session for the reply owed.
#[tokio::test]
async fn replay_q3_failed_urgent_line_leaves_a_reply_owed() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    fail_sends(&[("gemini urgent call line send", 1)]);
    let ctl = Arc::new(crate::urgent_call::CallCtl::default());
    let mut first = opened();
    first.push(Step::Pause(800));
    first.push(Step::Send(go_away("4s")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(Some(ctl.clone()), false)), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    ctl.resume_with("The owner did not answer.".into());
    assert!(wait_until(|| fake.count(1, "clientContent") >= 1).await, "the new session is asked for a reply");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tried = (sends_tried("urgent"), sends_tried("rotate"));
    let (r, force) = call.hang_up().await;
    report("q3_urgent_line", &fake, &r, force);
    eprintln!("REPLAY q3_urgent_line tried={tried:?}");
    assert_eq!(tried.0, kinds(&["!gemini urgent call line send"]));
    // A rotation always sends setup and history. The owed reply is the kick.
    assert!(tried.1.iter().any(|s| s == "gemini rotate reply kick send"), "{:?}", tried.1);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Doubt (9531–9543, paused clock): the phone dials the owner (urgent call
/// paused) and nobody speaks: the no-voice end still comes at
/// `LIVE_NO_CALLER_VOICE_SECS` (CantCommunicate), and the hangup is not asked
/// (blocked while paused).
#[tokio::test]
async fn replay_q4_urgent_pause_still_ends_on_no_caller_voice() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let ctl = Arc::new(crate::urgent_call::CallCtl::default());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(Some(ctl.clone()), false)), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    ctl.pause();
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let took = t0.elapsed();
    report("q4_urgent_pause", &fake, &r, force);
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent"]));
    assert_eq!(r.unwrap(), SessionEndReason::CantCommunicate);
    assert!(!force);
    let cap = Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS);
    assert!(took + Duration::from_secs(1) >= cap && took < cap + Duration::from_secs(2), "{took:?}");
}

// ------------------------------------------------------------ E11 the rest of the exits

/// An errand whose "redial until answered" is on, window almost used, so a
/// queue's wait is seconds rather than half an hour.
fn redial_errand(id: &str) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let since = (chrono::Utc::now() - chrono::Duration::seconds(50)).to_rfc3339();
    let now = chrono::Utc::now().to_rfc3339();
    let body = format!(
        r#"{{"errands":[{{"id":"{id}","status":"queued","redial":true,"redial_at":"{now}","grab_min":1,"grab_since":"{since}","created_at":"{since}"}}]}}"#
    );
    std::fs::write(root.join("errands.json"), &body).unwrap();
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    (root, store)
}

// Production errands wait for pickup. Check the actual setup on both sides.
#[tokio::test]
async fn replay_errand_every_routable_destination_reaches_both_transcribers() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = saved_errand("abroad", false);
    let mut count = 0;
    for cc in crate::phone_region::countries() {
        let number = crate::phone_region::routing_example(cc);
        if crate::phone_region::errand_destination(&number, Some("tw")).unwrap().country != cc {
            continue;
        }
        let script = crate::errands::replay_script(&store, &number, "tw").await;
        let opts = errand_opts(&store, "abroad");
        let lang = opts.errand.as_ref().unwrap().script_lang();
        let expected = crate::country_profile::stt_in(crate::country_profile::Region::of_country(cc), lang);
        let setup = setup_for(Opts {
            callback: true, server_vad: true, system: Some(script),
            ..opts
        }).await;
        assert!(sent_prompt(&setup).contains(&format!("Open the call in {}.", crate::locale::phrases(lang).name_en)), "{cc}");
        for side in ["inputAudioTranscription", "outputAudioTranscription"] {
            let stt = &setup["setup"][side];
            assert_eq!(stt["languageCodes"][0], expected, "{cc} {side}");
            assert!(stt.get("customVocabulary").is_none(), "{cc} {side}");
        }
        assert_eq!(setup["setup"]["realtimeInputConfig"]["automaticActivityDetection"]["silenceDurationMs"], 500, "{cc}");
        count += 1;
    }
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(count, crate::phone_region::countries().count() - 2);
    eprintln!("SETUP_CHECKS|{count}");
}

/// What the model is given on an errand keeps the owner's side whatever the
/// language: the owner's details are the owner's to give (the name set; a
/// phone number not given, for ask_owner), and no list of what the other side
/// asks (2.7.1: the AI asked the restaurant for the booking name).
#[tokio::test]
async fn replay_errand_setup_keeps_the_owners_side_in_six_languages() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("abroad", false);
    for cc in ["tw", "us", "es", "jp", "kr", "eg"] {
        let script = crate::errands::replay_script(&store, &crate::phone_region::routing_example(cc), cc).await;
        let opts = errand_opts(&store, "abroad");
        let lang = opts.errand.as_ref().unwrap().script_lang();
        let prompt = sent_prompt(&setup_for(Opts { callback: true, server_vad: true, system: Some(script), ..opts }).await);
        let identity = errand_opening_identity_line(lang, false, "王小明");
        assert!(prompt.contains(&identity), "{cc}:\n{prompt}");
        assert!(prompt.contains("What only the person you call for knows"), "{cc}:\n{prompt}");
        assert!(!prompt.contains("They usually ask about"), "{cc}:\n{prompt}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The text of every clientContent turn sent on connection `conn`.
fn client_texts(fake: &Fake, conn: usize) -> Vec<String> {
    fake.of(conn, "clientContent")
        .iter()
        .map(|v| {
            v.pointer("/clientContent/turns")
                .and_then(Value::as_array)
                .map(|turns| {
                    turns
                        .iter()
                        .flat_map(|t| t["parts"].as_array().cloned().unwrap_or_default())
                        .filter_map(|p| p["text"].as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default()
        })
        .collect()
}

/// An errand where the other side goes quiet: the nudge it gets is the
/// errand's own, never one written for a call that came in ("The caller has
/// been quiet…", in any language): the AI placed this call and must not be
/// told the other side called it.
#[tokio::test]
async fn replay_errand_quiet_line_gets_the_errands_own_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(120)).await;
    let _ = std::fs::remove_dir_all(&root);
    report("errand_quiet_note", &fake, &r, force);
    let texts = client_texts(&fake, 0);
    eprintln!("REPLAY errand_quiet_note texts={texts:?}");
    assert!(texts.len() >= 2, "the opening and a nudge: {texts:?}");
    for lang in crate::locale::ALL {
        let p = crate::prompts::pack(lang);
        for answering in [&p.kick_idle, &p.kick_stall_idle, &p.kick_repeat, &p.kick_cold, &p.kick_ivr, &p.kick_resume] {
            let core = answering.trim();
            assert!(texts.iter().all(|t| !t.contains(core)), "{lang:?} answering note on an errand: {core}");
        }
    }
    assert!(texts.iter().all(|t| !t.to_lowercase().contains("the caller")), "{texts:?}");
}

#[tokio::test]
async fn replay_errand_local_farewell_after_a_reservation() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (cc, greeting, request, answer, bye) in [
        ("tw", "您好。", "請問七點還有位子嗎？", "還有兩位。", "好，謝謝，再見。"),
        ("jp", "はい、もしもし。", "七時に二名で予約できますか？", "空いています。", "ありがとうございました。失礼いたします。"),
        ("kr", "여보세요.", "일곱 시에 두 명 예약할 수 있나요?", "네, 가능합니다.", "네, 감사합니다. 안녕히 계세요."),
        ("us", "Hello.", "Any tables at seven?", "Yes, we have room.", "Thank you. Goodbye!"),
        ("es", "Hola.", "¿Hay mesa para dos a las siete?", "Sí, hay sitio.", "Muchas gracias. Adiós."),
        ("de", "Hallo.", "Ist um sieben noch ein Tisch frei?", "Ja, für zwei.", "Danke. Auf Wiederhören."),
        ("fr", "Allô.", "Avez-vous une table à dix-neuf heures ?", "Oui, pour deux.", "Merci. Au revoir."),
        ("br", "Alô.", "Tem mesa para duas pessoas às sete?", "Sim, temos.", "Obrigado. Tchau!"),
        ("it", "Pronto.", "C'è posto per due alle sette?", "Sì, c'è posto.", "Grazie. Arrivederci!"),
        ("ru", "Алло.", "Есть столик на двоих в семь?", "Да, есть.", "Спасибо. До свидания!"),
        ("eg", "ألو.", "في ترابيزة لاتنين الساعة سبعة؟", "أيوه، موجودة.", "شكرًا. مع السلامة."),
        ("pl", "Słucham.", "Czy jest wolny stolik na siódmą?", "Tak, jest.", "Dziękuję. Do widzenia."),
        ("nl", "Hallo.", "Is er om zeven uur een tafel vrij?", "Ja, voor twee.", "Bedankt. Tot ziens!"),
        ("il", "הלו.", "יש מקום לשניים בשבע?", "כן, יש.", "תודה. להתראות."),
        ("vn", "A lô.", "Bảy giờ còn bàn cho hai người không ạ?", "Dạ còn.", "Cảm ơn. Tạm biệt."),
        ("th", "สวัสดีครับ", "หนึ่งทุ่มมีโต๊ะสำหรับสองคนไหมครับ", "มีครับ", "ขอบคุณครับ ลาก่อนครับ"),
        ("tr", "Alo.", "Saat yedide iki kişilik masa var mı?", "Evet, var.", "Teşekkürler. Hoşça kalın."),
    ] {
        let (root, store) = saved_errand("abroad", false);
        let script = crate::errands::replay_script(&store, &crate::phone_region::routing_example(cc), "tw").await;
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(greeting)),
            Step::Send(model_audio(300)), Step::Send(out_text(request)), Step::Send(turn_complete()),
            Step::Send(in_text(answer)), Step::Send(model_audio(300)), Step::Send(out_text(bye)),
            Step::Send(turn_complete()),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, system: Some(script), ..errand_opts(&store, "abroad") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await, "{cc}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        tokio::time::pause();
        tokio::time::sleep(Duration::from_secs(4)).await;
        let closed = call.task.is_finished();
        tokio::time::resume();
        let (result, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(closed && force && matches!(result, Ok(SessionEndReason::Goodbye)), "{cc}: {result:?}");
        assert_eq!(fake.count(0, "clientContent"), 0, "{cc}");
    }
}

#[tokio::test]
async fn replay_errand_setup_keeps_destination_when_media_omits_number() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (number, expected, variety) in [
        ("+351210000000", "pt-PT", ""),
        ("+551100000000", "pt-BR", ""),
        ("+6621234567", "th-TH", ""),
        ("+81312305550", "ja-JP", ""),
        ("+20225550143", "ar-EG", "[Egypt]"),
        ("+41440000000", "de-DE", "[Swiss German]"),
        ("+62210000000", "id-ID", "[Javanese]"),
    ] {
        let (root, store) = saved_errand("abroad", false);
        let script = crate::errands::replay_script(&store, number, "tw").await;
        let setup = setup_for(Opts {
            callback: true, system: Some(script), lang_plan: CallLangPlan::default(),
            ..errand_opts(&store, "abroad")
        }).await;
        let _ = std::fs::remove_dir_all(&root);
        for side in ["inputAudioTranscription", "outputAudioTranscription"] {
            assert_eq!(setup["setup"][side]["languageCodes"][0], expected, "{side}");
        }
        assert!(sent_prompt(&setup).contains(variety), "{expected}");
    }
}

#[tokio::test]
async fn replay_errand_speed_against_incoming() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    // Same PCM, same 120 ms fake service. The live reply clock includes the
    // trailing silence in the PCM, even though we feed frames without pacing.
    for (voice, words, finished, resumed) in [
        (600, "At seven.", true, false),
        (240, "Hello?", true, false),
        (240, "Seven", false, false),
        (240, "Hello?", true, true),
    ] {
        for outbound in [false, true] {
            let (root, store) = redial_errand("timing");
            let (sent, read) = tokio::sync::oneshot::channel();
            let mut steps = opened();
            if outbound {
                // A real outbound session has no unsolicited greeting.
                steps[2] = Step::Send(in_text("Good morning."));
            }
            steps.extend([
                Step::Await("realtimeInput.activityStart", 1),
                Step::Send(json!({"serverContent": {"inputTranscription": {"text": words, "finished": finished}}})),
                Step::Sync(sent),
                Step::Await("realtimeInput.activityEnd", 1),
                Step::Pause(120),
                Step::Send(model_audio(200)),
                Step::Send(turn_complete()),
                Step::Pause(300),
            ]);
            let fake = Fake::start(vec![steps]).await;
            let call = Call::start(if outbound {
                Opts { callback: true, ..errand_opts(&store, "timing") }
            } else {
                Opts { persona: true, ..Opts::default() }
            });
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
            let opening = call.downlink.load(Ordering::Relaxed);
            let _ = take_measured();
            let mut frames = caller_turn(voice);
            let quiet = frames.split_off(frames.len() - 50);
            call.say(frames);
            tokio::time::timeout(WAIT, read).await.unwrap().unwrap();
            if resumed {
                // The speaker continues after a 200 ms pause. A final STT
                // marker for the greeting cannot end the next fragment.
                call.say(caller_turn(100).into_iter().take(15).collect());
            }
            call.say(quiet);
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await);
            let measured = take_measured();
            let _ = call.hang_up().await;
            let _ = std::fs::remove_dir_all(&root);
            assert_eq!(fake.count(0, "realtimeInput.activityEnd"), 1);
            assert_eq!(measured.len(), 1);
            let pause = if resumed || !finished { 1000 } else if outbound { 500 } else if voice < 450 { 1000 } else { 700 };
            assert_eq!(measured[0].2, pause, "outbound={outbound} voice={voice} finished={finished}");
            eprintln!("SPEED|{outbound}|{voice}|{finished}|{resumed}|{}", measured[0].0);
        }
    }
}

/// An errand: the callee's short "Hello?" gets no reply yet, they talk again,
/// and only then the empty `finished` of that first turn comes in. The early
/// end of a short answer goes by the turn under way's own words, so their new
/// sentence is not cut at the short answer's pause.
#[tokio::test]
async fn replay_errand_a_late_finished_of_the_turn_before_does_not_end_the_next_early() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = redial_errand("late-finished");
    let (said, heard_words) = tokio::sync::oneshot::channel();
    let (late, heard_late) = tokio::sync::oneshot::channel();
    let mut steps = opened();
    steps[2] = Step::Send(in_text("Good morning."));
    steps.extend([
        Step::Await("realtimeInput.activityStart", 1),
        Step::Send(json!({"serverContent": {"inputTranscription": {"text": "Hello?"}}})),
        Step::Sync(said),
        Step::Await("realtimeInput.activityStart", 2),
        Step::Send(json!({"serverContent": {"inputTranscription": {"finished": true}}})),
        Step::Sync(late),
        Step::Pause(5_000),
    ]);
    let fake = Fake::start(vec![steps]).await;
    let call = Call::start(Opts {
        callback: true,
        ..errand_opts(&store, "late-finished")
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let mut one = caller_turn(240);
    let quiet_one = one.split_off(one.len() - 50);
    call.say(one);
    tokio::time::timeout(WAIT, heard_words)
        .await
        .unwrap()
        .unwrap();
    call.say(quiet_one);
    assert!(
        wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await,
        "the first turn ends"
    );
    let mut two = caller_turn(240);
    let mut quiet_two = two.split_off(two.len() - 50);
    call.say(two);
    tokio::time::timeout(WAIT, heard_late)
        .await
        .unwrap()
        .unwrap();
    // 600 ms of quiet: past a short answer's pause, short of a short turn's.
    let rest = quiet_two.split_off(30);
    call.say(quiet_two);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let early = fake.count(0, "realtimeInput.activityEnd");
    call.say(rest);
    let ended = wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 2).await;
    let _ = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        early, 1,
        "not ended at the short answer's pause by the turn before's marker"
    );
    assert!(
        ended,
        "the second turn still ends after a short turn's pause"
    );
}

#[tokio::test]
async fn replay_errand_pickup_one_opening_then_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("pickup-once");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Send(in_text("Hello!")),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(300)),
        Step::Send(out_text("Hello, are you open today?")),
        Step::Send(turn_complete()),
        Step::Send(model_audio(300)),
        Step::Send(out_text("Hello, are you open today?")),
        Step::Send(turn_complete()),
        Step::Send(in_text("Yes.")),
        Step::Send(model_audio(300)),
        Step::Send(out_text("Thank you.")),
        Step::Send(turn_complete()),
        Step::Pause(500),
        Step::Close,
    ]]).await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    let call = Call::start(Opts {
        callback: true, server_vad: true, transcript: Some(transcript.clone()),
        ..errand_opts(&store, "pickup-once")
    });
    let audio = call.downlink.clone();
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(fake.count(0, "clientContent"), 1);
    let text = transcript.lock().unwrap();
    assert_eq!(text.matches("open today").count(), 1, "{text}");
    assert!(text.contains("Thank you"), "{text}");
    assert_eq!(audio.load(Ordering::Relaxed), 2 * 300 * 32);
    let setup = &fake.of(0, "setup")[0];
    assert_eq!(setup.pointer("/setup/realtimeInputConfig/automaticActivityDetection/silenceDurationMs"), Some(&json!(500)));
}

/// An errand picked up: its cue is answered with `first`, and then `next` comes
/// with nobody asking. The audio the other side got (bytes), the transcript,
/// and the turns the program asked for.
async fn opening_then(id: &str, theirs: &str, first: &str, next: Vec<Step>) -> (u64, String, usize) {
    let (root, store) = redial_errand(id);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text(theirs)), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text(first)), Step::Send(turn_complete()),
        Step::Pause(100),
    ];
    steps.extend(next);
    steps.extend([Step::Pause(400), Step::Close]);
    let fake = Fake::start(vec![steps]).await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    let call = Call::start(Opts {
        callback: true, server_vad: true, transcript: Some(transcript.clone()), ..errand_opts(&store, id)
    });
    let audio = call.downlink.clone();
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    let asked = fake.of(0, "clientContent").iter().filter(|m| m["clientContent"]["turnComplete"] == true).count();
    let text = transcript.lock().unwrap().clone();
    (audio.load(Ordering::Relaxed), text, asked)
}

/// Real calls: the model introduced itself, its turn ended, and 0.45 s later it
/// went on with what it calls for in a turn of its own. That turn was dropped
/// as the opening said again, and the shop never heard the matter.
#[tokio::test]
async fn replay_errand_the_matter_after_a_bare_introduction_is_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, theirs, first, next) in [
        ("de", "Guten Tag.", "Guten Tag, hier ist ein KI-Assistent, ich rufe im Auftrag von Sam an.", "Ich würde gerne wissen, ob am Donnerstag um halb elf ein Tisch frei ist."),
        ("es", "Buenas tardes.", "Hola, soy un asistente de IA y llamo de parte de Sam.", "Quisiera reservar una mesa para mañana a las diez y media."),
        ("ja", "お電話ありがとうございます。", "お忙しいところ失礼いたします。Samの代わりにお電話しているAIアシスタントです。", "明日の午後二時から一時間、予約をお願いできますでしょうか。"),
        ("ar", "ألو، أهلا.", "مرحبًا، أنا مساعد ذكاء اصطناعي أتصل نيابةً عن Sam.", "أود حجز طاولة ليوم الخميس الساعة العاشرة والنصف."),
        ("th", "สวัสดีค่ะ", "สวัสดี นี่คือผู้ช่วย AI ที่โทรมาแทนSamนะคะ", "อยากจะจองโต๊ะพรุ่งนี้ตอนสิบโมงครึ่งค่ะ"),
        ("ko", "여보세요?", "안녕하세요, Sam 님을 대신해 전화드린 AI 비서입니다.", "내일 오전 열 시 반에 한 시간 예약이 가능할까요?"),
        ("zh", "喂，您好。", "您好，我是 AI 助理，替Sam打這通電話。", "想預約後天下午三點半的座位，一個小時。"),
        // Cut off after two words, and gone on with from there.
        ("it", "Buonasera.", "Buongiorno, sono", "un assistente IA e chiamo per conto di Sam. Vorrei prenotare per domani alle dieci."),
        // The request was made, its day was not said yet.
        ("nb", "Hei, hva kan jeg hjelpe med?", "Hei, dette er en AI-assistent som ringer på vegne av Sam. Jeg vil gjerne høre om det er mulig å booke en time, og hva det vil koste.",
            "Jeg ønsker å booke en time på søndag fjerde januar klokken fjorten."),
    ] {
        let (bytes, text, asked) = opening_then(
            &format!("matter-{lang}"), theirs, first,
            vec![Step::Send(model_audio(300)), Step::Send(out_text(next)), Step::Send(turn_complete())],
        ).await;
        assert_eq!(bytes, 2 * 300 * 32, "{lang}: the matter is heard: {text}");
        assert_eq!(asked, 1, "{lang}");
    }
}

/// The same opening again, whole or with a few words changed, is still not heard.
#[tokio::test]
async fn replay_errand_the_same_opening_again_is_not_heard_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, first, again) in [
        ("es", "Hola, soy un asistente de IA y llamo de parte de Sam.", "Hola, soy un asistente de IA y llamo de parte de Sam."),
        ("en", "Hello, this is an AI assistant calling on behalf of Sam. I would like to know whether a table can be booked for Thursday at half past ten, and what it costs.",
            "Hello, this is an AI assistant calling for Sam. I would like to know if a table can be booked for Thursday at half past ten, and what it would cost."),
        // As it went on a real call: the request alone, without the introduction.
        ("sv", "Hej, det här är en AI-assistent som ringer å Sams vägnar. Jag skulle vilja höra om det går att boka en aktivitet den 4 januari klockan 16:00 i en timme, och vad det skulle kosta.",
            "Jag skulle vilja boka en aktivitet för Sam den 4 januari klockan 16:00 i en timme."),
        ("ja", "お忙しいところ失礼いたします。Samの代わりにお電話しているAIアシスタントです。明日の午後二時から一時間、予約をお願いできますでしょうか。",
            "Samの代わりにお電話しておりますAIアシスタントです。明日の午後二時から一時間の予約をお願いできますか。"),
        ("zh", "您好，我是 AI 助理，替Sam打這通電話。我想預約後天下午三點半的座位。", "你好，我是AI助理，幫Sam打這通電話。我想預約後天下午三點半的位子。"),
        ("ru", "Здравствуйте, это ИИ-ассистент, звоню по поручению Sam. Можно ли забронировать стол на завтра на десять тридцать?",
            "Здравствуйте, это ИИ-ассистент, я звоню по поручению Sam. Можно забронировать стол на завтра на десять тридцать?"),
    ] {
        let mut next = vec![];
        // The words come after their audio, a few at a time.
        for piece in again.split_inclusive([',', '.', '。', '，', '、']) {
            next.extend([Step::Send(model_audio(200)), Step::Send(out_text(piece))]);
        }
        next.push(Step::Send(turn_complete()));
        let (bytes, text, asked) = opening_then(&format!("again-{lang}"), "Hello!", first, next).await;
        assert_eq!(bytes, 300 * 32, "{lang}: once: {text}");
        assert_eq!(asked, 1, "{lang}");
    }
}

/// The opening again with something new at its end: the new part is heard, and
/// not the whole opening once more.
#[tokio::test]
async fn replay_errand_what_is_new_after_a_repeated_opening_is_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    let first = "Hello, this is an AI assistant calling on behalf of Sam. I would like to book a table for Thursday at half past ten.";
    let mut next = vec![];
    for piece in ["Hello, this is an AI assistant", " calling on behalf of Sam.", " I would like to book", " a table for Thursday", " at half past ten."] {
        next.extend([Step::Send(model_audio(1000)), Step::Send(out_text(piece))]);
    }
    for piece in [" Do you also have", " wheelchair access", " near the entrance?"] {
        next.extend([Step::Send(model_audio(1000)), Step::Send(out_text(piece))]);
    }
    next.push(Step::Send(turn_complete()));
    let (bytes, text, _) = opening_then("again-new", "Hello!", first, next).await;
    let next_ms = (bytes / 32).saturating_sub(300);
    assert!((3000..=5500).contains(&next_ms), "{next_ms} ms of the second turn heard: {text}");
    assert!(text.contains("wheelchair access"), "{text}");
    assert_eq!(text.matches("this is an AI assistant").count(), 1, "{text}");
}

/// The matter goes out as soon as its first words are in, with the turn still
/// under way.
#[tokio::test]
async fn replay_errand_the_matter_does_not_wait_for_its_turn_to_end() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "matter-now";
    let (root, store) = redial_errand(id);
    let (go_on, wait) = tokio::sync::oneshot::channel();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Buenas tardes.")), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text("Hola, soy un asistente de IA y llamo de parte de Sam.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(model_audio(300)), Step::Send(out_text("Quisiera reservar")),
        Step::AwaitSignal(wait),
        Step::Send(model_audio(300)), Step::Send(out_text(" una mesa para mañana.")), Step::Send(turn_complete()),
        Step::Pause(400), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    let audio = call.downlink.clone();
    let heard = tokio::time::timeout(Duration::from_secs(20), async {
        while audio.load(Ordering::Relaxed) < 600 * 32 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }).await.is_ok();
    let _ = go_on.send(());
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(heard, "held until the turn was over");
    assert_eq!(audio.load(Ordering::Relaxed), 900 * 32);
    drop(fake);
}

/// Their words come in just as the model answers them: the answer is heard, and
/// not asked for a second time.
#[tokio::test]
async fn replay_errand_an_answer_right_after_the_opening_is_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (bytes, text, asked) = opening_then(
        "answer-now", "Hello.", "Hello, do you have a table for two on Friday?",
        vec![
            Step::Send(model_audio(300)), Step::Send(in_text("Yes, for what time?")),
            Step::Send(out_text("At seven, please.")), Step::Send(turn_complete()),
        ],
    ).await;
    assert_eq!(bytes, 2 * 300 * 32, "{text}");
    assert_eq!(asked, 1);
    assert!(text.contains("At seven"), "{text}");
}

/// What answered was a recording after all: its words come in while the model's
/// next turn is looked at, and nothing of that turn is said into it.
#[tokio::test]
async fn replay_errand_nothing_more_is_said_into_a_recording() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (bytes, text, _) = opening_then(
        "matter-voicemail", "Hello.", "Hello, this is an AI assistant calling on behalf of Sam.",
        vec![
            Step::Send(model_audio(300)), Step::Send(in_text("Please leave a message after the tone.")),
            Step::Send(out_text("I would like to book a table for Friday.")), Step::Send(turn_complete()),
        ],
    ).await;
    assert_eq!(bytes, 300 * 32, "{text}");
}
/// They cut in while the turn after the opening is looked at: it is gone, and
/// the answer to them is heard.
#[tokio::test]
async fn replay_errand_a_cut_in_over_the_turn_after_the_opening_is_answered() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (bytes, text, asked) = opening_then(
        "matter-cut", "Hello.", "Hello, this is an AI assistant calling on behalf of Sam.",
        vec![
            Step::Send(model_audio(500)), Step::Send(json!({"serverContent": {"interrupted": true}})), Step::Send(turn_complete()),
            Step::Send(in_text("Yes, what is it about?")),
            Step::Send(model_audio(300)), Step::Send(out_text("I would like to book a table for Friday at seven.")), Step::Send(turn_complete()),
        ],
    ).await;
    assert_eq!(bytes, 2 * 300 * 32, "{text}");
    assert!(text.contains("table for Friday"), "{text}");
    assert_eq!(asked, 1);
}

/// A function called in the turn after the opening: what the turn said before
/// it goes out first, and the call is answered.
#[tokio::test]
async fn replay_errand_a_function_called_right_after_the_opening_is_answered() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "matter-tool";
    let (root, store) = redial_errand(id);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text("Hello, this is an AI assistant calling on behalf of Sam.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(model_audio(300)), Step::Send(ask_owner("a1", "Is Friday all right?")),
        Step::Await("toolResponse", 1), Step::Pause(200), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    let audio = call.downlink.clone();
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(fake.count(0, "toolResponse"), 1);
    assert_eq!(audio.load(Ordering::Relaxed), 2 * 300 * 32);
}

/// Their voice is heard before any words of the turn after the opening are in:
/// that turn may be the matter, and is not held any longer.
#[tokio::test]
async fn replay_errand_their_voice_lets_the_turn_after_the_opening_go() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "matter-voice";
    let (root, store) = redial_errand(id);
    let (go_on, wait) = tokio::sync::oneshot::channel();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text("Hello, this is an AI assistant calling on behalf of Sam.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(model_audio(300)), Step::AwaitSignal(wait),
        Step::Send(out_text("I would like to book a table.")), Step::Send(turn_complete()), Step::Pause(200), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    let audio = call.downlink.clone();
    // setupComplete, theirs, three of the opening, the held audio.
    assert!(wait_until(|| fake.sent() >= 6).await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    let held = audio.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    let heard = tokio::time::timeout(Duration::from_secs(20), async {
        while audio.load(Ordering::Relaxed) < 600 * 32 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }).await.is_ok();
    let _ = go_on.send(());
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(held, 300 * 32, "looked at until its words or theirs come");
    assert!(heard);
}
/// [redial_errand] with a day and a time to book, as the owner's app hands it over.
/// `offers`: a reply to them waits for an offer to be handed over ([offer_hold]).
fn dated_errand(id: &str, day: &str, at: &str, offers: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = redial_errand(id);
    let task = format!("Call them and book for {day} at {at}, one hour, under the name Sam.");
    let mut b = crate::errands::universal::prepare(None, &task, &task, "Sam", "", "Sam");
    b.only_asks = !offers;
    crate::errands::replay_set_brief(&store, id, b);
    (root, store)
}

fn own_turn(said: &str) -> Vec<Step> {
    vec![Step::Send(model_audio(300)), Step::Send(out_text(said)), Step::Send(turn_complete())]
}

/// Real calls: the opening said everything, and ~0.5 s later the model said it
/// once more in other words, then thanked them and said goodbye, all before the
/// shop had said a word. The shop took it for the end. Only the opening is heard,
/// the call is not ended, and their answer is answered.
#[tokio::test]
async fn replay_errand_one_opening_and_no_goodbye_before_they_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, day, at, first, again, bye) in [
        ("en", "2027-01-04", "14:00", "Hello, this is an AI assistant calling on behalf of Sam. I would like to book an activity for Monday, January 4th, at two o'clock in the afternoon for one hour, under the name Sam.",
            "I'm calling to find out if it's possible to book an activity for Monday, January 4th, at two o'clock in the afternoon for one hour, under the name Sam, and to check how much that would cost.", "Thank you for your help, goodbye."),
        ("hr", "2027-01-04", "11:00", "Pozdrav, ja sam AI asistent koji zove u ime Sama. Htio bih rezervirati termin za ponedjeljak, 4. siječnja 2027. u jedanaest sati ujutro na sat vremena, na ime Sam.",
            "Želio bih provjeriti dostupnost termina za ponedjeljak, 4. siječnja 2027. u jedanaest sati ujutro, u trajanju od sat vremena, na ime Sam.", "Hvala na pomoći i doviđenja."),
        // The day and the time all in words.
        ("ru", "2026-12-31", "15:30", "Здравствуйте, это ИИ-ассистент, звоню по поручению Sam. Я хочу узнать, можно ли забронировать мероприятие на четверг тридцать первое декабря в пятнадцать тридцать, на один час, и сколько это будет стоить.",
            "Меня интересует экскурсия, я хочу забронировать её на четверг, тридцать первое декабря, на пятнадцать тридцать, ровно на один час на имя Sam.", "Спасибо, до свидания."),
        ("pl", "2027-01-04", "15:30", "Dzień dobry. Halo, to asystent AI dzwoniący w imieniu Sama. Chciałbym dokonać rezerwacji na poniedziałek, czwartego stycznia dwa tysiące dwudziestego siódmego roku, na godzinę piętnastą trzydzieści, na czas jednej godziny.",
            "Chciałbym zarezerwować termin na poniedziałek, 4 stycznia, na godzinę 15:30, na jedną godzinę, na nazwisko Sam.", "Dziękuję, do widzenia."),
        ("es", "2027-01-04", "16:00", "Hola, soy Sam. Llamo para reservar una cita de una hora en el taller para el lunes cuatro de enero a las cuatro de la tarde.",
            "Como le decía, me gustaría saber si es posible reservar una cita de una hora para el lunes cuatro de enero a las cuatro de la tarde para Sam.", "Muchas gracias, hasta luego."),
        ("ka", "2026-12-31", "10:30", "გამარჯობა, ეს არის სამი. მინდა მაგიდის დაჯავშნა ხუთშაბათს, 31 დეკემბერს, 10 საათსა და 30 წუთზე, ერთი საათით.",
            "ძალიან კარგი. კიდევ ერთხელ დავაზუსტებ, რომ მინდა მაგიდის დაჯავშნა ხუთშაბათს, 31 დეკემბერს, 10 საათსა და 30 წუთზე.", "მადლობა ინფორმაციისთვის. დროებით."),
        ("my", "2026-12-31", "10:30", "ဟလို၊ Sam ပြောနေတာပါ။ ကျွန်တော် ရေပိုက်သမားကို ကြာသပတေးနေ့၊ ဒီဇင်ဘာလ ၃၁ ရက် မနက် ၁၀ နာရီခွဲအတွက် တစ်နာရီစာ ငှားချင်လို့ ဖုန်းဆက်တာပါ။",
            "ကျွန်တော် ပြောခဲ့တဲ့ အချိန်အတိုင်း ကြာသပတေးနေ့ ဒီဇင်ဘာလ ၃၁ ရက် မနက် ၁၀ နာရီခွဲအတွက် တစ်နာရီစာ ငှားချင်တာပါ။", "ကျေးဇူးတင်ပါတယ်။ နှုတ်ဆက်ခဲ့ပါတယ်။"),
        ("ar", "2027-01-03", "11:00", "مرحبًا، أنا مساعد ذكاء اصطناعي أتصل نيابةً عن Sam. أود حجز نشاط ليوم الأحد، 3 يناير 2027، الساعة 11:00 صباحًا لمدة ساعة.",
            "هل يمكنكم إخباري إن كان الموعد متاحًا يوم الأحد 3 يناير الساعة الحادية عشرة، وكم التكلفة؟", "شكرًا لكم، مع السلامة."),
        ("he", "2026-12-31", "10:30", "שלום, מדבר סם. אני מתקשר כדי לקבוע תור לתיקון ליום חמישי, ה-31 בדצמבר, בשעה עשר וחצי.",
            "אני רוצה לדעת אם אפשר לקבוע תור לתיקון ליום חמישי, ה-31 בדצמבר, בשעה עשר וחצי.", "תודה רבה, להתראות."),
        ("ja", "2027-01-01", "14:00", "お忙しいところ失礼いたします。Samの代わりにお電話しているAIアシスタントです。二千二十七年一月一日金曜日の十四時から一時間、Samという名前で予約が可能か伺いたくお電話いたしました。",
            "一月一日の十四時に空きがあるか、料金とあわせて教えていただけますでしょうか。", "ありがとうございました。失礼いたします。"),
        ("yue", "2027-01-04", "15:30", "你好，我是AI 助理，替Sam打這通電話。我想幫佢訂位，時間係2027年1月4號星期一，下晝三點半，預訂一個鐘。",
            "我頭先提到想預訂2027年1月4號星期一，下晝三點半，訂一個鐘，用Sam個名。", "唔該晒，拜拜。"),
        // Something else entirely, and still nobody has answered.
        ("fr", "2026-12-30", "11:00", "Bonjour, je suis un assistant IA et j'appelle de la part de Sam. Je souhaiterais savoir s'il est possible de réserver une activité pour le mercredi 30 décembre à 11 heures pour une durée d'une heure.",
            "Je n'ai pas cette information précise. Je vais transmettre la question.", "Merci beaucoup, au revoir."),
    ] {
        let id = format!("one-opening-{lang}");
        let (root, store) = dated_errand(&id, day, at, false);
        let mut steps = vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("Hello!")), Step::Await("clientContent", 1),
        ];
        for said in [first, again, bye] {
            steps.extend(own_turn(said));
            steps.push(Step::Pause(100));
        }
        let (quiet, looked) = tokio::sync::oneshot::channel();
        let (go_on, wait) = tokio::sync::oneshot::channel();
        steps.extend([Step::Sync(quiet), Step::AwaitSignal(wait), Step::Send(in_text("Yes, how many people?"))]);
        steps.extend(own_turn("Two people."));
        steps.push(Step::Pause(60_000));
        let fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, &id) });
        let _ = looked.await;
        let before = call.downlink.load(Ordering::Relaxed);
        // Longer than a goodbye's own wait: the call is still on.
        tokio::time::sleep(Duration::from_millis(3500)).await;
        let on = !call.task.is_finished();
        let _ = go_on.send(());
        let answered = tokio::time::timeout(Duration::from_secs(5), async {
            while call.downlink.load(Ordering::Relaxed) < before + 300 * 32 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.is_ok();
        let asked = fake.of(0, "clientContent").iter().filter(|m| m["clientContent"]["turnComplete"] == true).count();
        let (_, forced) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(before, 300 * 32, "{lang}: one opening");
        assert!(on && !forced, "{lang}: no goodbye before they answer");
        assert!(answered, "{lang}: their answer is answered");
        assert_eq!(asked, 1, "{lang}");
    }
}

/// The opening came in pieces: each one is heard until the matter is out, and
/// nothing the model adds after that is.
#[tokio::test]
async fn replay_errand_an_opening_in_pieces_is_heard_whole_and_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, day, at, heard, not_heard) in [
        ("ms", "2027-01-02", "11:00", vec!["Hello, this is", " an AI assistant calling on behalf of Sam. Saya ingin membuat tempahan untuk hari Sabtu, 2 Januari 2027 jam 11 pagi untuk satu jam."],
            vec!["Saya ingin tahu sama ada tempahan boleh dibuat pada 2 Januari jam 11 pagi.", "Terima kasih, selamat tinggal."]),
        ("bn", "2027-01-05", "11:00", vec!["ওয়ালাইকুম আসসালাম।", "আমি স্যামের পক্ষ থেকে একটি এআই অ্যাসিস্ট্যান্ট। আমি মঙ্গলবার, ৫ই জানুয়ারি, ২০২৭ সালের সকাল ১১টায় একটি টেবিল বুক করতে চাই।"],
            vec!["মঙ্গলবার ৫ই জানুয়ারি সকাল ১১টায় টেবিল পাওয়া যাবে কি?", "ধন্যবাদ, বিদায়।"]),
        ("fi", "2026-12-31", "11:00", vec!["Hei, tämä", " on tekoälyavustaja, joka soittaa Samin puolesta. Haluaisin varata aktiviteetin torstaiksi 31. joulukuuta kello yksitoista tunnin ajaksi."],
            vec!["Onko torstaina 31. joulukuuta kello yksitoista vapaata?", "Kiitos, näkemiin."]),
        // Who is calling, then the wish, then its day.
        ("de", "2027-01-04", "10:30", vec!["Guten Tag, hier ist ein KI-Assistent, ich rufe im Auftrag von Sam an.", "Ich würde gerne einen Tisch reservieren.", "Und zwar für Montag, den 4. Januar, um halb elf."],
            vec!["Ich wollte fragen, ob am Montag, den 4. Januar, um halb elf noch etwas frei ist.", "Vielen Dank, auf Wiederhören."]),
        // The wish without its day is not all of it.
        ("nb", "2027-01-04", "14:00", vec!["Hei, dette er en AI-assistent som ringer på vegne av Sam. Jeg vil gjerne høre om det er mulig å booke en time, og hva det vil koste.",
            "Jeg ønsker å booke en time på søndag 4. januar klokken 14:00 av en times varighet."], vec!["Jeg vil gjerne vite om 4. januar klokken 14:00 er ledig.", "Takk for hjelpen, ha det bra."]),
    ] {
        let id = format!("pieces-{lang}");
        let (root, store) = dated_errand(&id, day, at, false);
        let mut steps = vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("Hello!")), Step::Await("clientContent", 1),
        ];
        for said in heard.iter().chain(&not_heard) {
            steps.extend(own_turn(said));
            steps.push(Step::Pause(100));
        }
        steps.extend([Step::Pause(300), Step::Close]);
        let fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, &id) });
        let audio = call.downlink.clone();
        let (reason, _) = call.end().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(audio.load(Ordering::Relaxed), heard.len() as u64 * 300 * 32, "{lang}");
        assert_ne!(reason.unwrap(), SessionEndReason::Goodbye, "{lang}");
        drop(fake);
    }
}

/// A goodbye the model adds before they have answered is not heard and ends
/// nothing, even when the opening has not said the matter yet.
#[tokio::test]
async fn replay_errand_a_goodbye_right_after_a_bare_introduction_ends_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "bare-bye";
    let (root, store) = dated_errand(id, "2027-01-04", "14:00", false);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello!")), Step::Await("clientContent", 1),
    ];
    steps.extend(own_turn("Hello, this is an AI assistant calling on behalf of Sam."));
    steps.push(Step::Pause(100));
    steps.extend(own_turn("Goodbye."));
    steps.push(Step::Pause(60_000));
    let fake = Fake::start(vec![steps]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    tokio::time::sleep(Duration::from_millis(4000)).await;
    let on = !call.task.is_finished();
    let bytes = call.downlink.load(Ordering::Relaxed);
    let (_, forced) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(on && !forced);
    assert_eq!(bytes, 300 * 32);
    drop(fake);
}

/// Real calls: the transcript of how they picked up came in after the opening's
/// first audio. It was taken for their answer to the opening: the next turn
/// was no longer looked at, and the model was told to hand over an offer
/// nobody had made, and opened once more.
#[tokio::test]
async fn replay_errand_late_words_of_the_pickup_are_no_answer_to_the_opening() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "late-pickup";
    let (root, store) = dated_errand(id, "2026-12-30", "10:30", true);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(in_text("Guten Tag, Sportpark, womit kann ich Ihnen helfen?")),
        Step::Send(out_text("Guten Tag, hier ist ein KI-Assistent, ich rufe im Auftrag von Sam an. Ich würde gerne einen Termin für Mittwoch, den 30. Dezember 2026, um zehn Uhr dreißig buchen.")),
        Step::Send(turn_complete()), Step::Pause(100),
    ];
    steps.extend(own_turn("Ich wollte fragen, ob am Mittwoch, den 30. Dezember, um zehn Uhr dreißig etwas frei ist und was es kostet."));
    steps.push(Step::Pause(60_000));
    let fake = Fake::start(vec![steps]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    call.say(caller_turn(900));
    assert!(wait_until(|| fake.sent() >= 8).await, "all of it was sent");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let bytes = call.downlink.load(Ordering::Relaxed);
    let asked: Vec<String> = client_texts(&fake, 0);
    let _ = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(bytes, 300 * 32);
    assert_eq!(asked.len(), 1, "only the cue: {asked:?}");
}

/// They begin to answer while the opening is being said again: what is left of
/// that turn does not come out over them, and the answer to them is heard.
#[tokio::test]
async fn replay_errand_a_dropped_opening_stays_dropped_when_they_begin_to_talk() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "again-voice";
    let (root, store) = dated_errand(id, "2027-01-04", "14:00", false);
    let (go_on, wait) = tokio::sync::oneshot::channel();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello!")), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text("Hello, this is Sam. I'd like to book a table for Monday, January 4th at two in the afternoon.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(model_audio(300)), Step::Send(out_text("I wanted to ask whether Monday")),
        Step::AwaitSignal(wait),
        Step::Send(model_audio(300)), Step::Send(out_text(" at two is free.")),
        Step::Send(json!({"serverContent": {"interrupted": true}})), Step::Send(turn_complete()),
        Step::Send(in_text("Yes, for how many?")),
        Step::Send(model_audio(300)), Step::Send(out_text("For two.")), Step::Send(turn_complete()),
        Step::Pause(400), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    let audio = call.downlink.clone();
    assert!(wait_until(|| fake.sent() >= 7).await);
    call.say(caller_turn(600));
    tokio::time::sleep(Duration::from_millis(900)).await;
    let _ = go_on.send(());
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(audio.load(Ordering::Relaxed), 2 * 300 * 32, "the opening and the answer");
}

/// Nobody answers the opening: what the model adds is not heard, and the line's
/// own reminder still comes in time and is.
#[tokio::test]
async fn replay_errand_the_reminder_on_a_quiet_line_is_heard_after_one_opening() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "quiet-shop";
    let (root, store) = dated_errand(id, "2027-01-04", "14:00", false);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello!")), Step::Await("clientContent", 1),
    ];
    steps.extend(own_turn("Hello, this is Sam. I'd like to book a table for Monday, January 4th at two in the afternoon."));
    steps.push(Step::Pause(100));
    steps.extend(own_turn("I wanted to ask whether January 4th at two is free."));
    steps.push(Step::Await("clientContent", 2));
    steps.extend(own_turn("Hello, are you still there?"));
    steps.push(Step::Pause(60_000));
    let fake = Fake::start(vec![steps]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    assert!(wait_until(|| fake.sent() >= 8).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = call.downlink.load(Ordering::Relaxed);
    let t0 = tokio::time::Instant::now();
    let heard = tokio::time::timeout(Duration::from_secs(40), async {
        while call.downlink.load(Ordering::Relaxed) < before + 300 * 32 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.is_ok();
    let took = t0.elapsed();
    let _ = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(before, 300 * 32);
    assert!(heard, "the reminder is heard");
    eprintln!("REPLAY quiet_shop reminder after {took:?}");
}
/// Real calls: "I'll…" was still queued when the model called ask_owner, and was
/// not played; after the answer it went on in the same turn and was heard
/// whole. The record keeps what was heard: it had one word in ten of that
/// reply (31 of 136 calls), as if the AI had said nothing.
#[tokio::test]
async fn replay_errand_what_comes_after_a_function_stays_in_the_record() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "record-whole";
    let (root, store) = dated_errand(id, "2027-01-04", "14:00", false);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Await("clientContent", 1),
    ];
    steps.extend(own_turn("Hello, this is Sam. I'd like to book a table for Monday, January 4th at two in the afternoon."));
    steps.extend([
        Step::Send(in_text("Sure, how many people?")),
        Step::Send(model_audio(1000)), Step::Send(out_text("Let me")), Step::Send(ask_owner("a1", "How many people?")),
        Step::Await("toolResponse", 1),
        Step::Send(model_audio(2000)), Step::Send(out_text(" think about that part again and I will tell you how many we are.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(in_text("All right.")),
    ]);
    steps.extend(own_turn("Thank you."));
    steps.extend([Step::Pause(300), Step::Close]);
    let fake = Fake::start(vec![steps]).await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    let call = Call::start(Opts { callback: true, server_vad: true, hold_queue: true, transcript: Some(transcript.clone()), ..errand_opts(&store, id) });
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    let text = merge_dialogue_fragments(&transcript.lock().unwrap());
    assert!(text.contains("I will tell you how many we are"), "{text}");
    drop(fake);
}
/// The same after check_proposal. A clinic had booked, the AI said at length that it
/// still has to be confirmed, and the record had "thank you" (heard_share=0.05).
#[tokio::test]
async fn replay_errand_what_comes_after_check_proposal_stays_in_the_record() {
    let _one = ONE_AT_A_TIME.lock().await;
    let id = "record-offer";
    let (root, store) = dated_errand(id, "2027-01-01", "14:00", false);
    let mut steps = vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Await("clientContent", 1),
    ];
    steps.extend(own_turn("Hello, this is Sam. I'd like to book a table for Friday, January 1st at two in the afternoon."));
    let offer = json!({"action": "book", "time_local": "2027-01-02T14:00", "currency_explicit": false, "includes_all_fees": true, "clarifying_with_callee": false});
    steps.extend([
        Step::Send(in_text("You are down for the 2nd at two.")),
        Step::Send(model_audio(1000)), Step::Send(out_text("Thank")), Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, offer)),
        Step::Await("toolResponse", 1),
        Step::Send(model_audio(2000)), Step::Send(out_text(" you, and it still has to be confirmed before it counts.")),
        Step::Send(turn_complete()), Step::Pause(100),
        Step::Send(in_text("All right.")),
    ]);
    steps.extend(own_turn("Thank you."));
    steps.extend([Step::Pause(300), Step::Close]);
    let fake = Fake::start(vec![steps]).await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    let call = Call::start(Opts { callback: true, server_vad: true, hold_queue: true, transcript: Some(transcript.clone()), ..errand_opts(&store, id) });
    let _ = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    let text = merge_dialogue_fragments(&transcript.lock().unwrap());
    assert!(text.contains("still has to be confirmed before it counts"), "{text}");
    drop(fake);
}
#[tokio::test]
async fn replay_errand_pickup_no_cue_over_pending_audio_or_menu() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (id, heard, pending) in [
        ("early-output", "Hola", true),
        ("voice-menu", "For English, press 1. For Spanish, press 2.", false),
    ] {
        let (root, store) = redial_errand(id);
        let mut steps = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(heard))];
        if pending {
            steps.push(Step::Send(out_text("Hola, ¿hay sitio?")));
        }
        steps.extend([Step::Pause(1200), Step::Send(model_audio(300)), Step::Send(turn_complete()), Step::Close]);
        let fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
        let (result, _) = call.end().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(fake.count(0, "clientContent"), 0, "{id}");
    }
}

#[tokio::test]
async fn replay_errand_shop_answers_before_opening_turn_complete() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("quick-answer");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Await("clientContent", 1),
        Step::Send(model_audio(300)), Step::Send(out_text("Is there a table available?")),
        Step::Send(in_text("Yes, for what time?")), Step::Send(turn_complete()),
        Step::Send(model_audio(300)), Step::Send(out_text("For seven please.")),
        Step::Send(turn_complete()), Step::Pause(500), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "quick-answer") });
    let audio = call.downlink.clone();
    let (result, _) = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        fake.of(0, "clientContent").iter().filter(|m| m["clientContent"]["turnComplete"] == true).count(),
        1
    );
    assert_eq!(audio.load(Ordering::Relaxed), 600 * 32);
}

#[tokio::test]
async fn replay_errand_soft_conversation_is_not_a_silent_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = saved_errand("soft-speaking", true);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Send(model_audio(300)),
        Step::Send(out_text("Is there a table available?")), Step::Send(turn_complete()),
        Step::Send(in_text("Would Friday work?")),
        Step::Send(model_audio(300)), Step::Send(out_text("Let me check.")), Step::Send(turn_complete()),
    ]]).await;
    let opts = errand_opts(&store, "soft-speaking");
    let hooks = opts.errand.clone().unwrap();
    let call = Call::start(Opts { callback: true, server_vad: true, ..opts });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await);
    let _ticket = hooks.ask_send(&json!({"question": "Friday?"}), Duration::from_secs(40)).unwrap();
    assert!(hooks.question_open());
    fast_clock();
    tokio::time::sleep(Duration::from_secs(LIVE_NO_CALLER_VOICE_SECS + 1)).await;
    assert!(!call.task.is_finished());
    let (result, forced) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(result.unwrap(), SessionEndReason::Cancelled);
    assert!(!forced);
    assert_eq!(fake.count(0, "clientContent"), 0);
}

#[tokio::test]
async fn replay_errand_a_menu_does_not_return_after_a_person_answers() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("menu-transfer");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("For English, press 1. For Spanish, press 2.")),
        Step::Pause(1100), Step::Send(in_text("Hello, how may I help you?")),
        Step::Send(model_audio(300)), Step::Send(out_text("Do you have tables available?")),
        Step::Send(turn_complete()), Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("How many guests?")), Step::Send(turn_complete()),
        Step::Pause(4800), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, lang_plan: en_plan(&[]), ..errand_opts(&store, "menu-transfer") });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    assert_eq!(fake.count(0, "clientContent"), 0);
    tokio::time::sleep(Duration::from_millis(700)).await;
    call.say(caller_turn(600));
    let (result, _) = call.end_within(Duration::from_secs(9)).await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(result.is_ok(), "{result:?}");
    let sent = fake.of(0, "clientContent");
    assert_eq!(sent.len(), 1);
    assert!(cc_text(&sent[0]).contains("Continue the request without another greeting"));
}

#[tokio::test]
async fn replay_errand_ai_goodbye_after_a_soft_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    for follow_up in [false, true] {
        reset_refused_flags();
        let (root, store) = redial_errand("soft-goodbye");
        // Transcripts without any local activityStart/End. The previous
        // question is answered, but a new one still needs the line.
        let mut steps = vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("Hello.")), Step::Send(model_audio(300)),
            Step::Send(out_text("Are there any tables?")), Step::Send(turn_complete()),
            Step::Pause(650), Step::Send(in_text("No, we are fully booked.")),
            Step::Send(model_audio(400)), Step::Send(out_text("Okay, goodbye!")),
        ];
        if follow_up {
            steps.push(Step::Send(out_text(" Oh wait, which day suits you best?")));
        }
        steps.extend([Step::Send(turn_complete()), Step::Pause(6500)]);
        let fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "soft-goodbye") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 700 * 32).await);
        if follow_up {
            tokio::time::sleep(Duration::from_millis(3400)).await;
            assert!(!call.task.is_finished());
            let (_, force) = call.hang_up().await;
            assert!(!force);
        } else {
            let (result, force) = call.end_within(Duration::from_secs(4)).await;
            assert_eq!(result.unwrap(), SessionEndReason::Goodbye);
            assert!(force);
        }
        assert_eq!(
            fake.of(0, "clientContent").iter().filter(|m| m["clientContent"]["turnComplete"] == true).count(),
            0
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[tokio::test]
async fn replay_errand_callee_goodbye_does_not_stack_two_waits() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("shop-bye");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello.")), Step::Send(model_audio(300)),
        Step::Send(out_text("Do you have a table?")), Step::Send(turn_complete()),
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("No, goodbye.")), Step::Pause(6000),
    ]]).await;
    let call = Call::start(Opts { callback: true, ..errand_opts(&store, "shop-bye") });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") > 0).await);
    let (result, force) = call.end_within(Duration::from_millis(2800)).await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(result.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// Both have said goodbye: the call is ours to end, in a language whose goodbye is a
/// greeting too. More words of theirs than that keep the line.
#[tokio::test]
async fn replay_errand_a_goodbye_answered_with_one_ends_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (theirs, ends) in [("ค่ะ ขอบคุณเช่นกันค่ะ สวัสดีค่ะ", true), ("เดี๋ยวก่อนค่ะ พักที่โรงแรมไหนคะ", false), ("เราต้องเปลี่ยนเวลาค่ะ สวัสดีค่ะ", false), ("ใบเสร็จชื่อผิดค่ะ สวัสดีค่ะ", false)] {
        reset_refused_flags();
        let (root, store) = redial_errand("thai-bye");
        let mut steps = vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("สวัสดีค่ะ ร้านสวัสดีทัวร์ค่ะ")), Step::Send(model_audio(300)),
            Step::Send(out_text("อยากจองกิจกรรมพรุ่งนี้ค่ะ ได้ไหมคะ")), Step::Send(turn_complete()),
            Step::Send(in_text("ลองเช็คกับคุณแซมอีกทีนะคะ ว่าอยากทำกิจกรรมอะไร")), Step::Send(model_audio(300)),
            Step::Send(out_text("ค่ะ ขอบคุณค่ะ สวัสดีค่ะ")), Step::Send(turn_complete()),
        ];
        // The model answers each goodbye with one more, as long as the line is open.
        for _ in 0..if ends { 5 } else { 1 } {
            steps.extend([Step::Pause(80), Step::Send(in_text(theirs)), Step::Pause(400), Step::Send(model_audio(300))]);
            steps.extend([Step::Send(out_text(if ends { "ขอบคุณค่ะ สวัสดีค่ะ" } else { "ขอโทษค่ะ พักที่โรงแรมริเวอร์ค่ะ" })), Step::Send(turn_complete())]);
        }
        steps.push(Step::Pause(9000));
        let _fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "thai-bye") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await, "{theirs}");
        if ends {
            let played = call.downlink.clone();
            let (result, force) = call.end_within(Duration::from_millis(2500)).await;
            assert_eq!((result.unwrap(), force), (SessionEndReason::Goodbye, true), "{theirs}");
            assert!(played.load(Ordering::Relaxed) < 900 * 32, "no goodbye after theirs");
        } else {
            tokio::time::sleep(Duration::from_millis(3500)).await;
            if call.task.is_finished() {
                panic!("{theirs}: {:?}", call.end_within(WAIT).await);
            }
            call.hang_up().await;
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn an_errand_is_over_after_two_goodbyes_unless_they_talk() {
    use super::errand_is_over;
    assert!(!errand_is_over(0, true, false) && errand_is_over(1, true, false) && !errand_is_over(1, true, true), "they may have more to say");
    assert!(errand_is_over(2, true, false) && !errand_is_over(2, true, true) && !errand_is_over(2, false, false), "our words are played first");
}

#[tokio::test]
async fn replay_errand_unanswered_soft_question_resumes_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("soft-question");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Bonjour.")), Step::Send(model_audio(300)),
        Step::Send(out_text("Bonjour, vous avez une table ?")), Step::Send(turn_complete()),
        Step::Send(json!({"serverContent": {"inputTranscription": {"text": "Pour combien de personnes ?", "finished": true}}})),
        Step::Send(turn_complete()), Step::Pause(5800), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "soft-question") });
    let (result, _) = call.end_within(Duration::from_secs(10)).await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(result.is_ok(), "{result:?}");
    let sent = fake.of(0, "clientContent");
    assert_eq!(sent.len(), 1);
    assert!(cc_text(&sent[0]).contains("Continue the request without another greeting"));
}

#[tokio::test]
async fn replay_errand_unanswered_turn_resumes_once_without_opening_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (root, store) = redial_errand("missed-turn");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Bonjour.")), Step::Send(model_audio(300)),
        Step::Send(out_text("Bonjour, vous avez une table ?")), Step::Send(turn_complete()),
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("Pour combien de personnes ?")), Step::Send(turn_complete()),
        Step::Await("clientContent", 1), Step::Pause(3000), Step::Close,
    ]]).await;
    let call = Call::start(Opts { callback: true, ..errand_opts(&store, "missed-turn") });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    call.say(caller_turn(600));
    let (result, _) = call.end_within(Duration::from_secs(10)).await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(result.is_ok(), "{result:?}");
    let sent = fake.of(0, "clientContent");
    assert_eq!(sent.len(), 1);
    assert!(cc_text(&sent[0]).contains("Continue the request without another greeting"));
}

#[tokio::test]
async fn replay_errand_soft_question_after_ai_goodbye_cancels_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    for during_closing in [false, true] {
        reset_refused_flags();
        let (root, store) = redial_errand("soft-post-arm");
        let mut steps = vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("Hello.")), Step::Send(model_audio(300)),
            Step::Send(out_text("Table for two at seven please.")), Step::Send(turn_complete()),
            Step::Send(in_text("Seven for two is reserved.")),
            Step::Send(model_audio(300)), Step::Send(out_text("Thank you, goodbye!")),
        ];
        if during_closing {
            steps.extend([
                Step::Send(in_text("Wait, could I get your phone number?")),
                Step::Send(turn_complete()),
            ]);
        } else {
            steps.extend([
                Step::Send(turn_complete()),
                Step::Pause(80),
                Step::Send(in_text("Wait, could I get your phone number?")),
            ]);
        }
        steps.extend([
            Step::Pause(450),
            Step::Send(model_audio(300)), Step::Send(out_text("Sure, it is 0912-345-678.")),
            Step::Send(turn_complete()),
            Step::Pause(6500),
        ]);
        let fake = Fake::start(vec![steps]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "soft-post-arm") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 900 * 32).await, "during={during_closing}");
        tokio::time::sleep(Duration::from_millis(2400)).await;
        assert!(!call.task.is_finished(), "during={during_closing}: a soft follow-up question after our closing must keep the call");
        let (_, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(!force);
        assert_eq!(
            fake.of(0, "clientContent").iter().filter(|m| m["clientContent"]["turnComplete"] == true).count(),
            0
        );
    }
}

#[tokio::test]
async fn replay_errand_mid_call_switch_to_unlisted_language_still_closes() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("switch-other-bye", false);
    let script = crate::errands::replay_script(&store, "+14165550100", "tw").await;
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("שלום, מדברים מהמסעדה, במה אפשר לעזור היום?")),
        Step::Send(model_audio(300)),
        Step::Send(out_text("שלום, אפשר להזמין שולחן לשניים בשבע?")),
        Step::Send(turn_complete()),
        Step::Send(in_text("כן, רשמתי את ההזמנה שלכם לשעה שבע בערב.")),
        Step::Send(model_audio(300)),
        Step::Send(out_text("תודה. להתראות.")),
        Step::Send(turn_complete()),
        Step::Pause(6000),
    ]]).await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    let call = Call::start(Opts {
        callback: true, server_vad: true, system: Some(script), transcript: Some(transcript.clone()),
        ..errand_opts(&store, "switch-other-bye")
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await);
    let (result, force) = call.end_within(Duration::from_secs(4)).await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(result.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    // The errand is told once that the call is in Hebrew now, as context only.
    let sent = fake.of(0, "clientContent");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["clientContent"]["turnComplete"], false, "{}", sent[0]);
    // The AI's Hebrew is the call's, not a slip: kept in the record.
    let text = transcript.lock().unwrap().clone();
    assert!(text.contains("אפשר להזמין שולחן לשניים בשבע"), "{text}");
    assert!(text.contains("להתראות"), "{text}");
}

/// The other side picked up and the AI's first words went out at once; then a
/// recording that ends the call: voicemail on a "redial until answered"
/// errand, the line busy, or the number not in service. Heard all the same
/// (hung up, dialed again or not by the recording's kind), in several
/// languages and scripts.
#[tokio::test]
async fn replay_errand_recording_after_the_ai_spoke_first_still_ends_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (hello, recording) in [
        ("Hello?", "You've reached Luigi's. Please leave a message after the tone."),
        ("もしもし。", "ただいま電話に出ることができません。発信音の後にメッセージをどうぞ。"),
        ("¿Bueno?", "No estamos disponibles. Deje su mensaje después del tono."),
        ("喂？", "您撥的電話無人接聽，將轉入語音信箱，請在嗶聲後留言。"),
        ("Hello?", "The number you are calling is busy. Please try again later."),
        ("ألو؟", "الخط مشغول، حاول مرة أخرى لاحقا."),
        ("Hello?", "The number you have dialed is not in service."),
    ] {
        reset_refused_flags();
        let (root, store) = redial_errand("after-first-words");
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text(hello)),
            Step::Send(model_audio(300)), Step::Send(out_text("Hi, I'd like to book a table for two at seven.")),
            Step::Send(turn_complete()),
            Step::Pause(150),
            Step::Send(in_text(recording)),
            Step::Pause(8000),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "after-first-words") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{recording}: the AI spoke first");
        let (r, force) = call.end_within(Duration::from_secs(5)).await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(r.unwrap(), SessionEndReason::IvrHangup, "{recording}");
        assert!(force, "{recording}");
    }
}

/// Once a person has talked with the AI (two of their turns answered), the
/// same words are theirs: the call goes on.
#[tokio::test]
async fn replay_errand_a_person_mentioning_a_message_after_the_tone_keeps_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = redial_errand("person-on");
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hello, Luigi's.")),
        Step::Send(model_audio(300)), Step::Send(out_text("Hi, do you have a table for two at seven?")),
        Step::Send(turn_complete()),
        Step::Send(in_text("Yes, we do. What name is it under?")),
        Step::Send(model_audio(300)), Step::Send(out_text("Under Lin, please.")),
        Step::Send(turn_complete()),
        Step::Pause(150),
        Step::Send(in_text("Okay. If you need anything else you can leave a message after the tone on our line.")),
        Step::Pause(5000),
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "person-on") });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let alive = !call.task.is_finished();
    let (r, _) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(alive, "a person's words, not voicemail: {r:?}");
}

/// The text of the note sent when a call is put through to a queue after talking.
const RESTATE_MARK: &str = "put through to a queue";

/// A person puts the call through to a queue after talking with the AI: the
/// AI stays in line with or without "redial until answered" (no "are you
/// still there?", no hangup at the quiet line's end), and the person who
/// comes on gets the matter again, once, not the opening. Redialing, the
/// queue's own wait ends it.
#[tokio::test]
async fn replay_errand_put_through_to_a_queue_after_talking_waits_and_restates_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    for redial in [false, true] {
        reset_refused_flags();
        let id = "queue-after-talk";
        let (root, store) = if redial { redial_errand(id) } else { saved_errand(id, false) };
        let wait = store.attach_call(id, "").queue_wait();
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text("Hello, Sunny Dental, how can I help?")),
            Step::Send(model_audio(300)), Step::Send(out_text("Hi, I'd like to book a cleaning for Friday.")),
            Step::Send(turn_complete()),
            Step::Pause(200),
            Step::Send(in_text("One moment, I'll transfer you. All our agents are busy, your call is important to us.")),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
        let restated = wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains(RESTATE_MARK))).await;
        assert!(restated, "redial={redial}: the restate note goes while the queue plays");
        let t0 = tokio::time::Instant::now();
        fast_clock();
        if redial {
            let (r, force) = call.end_within(wait + Duration::from_secs(30)).await;
            let took = t0.elapsed();
            let _ = std::fs::remove_dir_all(&root);
            assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
            assert!(force);
            assert!(took + Duration::from_secs(3) >= wait && took < wait + Duration::from_secs(3), "{took:?} vs {wait:?}");
        } else {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let alive = !call.task.is_finished();
            tokio::time::resume();
            let (r, force) = call.hang_up().await;
            let _ = std::fs::remove_dir_all(&root);
            assert!(alive, "the queue keeps the line past the quiet line's nudge and end");
            assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
            assert!(!force);
        }
        let sent = fake.of(0, "clientContent");
        let restates: Vec<&Value> = sent.iter().filter(|v| cc_text(v).contains(RESTATE_MARK)).collect();
        assert_eq!(restates.len(), 1, "redial={redial}: once: {sent:?}");
        assert_eq!(restates[0]["clientContent"]["turnComplete"], false, "context only, nothing said to the recording");
        assert!(
            sent.iter().all(|v| v["clientContent"]["turnComplete"] == false),
            "redial={redial}: no nudge and no reply asked for while in line: {sent:?}"
        );
    }
}

/// What the owner types during an errand (the web console and the phone)
/// waits for a pause — not into the AI's turn — goes one at a time, the web
/// console's first, and a failed send is tried again, not lost. Arabic (right
/// to left) and Chinese.
#[tokio::test]
async fn replay_errand_owner_words_wait_for_a_pause_and_a_failed_send_is_retried() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "owner-words";
    let web = "如果週五滿了就改週六";
    let phone = "إذا كان الجمعة ممتلئاً فخذ السبت";
    let (root, store) = saved_errand(id, false);
    fail_sends(&[("gemini errand owner note send", 1)]);
    let (go1, wait1) = tokio::sync::oneshot::channel();
    let (go2, wait2) = tokio::sync::oneshot::channel();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("Hola, Restaurante Sol, ¿dígame?")),
        Step::Send(model_audio(300)),
        Step::AwaitSignal(wait1),
        Step::Send(model_audio(300)), Step::Send(out_text("Hola, quería reservar una mesa para dos el viernes.")),
        Step::Send(turn_complete()),
        Step::AwaitSignal(wait2),
        Step::Send(model_audio(300)), Step::Send(out_text("Entonces, ¿el sábado sería posible?")),
        Step::Send(turn_complete()),
        Step::Pause(5000),
    ]]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, id) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the AI is talking");
    owner_types("e1", phone);
    crate::errands::say(&store, id, web, None).expect("typed on the web console");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let mid_turn = note_turns(&fake, web).len() + note_turns(&fake, phone).len();
    let _ = go1.send(());
    let web_said = wait_until(|| !note_turns(&fake, web).is_empty()).await;
    let tried = sends_tried("errand owner note");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let phone_early = note_turns(&fake, phone).len();
    let _ = go2.send(());
    let phone_said = wait_until(|| !note_turns(&fake, phone).is_empty()).await;
    let passed = owner_notes_passed_on();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("errand_owner_words", &fake, &r, force);
    assert_eq!(mid_turn, 0, "not into the AI's turn");
    assert!(web_said, "after the AI's turn, the web console's first");
    assert_eq!(tried, ["!gemini errand owner note send", "gemini errand owner note send"], "the failed send is tried again");
    assert_eq!(phone_early, 0, "one at a time: the next waits for the AI's answer to the first");
    assert!(phone_said, "then the phone's");
    assert_eq!(passed, ["e1"]);
    for text in [web, phone] {
        let turns = note_turns(&fake, text);
        assert_eq!(turns.len(), 1, "{text}: {turns:?}");
        assert_eq!(turns[0]["clientContent"]["turnComplete"], true, "{}", turns[0]);
    }
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// An errand on voicemail: what the owner typed is dropped, never said into
/// the message, and the phone hears it was not passed on.
#[tokio::test]
async fn replay_errand_owner_words_on_voicemail_are_dropped() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "vm-drop";
    let web = "請他回電到公司";
    let phone = "אם יום שישי מלא, קח שבת";
    let (root, store) = saved_errand(id, false);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1), Step::Send(setup_complete()),
        Step::Send(in_text("You've reached Luigi's. Please leave a message after the tone.")),
        Step::Pause(600),
        Step::Send(model_audio(300)), Step::Send(out_text("Hi, this is a message for Luigi's about a table for two.")),
        Step::Send(turn_complete()),
        Step::Pause(8000),
    ]]).await;
    let opts = errand_opts(&store, id);
    owner_types("vm1", phone);
    crate::errands::say(&store, id, web, None).expect("typed on the web console");
    let call = Call::start(Opts { callback: true, server_vad: true, ..opts });
    let (r, force) = call.end_within(Duration::from_secs(15)).await;
    let _ = std::fs::remove_dir_all(&root);
    report("errand_owner_words_voicemail", &fake, &r, force);
    assert!(note_turns(&fake, web).is_empty() && note_turns(&fake, phone).is_empty(), "nothing said into voicemail");
    assert!(owner_notes_passed_on().is_empty());
    assert_eq!(owner_note_next("replay-serial"), None, "the phone's note is dropped, not left waiting");
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "closed once the AI's message is over");
    assert!(force);
}

fn errand_opts(store: &Arc<crate::errands::ErrandStore>, id: &str) -> Opts {
    // Not a call-back here: a call-back sends no opening, and these exits do not
    // read that flag. Production errands are call-backs; the branches under test are the same.
    Opts { persona: true, errand: Some(store.attach_call(id, "")), ..Opts::default() }
}

/// Setup is in, no model audio yet (a carrier line only counts before the AI spoke).
fn errand_heard(text: &str) -> Vec<Step> {
    vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(in_text(text))]
}

/// E11: the owner cancels an errand under way, through the live cancel flag.
/// Goodbye, hangup asked, and the phone's remaining tail is not waited out.
#[tokio::test]
async fn replay_e11_errand_cancelled_by_owner_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let tail = Duration::from_secs(5);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + tail);
    let t0 = tokio::time::Instant::now();
    store.test_request_cancel("replay-errand");
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_cancel", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(took < tail, "did not wait out the tail: {took:?}");
}

/// E11 (8401): the carrier's recording, before the AI spoke. IvrHangup, hangup
/// asked, playout not waited.
#[tokio::test]
async fn replay_e11_errand_carrier_recording_is_ivr_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![errand_heard("The number you have dialed is not in service.")]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    let tail = Duration::from_secs(5);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + tail);
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_carrier", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
    assert!(took < tail, "did not wait out the tail: {took:?}");
}

/// E11 (8408): voicemail on a redial-until-answered errand, before the AI spoke.
/// IvrHangup, hangup asked, playout not waited.
#[tokio::test]
async fn replay_e11_errand_voicemail_is_ivr_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = redial_errand("replay-errand");
    assert!(store.attach_call("replay-errand", "").redial(), "the saved errand redials");
    let fake = Fake::start(vec![errand_heard("Please leave a message after the tone.")]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    let (r, force) = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_voicemail", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
}

/// E11 (8426, paused clock): a queue's recording, nobody comes on. IvrHangup at
/// the queue's wait, hangup asked, playout not waited. Idle is held off while
/// the queue plays.
#[tokio::test]
async fn replay_e11_errand_queue_timeout_is_ivr_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = redial_errand("replay-errand");
    let wait = store.attach_call("replay-errand", "").queue_wait();
    let fake = Fake::start(vec![errand_heard("All our agents are busy. Your call is important.")]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end_within(wait + Duration::from_secs(30)).await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_queue", &fake, &r, force);
    eprintln!("REPLAY e11_errand_queue wait={wait:?} took={took:?}");
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
    assert!(took + Duration::from_secs(2) >= wait && took < wait + Duration::from_secs(3), "{took:?} vs {wait:?}");
}

/// E11 (8435, paused clock): a voice menu, the AI never speaks after it. IvrHangup
/// at `MENU_WAIT`, hangup asked, playout not waited. No first audio, so the idle
/// and no-voice clocks do not run.
#[tokio::test]
async fn replay_e11_errand_menu_timeout_is_ivr_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![errand_heard("查帳單請按1，轉接專人請按9")]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    let t0 = tokio::time::Instant::now();
    fast_clock();
    let (r, force) = call.end_within(crate::errands::MENU_WAIT + Duration::from_secs(30)).await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_menu", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
    assert!(
        took + Duration::from_secs(2) >= crate::errands::MENU_WAIT && took < crate::errands::MENU_WAIT + Duration::from_secs(3),
        "{took:?}"
    );
}

/// E11 (8677): persona, a recorded menu, stalling not started. No caller voice
/// makes the quiet clock read as already elapsed, so the hangup is immediate:
/// IvrHangup, hangup asked, playout not waited. Locked as `main` does it.
#[tokio::test]
async fn replay_e11_persona_menu_is_ivr_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut script = opened();
    script.push(Step::Pause(200));
    script.push(Step::Send(in_text("查帳單請按1，轉接專人請按9")));
    let fake = Fake::start(vec![script]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    report("e11_persona_ivr", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
    // From session start, including setup. It does not wait out IVR_MAX (20s).
    assert!(took < IVR_MAX, "did not run to the menu cap: {took:?}");
    assert_eq!(fake.connections(), 1, "stalling was not started, so no switch");
}

/// E11 (9414): end_call accepted after the minimum talk, line quiet. Goodbye,
/// hangup asked. The step already required the phone idle, so the playout wait
/// inside the hangup is 0.
#[tokio::test]
async fn replay_e11_end_call_accepted_hangs_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut script = opened();
    script.push(Step::Pause(9_000));
    script.push(Step::Send(tool_call("call-1", crate::end_call::NAME, json!({ "reason": "caller_done" }))));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    // Real clock: pausing here lets the session's idle tick outrun the server's
    // pause, and the tool call never arrives. Nine seconds, once.
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(Duration::from_secs(40)).await;
    let took = t0.elapsed();
    report("e11_end_call_hangup", &fake, &r, force);
    let tried = sends_tried("end_call");
    eprintln!("REPLAY e11_end_call_hangup kinds={:?} tried={tried:?} took={took:?}", fake.kinds(0));
    // The answer is sent, then the line closes so fast the fake server's reader
    // can miss the frame. The send hook is what the session actually did.
    assert!(tried.iter().any(|s| s == "gemini end_call toolResponse send"), "end_call is answered: {tried:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(took + Duration::from_secs(1) >= crate::end_call::MIN_TALK, "not before the minimum talk: {took:?}");
    assert!(took < Duration::from_secs(20), "ended once the call was accepted: {took:?}");
}

type HangupSamples = Arc<StdMutex<Vec<(Duration, bool)>>>;

/// Samples `(speech left, force_hangup)` until the hangup flag comes up, so a
/// wait can be told from a hangup that ignores the tail.
fn watch_hangup(force: Arc<AtomicBool>, head: Arc<DownlinkPlayHead>) -> (JoinHandle<()>, HangupSamples) {
    let samples = Arc::new(StdMutex::new(Vec::new()));
    let out = samples.clone();
    let task = tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(LIVE_MAX_SECS + 2);
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let left = head.speech_left(16_000);
            let on = force.load(Ordering::Relaxed);
            if left <= Duration::from_secs(1) || on {
                out.lock().unwrap().push((left, on));
            }
            if on {
                break;
            }
        }
    });
    (task, samples)
}

/// E11 (9444, paused clock): the wall-clock cap. The caller has spoken (so the
/// no-voice end does not win) and the phone still holds audio (so the idle end
/// does not). MaxDuration, hangup asked, and it waits for that hold.
#[tokio::test]
async fn replay_e11_max_duration_waits_for_playout() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller spoke");
    fast_clock();
    let hold = Duration::from_millis(800);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + Duration::from_secs(LIVE_MAX_SECS) + hold);
    let (sampler, samples) = watch_hangup(call.force_hangup.clone(), call.play_head.clone());
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(Duration::from_secs(LIVE_MAX_SECS) + Duration::from_secs(10)).await;
    let took = t0.elapsed();
    let _ = sampler.await;
    report("e11_max_duration", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::MaxDuration);
    assert!(force);
    let cap = Duration::from_secs(LIVE_MAX_SECS);
    // Tighter than the tail: hanging up at the cap, with the wait removed, fails.
    let slack = Duration::from_millis(200);
    assert!(took + slack >= cap + hold, "hung up before the tail finished: {took:?}");
    assert!(took < cap + hold + slack, "waited past the tail: {took:?}");
    let seen = samples.lock().unwrap().clone();
    assert!(
        seen.iter().any(|(left, on)| !*on && (Duration::from_millis(400)..=hold).contains(left)),
        "force stayed false while audio remained: {seen:?}"
    );
    assert!(
        seen.iter().any(|(left, on)| *on && *left < Duration::from_millis(400)),
        "force only after the tail drained: {seen:?}"
    );
}

/// E11 (12710): a realtime-audio send fails. The break only stops that drain;
/// the call goes on. Hung up later: Cancelled, no hangup asked.
#[tokio::test]
async fn replay_e11_audio_send_failure_does_not_end_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    fail_sends(&[("gemini realtime audio send", 1)]);
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(400));
    assert!(wait_until(|| sends_tried("realtime audio").iter().any(|s| s.starts_with('!'))).await, "the send was failed");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.task.is_finished(), "a failed audio send does not end the call");
    let tried = sends_tried("realtime audio");
    let (r, force) = call.hang_up().await;
    report("e11_audio_send_fail", &fake, &r, force);
    eprintln!("REPLAY e11_audio_send_fail tried={tried:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E11 (8350 / 9736): hung up with no goodbye armed. Cancelled, no hangup asked,
/// playout not waited. The loop-start check and the 20 ms tick share this outcome.
#[tokio::test]
async fn replay_e11_cancel_without_goodbye_is_cancelled() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.hang_up().await;
    let took = t0.elapsed();
    report("e11_cancel", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    assert!(took < Duration::from_secs(2), "no playout wait: {took:?}");
}

// ------------------------------------------------------------ E12 the call goes on

/// E12 (10461): the AI's closing arms a goodbye and does not break. The call is
/// still up a second later; the quiet clock is what ends it.
#[tokio::test]
async fn replay_e12_ai_closing_arms_without_ending() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![ai_says_bye(vec![])]).await;
    let call = call_until_ai_bye(&fake).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!call.task.is_finished(), "arming the closing does not end the call");
    fast_clock();
    let (r, force) = call.end().await;
    report("e12_arm", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E12 (10813): the caller said bye, then more of their own words. The closing
/// is taken back, the call goes on (hung up later: Cancelled, no hangup asked).
#[tokio::test]
async fn replay_e12_caller_takes_back_a_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("goodbye")));
    s.push(Step::Pause(800));
    s.push(Step::Send(in_text("What time do you open tomorrow?")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await);
    // The withdrawing words are still 800ms away. Still up here is not proof of
    // the arm; the caller-goodbye control is. This only shows the call had not
    // already ended before those words.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!call.task.is_finished(), "still up before the withdrawing words");
    assert!(wait_until(|| fake.sent() >= 5).await, "the withdrawing words were sent");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "the goodbye was taken back");
    let (r, force) = call.hang_up().await;
    report("e12_withdraw_bye", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    let order = fake.kinds(0);
    assert!(order.starts_with(&kinds(&["setup", "clientContent"])), "opening before the later audio: {order:?}");
}

/// E12: the caller says goodbye and nothing more. Still up a moment later (the
/// arm does not break); the quiet clock then ends it. The control for the
/// take-back above: the same entry, without the later words.
#[tokio::test]
async fn replay_e12_caller_goodbye_arms_without_ending() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("goodbye")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!call.task.is_finished(), "arming the caller's goodbye does not end the call");
    fast_clock();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!call.task.is_finished(), "the caller's farewell starts the closing delay");
    assert!(!call.force_hangup.load(Ordering::Relaxed));
    let (r, force) = call.end().await;
    report("e12_caller_bye_arm", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(fake.kinds(0).starts_with(&kinds(&["setup", "clientContent"])), "{:?}", fake.kinds(0));
}

/// E12: goodbye is armed, the caller keeps talking with no new transcript, and
/// the model's next line is not a closing. The closing is dropped and the call
/// goes on. The armed control is the AI-closing test above.
#[tokio::test]
async fn replay_e12_reply_after_the_closing_keeps_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I wanted to ask about your opening hours.")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Okay, goodbye!")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("We are open until six.")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await);
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the goodbye plays");
    call.say(caller_turn(800));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 2).await, "the caller kept talking");
    assert!(wait_until(|| fake.sent() >= 10).await, "the later reply was sent");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "a non-closing reply drops the armed goodbye");
    let (r, force) = call.hang_up().await;
    report("e12_reply_keeps", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    let order = fake.kinds(0);
    assert!(order.starts_with(&kinds(&["setup", "clientContent"])), "{order:?}");
}

/// E12: an armed goodbye is cleared when scam-only words start stalling. The
/// call switches to the stall prompt and does not hang up on the old goodbye.
#[tokio::test]
async fn replay_e12_stall_engage_clears_an_armed_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I wanted to ask about your opening hours.")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Okay, goodbye!")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(200));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "stalling switched");
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "the armed goodbye was cleared");
    let second = fake.of(1, "setup").remove(0);
    let (r, force) = call.hang_up().await;
    report("e12_stall_clears_bye", &fake, &r, force);
    assert!(second.pointer("/setup/tools").is_none(), "{second}");
    assert!(sent_prompt(&second).contains("REPLAY-STALL"), "{}", sent_prompt(&second));
    assert!(fake.kinds(0).starts_with(&kinds(&["setup", "clientContent"])), "{:?}", fake.kinds(0));
    assert_eq!(fake.kinds(1).first().map(String::as_str), Some("setup"));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E12: the verdict lands on the caller's goodbye: the call is marked, but the
/// caller is not started on. Going on talking afterwards starts it.
#[tokio::test]
async fn replay_e12_stalling_does_not_start_on_the_callers_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you. Goodbye!")));
    s.push(Step::Pause(1500));
    s.push(Step::Send(in_text("Actually wait, I still need that verification code from you.")));
    let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let (engaged, judgement) = (stall.engaged.clone(), stall.judgement.clone());
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| judgement.lock().unwrap().is_some()).await, "the call is marked");
    assert!(!engaged.load(Ordering::Relaxed), "not started on a goodbye");
    assert_eq!(fake.connections(), 1);
    assert!(wait_until(|| engaged.load(Ordering::Relaxed)).await, "they went on talking");
    let (r, force) = call.hang_up().await;
    report("e12_no_start_on_goodbye", &fake, &r, force);
}

/// E12: not a persona call. A complete relay recap arms a goodbye and does not
/// break; the play clock is what ends it.
#[tokio::test]
async fn replay_e12_relay_recap_arms_without_ending() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("請幫我轉達記得繳水費。")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("好的，我會幫您轉達記得繳水費。")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the recap plays");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!call.task.is_finished(), "arming the recap does not end the call");
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(5)).await;
    report("e12_relay_arm", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(fake.kinds(0).starts_with(&kinds(&["setup", "clientContent"])), "{:?}", fake.kinds(0));
}

// ------------------------------------------------------------ E10 the rest

/// E10: propose_appointment kept, and the model had already spoken. SILENT.
#[tokio::test]
async fn replay_e10_propose_appointment_kept_is_silent() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let start = local_stamp(2);
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    // The call has to land while that reply's audio is still this turn: a
    // turnComplete first resets the "spoke since the caller" mark.
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut" }))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(tool_call(
        "p2",
        crate::appointments::PROPOSE,
        json!({ "start": start, "title": "Haircut", "confirmed_by_caller": true }),
    )));
    s.push(Step::Await("toolResponse", 2));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "both proposals are answered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let answers = fake.of(0, "toolResponse");
    let (r, force) = call.hang_up().await;
    report("e10_propose_silent", &fake, &r, force);
    let first_list = answers[0].pointer("/toolResponse/functionResponses").and_then(Value::as_array).expect("functionResponses");
    let second_list = answers[1].pointer("/toolResponse/functionResponses").and_then(Value::as_array).expect("functionResponses");
    assert_eq!(first_list.len(), 1);
    assert_eq!(second_list.len(), 1);
    let first = &first_list[0];
    let second = &second_list[0];
    eprintln!("REPLAY e10_propose_silent first={first} second={second}");
    assert_eq!(first["id"], "p1", "{first}");
    assert_eq!(first["name"], crate::appointments::PROPOSE, "{first}");
    assert_eq!(first["response"]["error"], "confirm_first", "{first}");
    assert_eq!(first["scheduling"], "WHEN_IDLE");
    assert_eq!(second["id"], "p2", "{second}");
    assert_eq!(second["name"], crate::appointments::PROPOSE, "{second}");
    assert_eq!(second["response"]["status"], "pending_owner_confirmation", "{second}");
    assert_eq!(second["scheduling"], "SILENT", "{second}");
    let order = fake.kinds(0);
    let p1 = order.iter().position(|k| k == "toolResponse").expect("first answer");
    let p2 = order.iter().rposition(|k| k == "toolResponse").expect("second answer");
    assert!(p1 < p2, "confirm_first before the kept proposal: {order:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E10: ask_owner reaches the owner (the question hook is called, the answer
/// says sent). Blocking: no scheduling. The call goes on.
#[tokio::test]
async fn replay_e10_ask_owner_reaches_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let seen = Arc::new(StdMutex::new(String::new()));
    let seen2 = seen.clone();
    store.set_question_hook(Arc::new(move |q: &crate::errands::OwnerQuestion| {
        *seen2.lock().unwrap() = q.text.clone();
        true
    }));
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(tool_call("q1", crate::errands::ASK_OWNER, json!({ "question": "Is 7 pm fine?", "options": ["yes", "no"] }))),
        Step::Await("toolResponse", 1),
    ]])
    .await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the sent notice goes out");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!call.task.is_finished(), "asking the owner does not end the call");
    let asked = seen.lock().unwrap().clone();
    let resp = fake.of(0, "toolResponse").remove(0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e10_ask_sent", &fake, &r, force);
    eprintln!("REPLAY e10_ask_sent hook={asked:?} resp={resp}");
    let list = resp.pointer("/toolResponse/functionResponses").and_then(Value::as_array).expect("functionResponses");
    assert_eq!(list.len(), 1);
    let f = &list[0];
    assert_eq!(f["id"], "q1", "{f}");
    assert_eq!(f["name"], crate::errands::ASK_OWNER, "{f}");
    assert!(asked.contains("7 pm"), "{asked}");
    assert_eq!(f["response"]["sent"], true, "{f}");
    assert!(f.get("scheduling").is_none(), "{f}");
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "toolResponse"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ E13–E19 and the two doubts

/// Voice frames only: the caller's turn stays open (no trailing silence).
fn caller_talking(ms: u32) -> Vec<Vec<u8>> {
    let frame = || -> Vec<u8> {
        let mut pcm = Vec::with_capacity(640);
        for i in 0..320 {
            let s = ((i as f32 * 220.0 * std::f32::consts::TAU / 16_000.0).sin() * 6000.0) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        pcm
    };
    (0..(ms / 20).max(1)).map(|_| frame()).collect()
}

fn cc_text(v: &Value) -> String {
    v.pointer("/clientContent/turns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.pointer("/parts/0/text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The still-asking note, not the opening or a late answer.
const STILL_ASKING_MARK: &str = "do not say it again on your own";

/// Fifth question not delivered, sixth refused: the line opens and "還沒決定" plays.
#[tokio::test]
async fn replay_sixth_question_lets_an_undelivered_fifth_play() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("sixth-play", false);
    let mut asked = gate_errand_notifications(&store);
    let mut s = opened();
    for i in 1..=5 {
        s.push(Step::Send(ask_owner(&format!("c{i}"), &format!("Question {i}?"))));
        if i > 1 {
            s.push(Step::Await("toolResponse", i - 1));
        }
    }
    s.push(Step::Send(ask_owner("c6", "Question 6?")));
    s.push(Step::Pause(800));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("還沒決定")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(3_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "sixth-play"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    // Hold every notice: none of the five is delivered.
    let mut held = Vec::new();
    for _ in 0..5 {
        if let Ok(Some(p)) = tokio::time::timeout(Duration::from_secs(8), asked.recv()).await {
            held.push(p);
        }
    }
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES * 2).await;
    let total = call.downlink.load(Ordering::Relaxed);
    let (r, force) = call.hang_up().await;
    drop(held);
    let _ = std::fs::remove_dir_all(&root);
    report("sixth_play", &fake, &r, force);
    assert!(played, "還沒決定 plays after an undelivered fifth is dropped: downlink={total}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}


/// Shop follow-up while a delivered question waits: one short reply, and not a second.
#[tokio::test]
async fn replay_errand_chase_reply_fires_once_after_a_follow_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("chase-once", true);
    let mut s = opened();
    s.push(Step::Send(ask_owner("q1", "Is 7 pm fine?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(in_text("Can you hold that?")));
    s.push(Step::Pause(20_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "chase-once"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the question was delivered");
    assert!(wait_until(|| chase_notes(&fake, 0) == 1).await, "one short reply was asked for");
    tokio::time::sleep(Duration::from_secs(4)).await;
    let n = chase_notes(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("chase_once", &fake, &r, force);
    assert_eq!(n, 1, "a second quiet stretch does not ask again");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Not delivered, no follow-up, the owner already answered, or the AI already spoke: no reply is asked for.
#[tokio::test]
async fn replay_errand_chase_reply_stays_quiet_unless_they_follow_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("chase-held", false);
    let mut asked = gate_errand_notifications(&store);
    let mut s = opened();
    s.push(Step::Send(ask_owner("q1", "Is 7 pm fine?")));
    s.push(Step::Send(in_text("Can you hold that?")));
    s.push(Step::Pause(5_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "chase-held"));
    let _permit = tokio::time::timeout(WAIT, asked.recv()).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(chase_notes(&fake, 0), 0, "not delivered");
    let _ = call.hang_up().await;
    drop(fake);
    let _ = std::fs::remove_dir_all(&root);

    reset_refused_flags();
    let (root, store) = reach_errand("chase-wait", true);
    let mut s = opened();
    s.push(Step::Send(ask_owner("q1", "Is 7 pm fine?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(in_text("I will wait.")));
    s.push(Step::Pause(8_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "chase-wait"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(chase_notes(&fake, 0), 0, "no follow-up");
    let _ = call.hang_up().await;
    drop(fake);
    let _ = std::fs::remove_dir_all(&root);

    reset_refused_flags();
    let (root, store) = reach_errand("chase-spoke", true);
    let mut s = opened();
    s.push(Step::Send(ask_owner("q1", "Is 7 pm fine?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(in_text("Can you hold that?")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(8_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "chase-spoke"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(chase_notes(&fake, 0), 0, "the AI already spoke");
    let _ = call.hang_up().await;
    drop(fake);
    let _ = std::fs::remove_dir_all(&root);

    reset_refused_flags();
    let (root, store) = reach_errand("chase-answered", true);
    let mut s = opened();
    s.push(Step::Send(ask_owner("q1", "Is 7 pm fine?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Pause(1_500));
    s.push(Step::Send(in_text("Can you hold that?")));
    s.push(Step::Pause(8_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "chase-answered"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    assert_eq!(crate::errands::say(&store, "chase-answered", "yes", Some("q1")), Ok(()));
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(chase_notes(&fake, 0), 0, "owner already answered");
    let _ = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
}

const CHASE_MARK: &str = "looking something up";

fn chase_notes(fake: &Fake, conn: usize) -> usize {
    fake.of(conn, "clientContent").iter().filter(|v| cc_text(v).contains(CHASE_MARK)).count()
}

fn still_asking_notes(fake: &Fake, conn: usize) -> usize {
    fake.of(conn, "clientContent").iter().filter(|v| cc_text(v).contains(STILL_ASKING_MARK)).count()
}

/// The other side waiting, in several scripts. None of these is a chase, and
/// the reminder does not read the words: a question mark is often missing,
/// and "wait" and a follow-up share words, so that path is not taken.
const STORE_WAITS: &str = "I'll wait. ゆっくりで構いません。천천히 확인해 보세요. De acuerdo, espero. Хорошо, подожду. حاضر، سأنتظر.";

/// An errand the store kept. `watch`: its questions reach the owner.
/// Opening the store marks an in-progress errand failed, so it is set back on the call.
fn saved_errand(id: &str, watch: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    let body = format!(r#"{{"errands":[{{"id":"{id}","status":"queued","created_at":"{now}"}}]}}"#);
    std::fs::write(root.join("errands.json"), &body).unwrap();
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    store.replay_on_call(id);
    if watch {
        store.set_question_hook(Arc::new(|_: &crate::errands::OwnerQuestion| true));
    }
    (root, store)
}

/// Past the minimum talk, the caller has just spoken (so the long quiet is not
/// already due), then end_call. The test speaks once the opening audio is out
/// and nine seconds have passed.
fn end_call_after_caller() -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Pause(9_000));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(tool_call("call-1", crate::end_call::NAME, json!({ "reason": "caller_done" }))));
    s.push(Step::Await("toolResponse", 1));
    s
}

async fn accept_end_call(fake: &Fake, call: &Call) {
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening audio");
    tokio::time::sleep(Duration::from_secs(8)).await;
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "end_call is answered");
}

/// E13 ①: a recognized backchannel after end_call is accepted does not cancel.
/// The line still closes (Goodbye, hangup asked).
#[tokio::test]
async fn replay_e13_backchannel_after_end_call_does_not_cancel() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = end_call_after_caller();
    s.push(Step::Send(in_text("okay")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    accept_end_call(&fake, &call).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!call.task.is_finished(), "not already closed by the long quiet");
    let t0 = tokio::time::Instant::now();
    call.say(caller_turn(400));
    let (r, force) = call.end_within(Duration::from_secs(20)).await;
    let took = t0.elapsed();
    report("e13_backchannel", &fake, &r, force);
    eprintln!("REPLAY e13_backchannel took={took:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    // The nothing-new path, not the long quiet that closes an unrecognized turn.
    assert!(took < crate::end_call::QUIET_CLOSE, "closed as nothing new, not the long quiet: {took:?}");
}

/// E13 ②: voice after end_call, and no transcript of it yet. Cancelled: the
/// call is still up after the long quiet that would otherwise close it.
#[tokio::test]
async fn replay_e13_voice_without_a_transcript_cancels_end_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![end_call_after_caller()]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    accept_end_call(&fake, &call).await;
    call.say(caller_turn(400));
    tokio::time::sleep(crate::end_call::QUIET_CLOSE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "voice with no transcript cancels the close");
    let (r, force) = call.hang_up().await;
    report("e13_voice_no_text", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E13 ③: a real new question after end_call. Cancelled; the call goes on.
#[tokio::test]
async fn replay_e13_a_new_question_cancels_end_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = end_call_after_caller();
    s.push(Step::Send(in_text("What time do you open tomorrow?")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    accept_end_call(&fake, &call).await;
    call.say(caller_turn(400));
    tokio::time::sleep(crate::end_call::QUIET_CLOSE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "a new question cancels the close");
    let (r, force) = call.hang_up().await;
    report("e13_new_question", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// The stall session, after the force-start switch at the first pause.
fn stall_then(rest: Vec<Step>) -> Vec<Vec<Step>> {
    let mut second = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    second.extend(rest);
    vec![opened(), second]
}

/// E14: stalling drops a farewell. While the reply is still generating the keep
/// waits; at the turn's end it is sent, and the call is not closed.
#[tokio::test]
async fn replay_e14_stall_drops_a_farewell_and_keeps() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(stall_then(vec![
        Step::Send(model_audio(400)),
        Step::Send(out_text("再見")),
        Step::Pause(300),
        Step::Send(turn_complete()),
        Step::Await("clientContent", 2),
    ]))
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(None, true)), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "stalling session");
    assert!(wait_until(|| sends_tried("stall keep").iter().any(|s| s == "gemini persona stall keep send")).await, "the keep goes at the turn's end");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.task.is_finished(), "a stall farewell does not end the call");
    let tried = sends_tried("stall keep");
    let (r, force) = call.hang_up().await;
    report("e14_keep", &fake, &r, force);
    eprintln!("REPLAY e14_keep tried={tried:?}");
    assert_eq!(tried, kinds(&["gemini persona stall keep send"]));
    assert!(sent_prompt(&fake.of(1, "setup").remove(0)).contains("REPLAY-STALL"));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E14: the same reply twice. A stall cue goes out; the call goes on.
#[tokio::test]
async fn replay_e14_stall_cue_after_a_repeated_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let line = "Let me tell you more about that offer.";
    // Audio on each turn: a text-only turn just after the switch is a re-kick,
    // and that skips the cue.
    let fake = Fake::start(stall_then(vec![
        Step::Send(model_audio(200)),
        Step::Send(out_text(line)),
        Step::Send(turn_complete()),
        Step::Pause(200),
        Step::Send(model_audio(200)),
        Step::Send(out_text(line)),
        Step::Send(turn_complete()),
    ]))
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(None, true)), ..Opts::default() });
    assert!(wait_until(|| sends_tried("stall cue").iter().any(|s| s == "gemini persona stall cue send")).await, "a cue after the repeated reply");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!call.task.is_finished(), "a stall cue does not end the call");
    let (r, force) = call.hang_up().await;
    report("e14_cue", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E14: stalling switches method. The new session's model is the stall model's.
#[tokio::test]
async fn replay_e14_stall_switches_to_its_model() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(stall_then(vec![])).await;
    let mut stall = stall_cfg(None, true);
    stall.model = "replay-stall-model".into();
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "switched");
    let second = fake.of(1, "setup").remove(0);
    let (r, force) = call.hang_up().await;
    report("e14_model", &fake, &r, force);
    let model = second.pointer("/setup/model").and_then(Value::as_str).unwrap_or("");
    eprintln!("REPLAY e14_model model={model}");
    assert!(model.contains("replay-stall-model"), "{model}");
    assert!(second.pointer("/setup/tools").is_none(), "the stall session declares no tools");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E14: an urgent matter still fires its alert while the call is being stalled.
#[tokio::test]
async fn replay_e14_urgent_alert_still_fires_while_stalling() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let hit = Arc::new(AtomicBool::new(false));
    let hit2 = hit.clone();
    let mut stall = stall_cfg(None, true);
    stall.urgent_transfer = Some(UrgentTransferFn(Arc::new(move |_| {
        hit2.store(true, Ordering::Relaxed);
    })));
    let fake = Fake::start(stall_then(vec![
        Step::Send(in_text("It's an emergency, please get him on the phone.")),
        Step::Send(out_text("One moment.")),
    ]))
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    assert!(wait_until(|| hit.load(Ordering::Relaxed)).await, "the urgent alert fires while stalling");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!call.task.is_finished(), "the alert does not end the call");
    let (r, force) = call.hang_up().await;
    report("e14_urgent", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E15: `GEMINI_TEST_ROTATE_AFTER_SECS` rotates at a pause, and the fresh
/// session's history carries the in-progress note.
#[tokio::test]
async fn replay_e15_test_rotate_carries_the_history_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _rotate = RotateAfter::secs(1);
    let transcript = Arc::new(StdMutex::new(String::new()));
    let mut first = opened();
    first.push(Step::Send(in_text("Hello, what are your hours?")));
    first.push(Step::Send(out_text("We open at nine.")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { persona: true, transcript: Some(transcript), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") == 1).await, "rotated");
    let gap = fake.connected_after(1);
    let history = cc_text(&fake.of(1, "clientContent").remove(0));
    let (r, force) = call.hang_up().await;
    report("e15_history", &fake, &r, force);
    eprintln!("REPLAY e15_history gap={gap:?} history={history}");
    assert!(gap < Duration::from_secs(8), "the test rotate, not the 8 minute one: {gap:?}");
    let note = crate::prompts::current().history_note.clone();
    assert!(history.contains(note.trim()), "the history note is in the fresh session: {history}");
    assert!(history.contains("hours") || history.contains("nine"), "the call so far is in the history: {history}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// #390 third review P1-3: an errand's call switches to a fresh session; the
/// history it carries has the owner's phone number masked (said once, plan
/// §14.0) and the rest stays. On
/// 3a7b202b the number goes to the new session.
#[tokio::test]
async fn privtr3_p1_3_an_errand_rotation_carries_no_private_value() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _rotate = RotateAfter::secs(1);
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = replay_errand_store(root.join("errands.json"), "replay-rotate");
    crate::errands::replay_set_brief(&store, "replay-rotate", crate::errands::universal::UniversalBrief {
        private_refs: vec!["0900-123-987".into()],
        ..Default::default()
    });
    let transcript = Arc::new(StdMutex::new(String::new()));
    let mut first = opened();
    first.push(Step::Send(in_text("お電話番号は0900-123-987ですね？明日の七時、二名様で承ります。")));
    first.push(Step::Send(out_text("はい、お願いします。")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { persona: true, transcript: Some(transcript), errand: Some(store.attach_call("replay-rotate", "")), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") == 1).await, "rotated");
    let history = cc_text(&fake.of(1, "clientContent").remove(0));
    let (r, force) = call.hang_up().await;
    report("privtr3_rotate", &fake, &r, force);
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("PRIVTR3 P1-3 rotate history={history}");
    for secret in ["0900-123-987", "123-987", "0900"] {
        assert!(!history.contains(secret), "{secret} went to the fresh session: {history}");
    }
    assert!(history.contains("二名様"), "the call so far is in the history: {history}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// E15: a normal rotation waits until a blocking tool has been answered.
#[tokio::test]
async fn replay_e15_rotation_waits_for_an_open_tool() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _rotate = RotateAfter::secs(1);
    hold_tools();
    let mut first = opened();
    first.push(Step::Send(tool_call("c1", "check_availability", json!({ "date": "2030-01-15" }))));
    // The answer leaves a reply owed, so the pause rotation waits for that turn too.
    first.push(Step::Await("toolResponse", 1));
    first.push(Step::Send(model_audio(200)));
    first.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "setup") == 1).await);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.connections(), 1, "an open tool holds the rotation");
    release_tools();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the tool is answered on the old session");
    assert!(wait_until(|| fake.connections() == 2).await, "then the rotation goes");
    let (r, force) = call.hang_up().await;
    report("e15_wait_tool", &fake, &r, force);
    assert_eq!(fake.count(0, "toolResponse"), 1);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E16: goAway at a pause rotates at once (the lead is the forced deadline).
#[tokio::test]
async fn replay_e16_go_away_rotates_at_a_pause() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut first = opened();
    first.push(Step::Pause(200));
    first.push(Step::Send(go_away("5s")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    let t0 = tokio::time::Instant::now();
    assert!(wait_until(|| fake.connections() == 2).await, "goAway rotates");
    let took = t0.elapsed();
    let (r, force) = call.hang_up().await;
    report("e16_go_away", &fake, &r, force);
    eprintln!("REPLAY e16_go_away took={took:?}");
    assert!(took < Duration::from_secs(3), "at a pause it does not wait out the lead: {took:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E16: a forced goAway does not wait for an open tool. Its late answer is dropped.
#[tokio::test]
async fn replay_e16_forced_rotation_drops_a_late_tool_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    hold_tools();
    let mut first = opened();
    first.push(Step::Send(tool_call("c1", "check_availability", json!({ "date": "2030-01-15" }))));
    first.push(Step::Pause(200));
    first.push(Step::Send(go_away("1s")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2).await, "forced while the tool is open");
    assert_eq!(fake.count(0, "toolResponse"), 0, "the answer had not gone out");
    release_tools();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (r, force) = call.hang_up().await;
    report("e16_late_tool", &fake, &r, force);
    assert_eq!(fake.count(0, "toolResponse"), 0, "the late answer is not sent on the old session");
    assert_eq!(fake.count(1, "toolResponse"), 0, "nor on the new one");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E16: a kept proposal the model already spoke is SILENT. After that turn
/// ends, a goAway rotation does not ask for another reply.
#[tokio::test]
async fn replay_e16_silent_answer_does_not_owe_a_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    // From the clock, as every proposal here: a fixed date goes stale (in the
    // past it is refused, and so is one more than 400 days ahead), and a refused
    // proposal is answered WHEN_IDLE.
    let start = local_stamp(2);
    let mut first = opened();
    first.push(Step::Await("realtimeInput.activityEnd", 1));
    first.push(Step::Send(model_audio(400)));
    first.push(Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut" }))));
    first.push(Step::Await("toolResponse", 1));
    first.push(Step::Send(turn_complete()));
    first.push(Step::Send(model_audio(400)));
    first.push(Step::Send(tool_call(
        "p2",
        crate::appointments::PROPOSE,
        json!({ "start": start, "title": "Haircut", "confirmed_by_caller": true }),
    )));
    first.push(Step::Await("toolResponse", 2));
    first.push(Step::Send(turn_complete()));
    first.push(Step::Pause(200));
    first.push(Step::Send(go_away("1s")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let call = Call::start(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "both proposals are answered");
    assert!(
        wait_until(|| sends_tried("rotate").iter().any(|s| s.contains("history"))).await,
        "rotated after the silent answer tried={:?}",
        sends_tried("rotate")
    );
    let answers = fake.of(0, "toolResponse");
    let first_sched = answers[0]["toolResponse"]["functionResponses"][0]["scheduling"].clone();
    let second_sched = answers[1]["toolResponse"]["functionResponses"][0]["scheduling"].clone();
    let tried = sends_tried("rotate");
    let (r, force) = call.hang_up().await;
    report("e16_silent", &fake, &r, force);
    eprintln!("REPLAY e16_silent first={first_sched} second={second_sched} tried={tried:?}");
    assert_eq!(first_sched, "WHEN_IDLE");
    assert_eq!(second_sched, "SILENT");
    assert!(!tried.iter().any(|s| s.contains("reply kick")), "a finished silent answer owes no reply: {tried:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E17: ask_owner that reaches the owner is answered at once (sent). The owner's
/// answer on the same session goes out as a note, not a second toolResponse.
#[tokio::test]
async fn replay_e17_owner_answer_on_the_same_session_is_a_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("replay-errand", true);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(tool_call("q1", crate::errands::ASK_OWNER, json!({ "question": "Is Tuesday fine?" }))),
        Step::Await("toolResponse", 1),
        Step::Await("clientContent", 2),
    ]])
    .await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the sent notice");
    let sent = fake.of(0, "toolResponse").remove(0);
    assert_eq!(sent["toolResponse"]["functionResponses"][0]["response"]["sent"], true);
    assert!(crate::errands::say(&store, "replay-errand", "Tuesday works", Some("q1")).is_ok());
    assert!(wait_until(|| fake.count(0, "clientContent") >= 2).await, "the answer goes as a note");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let note = cc_text(&fake.of(0, "clientContent")[1]);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e17_same", &fake, &r, force);
    eprintln!("REPLAY e17_same note={note} kinds={:?}", fake.kinds(0));
    assert!(note.contains("Tuesday works"), "{note}");
    assert_eq!(fake.count(0, "toolResponse"), 1, "the owner's answer is not a second toolResponse");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E17: the owner answers after a rotation. The note goes on the new session.
#[tokio::test]
async fn replay_e17_owner_answer_after_rotation_is_a_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("replay-errand", true);
    let mut first = opened();
    first.push(Step::Send(tool_call("q1", crate::errands::ASK_OWNER, json!({ "question": "Is Tuesday fine?" }))));
    first.push(Step::Pause(600));
    first.push(Step::Send(go_away("1s")));
    let fake = Fake::start(vec![
        first,
        vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)],
    ])
    .await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(
        wait_until(|| fake.connections() == 2).await,
        "rotated before the answer finished={} kinds={:?}",
        call.task.is_finished(),
        fake.kinds(0)
    );
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "the new session sent setup");
    assert!(crate::errands::say(&store, "replay-errand", "Tuesday works", Some("q1")).is_ok());
    assert!(
        wait_until(|| fake.of(1, "clientContent").iter().any(|v| cc_text(v).contains("Tuesday works"))).await,
        "the note is on the new session"
    );
    let note = fake.of(1, "clientContent").into_iter().map(|v| cc_text(&v)).find(|t| t.contains("Tuesday works")).unwrap_or_default();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e17_rotated", &fake, &r, force);
    eprintln!("REPLAY e17_rotated note={note}");
    assert!(note.contains("Tuesday works"), "{note}");
    assert_eq!(fake.count(1, "toolResponse"), 0);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E18: nobody is watching (no hook, so the answer channel is none). The
/// question is recorded as absent and the call goes on. No late note.
#[tokio::test]
async fn replay_e18_ask_owner_nobody_watching_is_unreachable() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("replay-errand", false);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(tool_call("q1", crate::errands::ASK_OWNER, json!({ "question": "Is Tuesday fine?" }))),
        Step::Await("toolResponse", 1),
    ]])
    .await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "answered at once");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let resp = fake.of(0, "toolResponse").remove(0);
    let saved = store.get("replay-errand").unwrap();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e18_absent", &fake, &r, force);
    let f = &resp["toolResponse"]["functionResponses"][0];
    eprintln!("REPLAY e18_absent resp={f} by={:?}", saved.questions.iter().map(|q| q.answered_by.clone()).collect::<Vec<_>>());
    assert_eq!(f["response"]["owner_available"], false, "{f}");
    assert!(f["response"]["answer"].is_null(), "{f}");
    assert!(f["response"]["instruction"].as_str().is_some_and(|s| !s.is_empty()), "{f}");
    assert!(f["response"].get("superseded").is_none(), "{f}");
    assert_eq!(saved.questions.iter().filter(|q| q.text.contains("Tuesday")).map(|q| q.answered_by.as_deref()).collect::<Vec<_>>(), vec![Some("absent")]);
    assert_eq!(fake.count(0, "clientContent"), 1, "no late note");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E19: a second question supersedes the first (left out of the unanswered
/// list). The second, not yet answered, is on that list; once the owner answers
/// it, it leaves the list too. No note for the superseded question.
#[tokio::test]
async fn replay_e19_a_later_question_supersedes_the_first() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("replay-errand", true);
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
        Step::Send(tool_call("a1", crate::errands::ASK_OWNER, json!({ "question": "Can the table seat six people?" }))),
        Step::Await("toolResponse", 1),
        Step::Send(tool_call("a2", crate::errands::ASK_OWNER, json!({ "question": "Do you deliver parcels to the station?" }))),
        Step::Await("toolResponse", 2),
    ]])
    .await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "both sent notices");
    assert!(
        wait_until(|| {
            store.get("replay-errand").is_some_and(|e| e.questions.iter().any(|q| q.answered_by.as_deref() == Some(crate::errands::SUPERSEDED)))
        })
        .await,
        "the first is recorded superseded"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let before = store.get("replay-errand").unwrap();
    let open = crate::errands::unanswered_questions(&before);
    eprintln!("REPLAY e19 before={open:?} kinds={:?}", fake.kinds(0));
    assert!(open.iter().all(|t| !t.contains("table")), "superseded is excluded: {open:?}");
    assert!(open.iter().any(|t| t.contains("station")), "the later question is unanswered: {open:?}");
    assert_eq!(fake.count(0, "clientContent"), 1, "no note for the superseded question");
    assert!(crate::errands::say(&store, "replay-errand", "Yes we deliver", Some("q2")).is_ok());
    assert!(wait_until(|| fake.count(0, "clientContent") >= 2).await, "the later answer is a note");
    let after = store.get("replay-errand").unwrap();
    let open = crate::errands::unanswered_questions(&after);
    let note = cc_text(&fake.of(0, "clientContent")[1]);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e19_superseded", &fake, &r, force);
    eprintln!("REPLAY e19 after={open:?} note={note}");
    assert!(open.iter().all(|t| !t.contains("table") && !t.contains("station")), "{open:?}");
    assert!(note.contains("Yes we deliver"), "{note}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Doubt N-a6: a rotation while the caller is still talking drops the stall
/// keep that the cut farewell owed. The new session reopens the turn and is
/// not told to hold them.
#[tokio::test]
async fn replay_q_rotation_while_the_caller_talks_drops_the_keep() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![
        opened(),
        vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Await("clientContent", 1),
            Step::Await("realtimeInput.activityStart", 1),
            Step::Send(model_audio(400)),
            Step::Send(out_text("再見")),
            Step::Send(go_away("1s")),
        ],
        vec![Step::Await("setup", 1), Step::Send(setup_complete())],
    ])
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(None, true)), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "stalling session");
    call.say(caller_talking(2_000));
    assert!(wait_until(|| fake.connections() == 3).await, "rotated while the caller was talking");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tried = sends_tried("stall keep");
    let started = sends_tried("activityStart");
    let (r, force) = call.hang_up().await;
    report("q_keep_dropped", &fake, &r, force);
    eprintln!("REPLAY q_keep_dropped keep={tried:?} activity={started:?}");
    assert!(started.iter().any(|s| s.contains("activityStart")), "the open turn was reopened: {started:?}");
    assert!(tried.iter().all(|s| s.starts_with('!')), "the owed keep was not sent: {tried:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Doubt N-b8: a toolResponse that fails to send still leaves a reply owed.
/// The next forced rotation asks the new session for that reply.
#[tokio::test]
async fn replay_q_failed_tool_response_still_owes_a_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    fail_sends(&[("gemini toolResponse send", 1)]);
    let mut first = opened();
    first.push(Step::Send(tool_call("c1", "check_availability", json!({ "date": "2030-01-15" }))));
    first.push(Step::Pause(1_000));
    first.push(Step::Send(go_away("1s")));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() });
    assert!(
        wait_until(|| sends_tried("rotate").iter().any(|s| s.contains("history") || s.contains("reply kick"))).await,
        "rotated after the failed send finished={} conns={} tried_tool={:?} tried_rotate={:?}",
        call.task.is_finished(),
        fake.connections(),
        sends_tried("tool"),
        sends_tried("rotate")
    );
    let tried = (sends_tried("toolResponse"), sends_tried("rotate"));
    let (r, force) = call.hang_up().await;
    report("q_tool_send", &fake, &r, force);
    eprintln!("REPLAY q_tool_send tried={tried:?}");
    assert!(tried.0.iter().any(|s| s == "!gemini toolResponse send"), "the send failed: {:?}", tried.0);
    assert!(tried.1.iter().any(|s| s == "gemini rotate reply kick send"), "a reply was still owed: {:?}", tried.1);
    assert_eq!(fake.count(0, "toolResponse"), 0);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ still-asking reminders

/// An errand whose questions reach the owner when `reach` says so.
fn reach_errand(id: &str, reach: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = saved_errand(id, false);
    if reach {
        store.set_question_hook(Arc::new(|_: &crate::errands::OwnerQuestion| true));
    }
    (root, store)
}

fn opened_then_ask(id: &str, question: &str) -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Send(ask_owner(id, question)));
    s.push(Step::Await("toolResponse", 1));
    s
}

type NotificationPermit = (String, tokio::sync::oneshot::Sender<bool>);

fn gate_errand_notifications(store: &crate::errands::ErrandStore) -> mpsc::UnboundedReceiver<NotificationPermit> {
    let (sends, sent) = mpsc::unbounded_channel();
    store.set_question_notifier(Arc::new(move |q, delivery| {
        let (allow, permit) = tokio::sync::oneshot::channel();
        sends.send((q.question_id, allow)).unwrap();
        Box::pin(async move {
            if matches!(permit.await, Ok(true)) {
                let _ = delivery.send(());
            }
        })
    }));
    sent
}

/// The websocket keeps processing turns while general notification delivery
/// is pending. Only a successful send unblocks the tool with `sent`.
#[tokio::test]
async fn replay_errand_notification_ack_then_console_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-notify", false);
    let mut sent = gate_errand_notifications(&store);
    let mut script = opened();
    script.push(Step::Send(ask_owner("ask-1", "¿Prefieres dentro o fuera?")));
    script.push(Step::Send(in_text("Tenemos sitio fuera. La terraza está abierta toda la noche y ahora mismo tenemos mesas libres.")));
    script.push(Step::Await("toolResponse", 1));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(errand_opts(&store, "replay-notify"));
    let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    assert!(
        wait_until(|| {
            store.live_view("replay-notify", 0).is_some_and(|v| v["lines"].to_string().contains("Tenemos sitio fuera."))
        }).await,
        "captions keep arriving during delivery"
    );
    assert_eq!(fake.count(0, "toolResponse"), 0);
    allow.send(true).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let resp = &fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0];
    assert_eq!(resp["response"], json!({"sent": true}));
    assert!(crate::errands::say(&store, "replay-notify", "Fuera", Some("q1")).is_ok());
    assert!(wait_until(|| fake.count(0, "clientContent") >= 2).await);
    let note = cc_text(&fake.of(0, "clientContent")[1]);
    assert!(note.contains("Fuera"), "{note}");
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(fake.count(0, "toolResponse"), 1, "the owner answer was only a note");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_errand_notification_delivered_after_tool_cancellation() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-notify", false);
    let mut sent = gate_errand_notifications(&store);
    let mut script = opened();
    script.push(Step::Send(ask_owner("ask-1", "Is the terrace free?")));
    script.push(Step::Send(tool_cancel("ask-1")));
    script.push(Step::Send(in_text("The terrace is open all evening, and right now we have several tables available outside.")));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(errand_opts(&store, "replay-notify"));
    let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    assert!(
        wait_until(|| store.live_view("replay-notify", 0).is_some_and(|v| v["lines"].to_string().contains("The terrace is open"))).await,
        "the session handled the tool cancellation before the next caption"
    );
    assert_eq!(still_asking_notes(&fake, 0), 0, "delivery is still pending");
    allow.send(true).unwrap();
    assert!(wait_until(|| still_asking_notes(&fake, 0) == 1).await, "delivery is noted even though the tool was cancelled");
    assert!(crate::errands::say(&store, "replay-notify", "The terrace", Some("q1")).is_ok());
    assert!(wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains("The terrace"))).await);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(still_asking_notes(&fake, 0), 1);
    assert_eq!(fake.count(0, "toolResponse"), 0);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_errand_notification_same_question_before_delivery() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-notify", false);
    let mut sent = gate_errand_notifications(&store);
    let mut script = opened();
    let (repeat, ready) = tokio::sync::oneshot::channel();
    script.push(Step::Send(ask_owner("ask-1", "¿Podemos esperar?")));
    script.push(Step::AwaitSignal(ready));
    script.push(Step::Send(ask_owner("ask-2", "¿Podemos esperar?")));
    let fake = Fake::start(vec![script]).await;
    let call = Call::start(errand_opts(&store, "replay-notify"));
    let (first, mut old_permit) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    assert_eq!(first, "q1");
    repeat.send(()).unwrap();
    let (second, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    assert_eq!(second, "q2");
    tokio::time::timeout(Duration::from_secs(1), old_permit.closed()).await.expect("the second question cancels the first send");
    allow.send(false).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
    let responses = fake.of(0, "toolResponse");
    for v in &responses {
        assert!(v["toolResponse"]["functionResponses"][0]["response"].get("sent").is_none(), "{v}");
    }
    assert!(responses.iter().any(|v| {
        let r = &v["toolResponse"]["functionResponses"][0];
        r["id"] == "ask-2" && r["response"]["owner_available"] == false && r["response"]["instruction"].is_string()
    }));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_errand_notification_final_answer_when_sent_response_fails() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    fail_sends(&[("gemini toolResponse send", 1)]);
    let (root, store) = reach_errand("replay-notify", false);
    let mut sent = gate_errand_notifications(&store);
    let fake = Fake::start(vec![opened_then_ask("ask-1", "Puis-je réserver la terrasse ?")]).await;
    let call = Call::start(errand_opts(&store, "replay-notify"));
    let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    allow.send(true).unwrap();
    assert!(wait_until(|| sends_tried("gemini toolResponse send").iter().any(|s| s.starts_with('!'))).await);
    assert_eq!(fake.count(0, "toolResponse"), 0);
    assert!(crate::errands::say(&store, "replay-notify", "Oui", Some("q1")).is_ok());
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the final reply completes the tool call");
    let r = &fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0];
    assert_eq!(r["id"], "ask-1");
    assert_eq!(r["response"]["answer"], "Oui");
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(fake.count(0, "toolResponse"), 1);
    assert_eq!(fake.count(0, "clientContent"), 1, "only the initial kick is a note");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A question already with the owner, and the store only says it will wait:
/// the AI's turn after it (the one that tells them it is asking) gets one note
/// that names the question, as every turn of theirs does while it waits — a
/// model told once, turns ago, answered the question itself.
#[tokio::test]
async fn replay_still_asking_wait_names_the_question_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-wait", true);
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(STORE_WAITS)));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-wait"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the sent notice goes out");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 7).await, "the turn after \"I'll wait\" was delivered");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = still_asking_notes(&fake, 0);
    let texts: Vec<String> = fake.of(0, "clientContent").iter().map(cc_text).collect();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_wait", &fake, &r, force);
    assert_eq!(notes, 1, "one note for the turn after \"I'll wait\": {texts:?}");
    assert!(texts.iter().any(|t| t.contains("«Is 7 pm fine?»")), "{texts:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A question already with the owner, and the store asks again — a question
/// mark, in two scripts. One note per chase. "I'll wait" is the other test.
#[tokio::test]
async fn replay_still_asking_chase_question_reminds_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-chase", true);
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Which time?")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("أي وقت؟")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-chase"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the sent notice goes out");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") >= 1).await, "store asked in English");
    assert!(wait_until(|| fake.sent() >= 7).await, "the English chase turn was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(still_asking_notes(&fake, 0), 1, "an English question mark reminds once");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") >= 2).await, "store asked in Arabic");
    assert!(wait_until(|| fake.sent() >= 10).await, "the Arabic chase turn was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let notes = still_asking_notes(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_chase", &fake, &r, force);
    assert_eq!(notes, 2, "an Arabic question mark reminds once more, not again for the same turn");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A chase note that fails to send does not use up the shared count: after
/// one failure, eight later chases still land (the cap), not seven.
#[tokio::test]
async fn replay_still_asking_failed_send_does_not_count() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    fail_sends(&[("gemini errand still-asking reminder send", 1)]);
    let (root, store) = reach_errand("replay-fail", true);
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    for i in 1..=9 {
        s.push(Step::Await("realtimeInput.activityEnd", i));
        s.push(Step::Send(in_text(if i == 1 { "Which time?" } else { "أي وقت؟" })));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(turn_complete()));
    }
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-fail"));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the sent notice goes out");
    for i in 1..=9 {
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") >= i).await, "store turn {i}");
        assert!(wait_until(|| fake.sent() >= 4 + (i as u64) * 3).await, "model turn {i} delivered");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let notes = still_asking_notes(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_fail", &fake, &r, force);
    assert_eq!(notes, crate::errands::STILL_ASKING_REMINDERS_MAX as usize, "a failed send does not use a count");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// The model drops the ask (including one that already reached the owner,
/// which is not in tool_open): one note, and no second without another turn.
#[tokio::test]
async fn replay_still_asking_cancel_reminds_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-cancel", true);
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    s.push(Step::Send(tool_cancel("q1")));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-cancel"));
    assert!(wait_until(|| still_asking_notes(&fake, 0) == 1).await, "the dropped ask is noted once");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let notes = still_asking_notes(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_cancel", &fake, &r, force);
    assert_eq!(notes, 1, "cancellation sends one note, not a second");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Cancellation and the note after later turns share one count. Nine more
/// turns of the store waiting do not push it past the cap.
#[tokio::test]
async fn replay_still_asking_both_paths_share_the_cap() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("replay-cap", true);
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    s.push(Step::Send(tool_cancel("q1")));
    for i in 1..=9 {
        s.push(Step::Await("realtimeInput.activityEnd", i));
        s.push(Step::Send(in_text(STORE_WAITS)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(turn_complete()));
    }
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-cap"));
    assert!(wait_until(|| still_asking_notes(&fake, 0) == 1).await, "cancellation notes once before the store speaks");
    for i in 1..=9 {
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") >= i).await, "store turn {i}");
        // Let that model turn finish before the next of the store's, so the
        // turns are not merged into one.
        assert!(wait_until(|| fake.sent() >= 5 + (i as u64) * 3).await, "model turn {i} delivered");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = still_asking_notes(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_cap", &fake, &r, force);
    assert_eq!(notes, crate::errands::STILL_ASKING_REMINDERS_MAX as usize, "both paths together stop at the cap");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A later turn that said nothing (an open tool: `tool_quiet`, the same gate
/// as `dropped_turn` and `gated_turn`) does not add a note, even though the
/// model already dropped an ask and the store has spoken since.
#[tokio::test]
async fn replay_still_asking_quiet_turn_does_not_remind() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    hold_tools();
    let (root, store) = reach_errand("replay-quiet", false);
    let n = Arc::new(AtomicU64::new(0));
    let n2 = n.clone();
    store.set_question_hook(Arc::new(move |_: &crate::errands::OwnerQuestion| n2.fetch_add(1, Ordering::Relaxed) == 0));
    let mut s = opened_then_ask("q1", "Is 7 pm fine?");
    s.push(Step::Send(tool_cancel("q1")));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(STORE_WAITS)));
    s.push(Step::Send(ask_owner("q2", "Window or aisle?")));
    s.push(Step::Pause(300));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-quiet"));
    assert!(wait_until(|| still_asking_notes(&fake, 0) == 1).await, "cancellation notes once");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 9).await, "the quiet turn was delivered");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = still_asking_notes(&fake, 0);
    release_tools();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("still_asking_quiet", &fake, &r, force);
    assert_eq!(notes, 1, "a quiet turn after a dropped ask must not remind again");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E24 plus a latency-pairing sequence: server VAD, two caller turns, the
/// second after the server says the line was interrupted. Each finished
/// sentence pairs with the reply that follows it. The opening is not a reply.
#[tokio::test]
async fn replay_e24_reply_latency_pairs_server_vad_and_barge_in() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    // caller_turn is 90 frames (10 quiet + 30 voice + 50 silence) = 45 chunks
    // of 40 ms. 40 chunks is past the local end (700 ms of the trailing silence).
    let mut s = opened();
    s.push(Step::Await("realtimeInput.audio", 40));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(json!({ "serverContent": { "interrupted": true } })));
    s.push(Step::Await("realtimeInput.audio", 80));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Pause(200));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, server_vad: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    let _ = take_measured();
    call.say(caller_turn(600));
    let opening = call.downlink.load(Ordering::Relaxed);
    assert!(
        wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await,
        "the first reply plays"
    );
    call.say(caller_turn(600));
    let after_first = call.downlink.load(Ordering::Relaxed);
    assert!(
        wait_until(|| call.downlink.load(Ordering::Relaxed) > after_first).await,
        "the reply after the barge-in plays"
    );
    let measured = take_measured();
    let (r, force) = call.hang_up().await;
    report("e24_reply_latency_pairs", &fake, &r, force);
    assert!(
        measured.len() >= 2,
        "each finished sentence pairs, including the one after the barge-in: {measured:?}"
    );
    assert!(
        measured.iter().any(|(_ms, end, _)| *end == "server" || *end == "local"),
        "a paired reply is measured, not dropped: {measured:?}"
    );
    assert!(
        measured.iter().all(|(ms, end, _)| !(*end == "server_est" && *ms == 700)),
        "a turn the local count saw is not the fixed 700 estimate: {measured:?}"
    );
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ E23–E25
// E20 (still-asking, cap 8) is already replay_still_asking_*. E21 and E22 are not this task.

/// 20 ms frames of a sum of sines at 16 kHz. A ringing tone lives in 350–520 Hz;
/// a voice does not.
fn sine_frames(parts: &[(f64, f64)], ms: u32) -> Vec<Vec<u8>> {
    let n = 16 * ms as usize;
    let mut pcm = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / 16_000.0;
        let s: f64 = parts.iter().map(|(hz, a)| a * (2.0 * std::f64::consts::PI * hz * t).sin()).sum();
        pcm.extend_from_slice(&(s.clamp(-32_000.0, 32_000.0) as i16).to_le_bytes());
    }
    pcm.chunks(640).filter(|c| c.len() == 640).map(|c| c.to_vec()).collect()
}

fn silence_frames(ms: u32) -> Vec<Vec<u8>> {
    (0..ms / 20).map(|_| vec![0u8; 640]).collect()
}

/// RMS of one uplink chunk the session forwarded. Silence is 0.
fn uplink_rms(v: &Value) -> f64 {
    use base64::Engine as _;
    let data = v.pointer("/realtimeInput/audio/data").and_then(Value::as_str).unwrap_or("");
    let Ok(pcm) = super::B64.decode(data) else {
        return -1.0;
    };
    if pcm.len() < 2 {
        return -1.0;
    }
    let mut sum = 0.0f64;
    let mut n = 0.0f64;
    for b in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([b[0], b[1]]) as f64;
        sum += s * s;
        n += 1.0;
    }
    if n == 0.0 { -1.0 } else { (sum / n).sqrt() }
}

fn notes_with(fake: &Fake, mark: &str) -> Vec<String> {
    fake.of(0, "clientContent").iter().map(cc_text).filter(|t| t.contains(mark)).collect()
}

/// The follow-note, so an incoming call leaves its base languages. The call
/// opens in English and notes are the English ones, whatever the setting.
fn follow_prompt() -> String {
    let note = crate::prompts::pack(crate::locale::Lang::En).auto_language_note.clone();
    format!("{SYS}\n{note}")
}

fn en_plan(extra: &[crate::locale::Lang]) -> CallLangPlan {
    CallLangPlan {
        opening: Some(crate::locale::Lang::En),
        prompt_lang: Some(crate::locale::Lang::En),
        base_langs: extra.to_vec(),
        ..CallLangPlan::default()
    }
}

fn lang_opts(plan: CallLangPlan) -> Opts {
    Opts { persona: true, system: Some(follow_prompt()), lang_plan: plan, ..Opts::default() }
}

/// One finished caller turn, then a short model reply, so the language check runs.
fn said_then(script: &mut Vec<Step>, n: usize, text: &str) {
    script.push(Step::Await("realtimeInput.activityEnd", n));
    script.push(Step::Send(in_text(text)));
    script.push(Step::Send(model_audio(200)));
    script.push(Step::Send(turn_complete()));
}

const SWITCH_MARK: &str = "now speaking";
const DRIFT_MARK: &str = "came out in another language";
const JA_SENTENCE: &str = "すみません、宅配便です。今ご自宅にいらっしゃいますか？";
const JA_AI: &str = "では、管理人室に預けておきますので、後で受け取ってください。";
const ES_1: &str = "Hola, buenas tardes, le llamo de la empresa de mensajería por un paquete para el señor.";
const ES_2: &str = "Si no está en casa, lo dejo en la portería y él lo recoge después.";
const EN_SENTENCE: &str = "I need to know if you are at home right now.";

fn multilingual_call_opts() -> Opts {
    use crate::locale::Lang;
    lang_opts(CallLangPlan { opening: Some(Lang::ZhTw), ..en_plan(&[Lang::En, Lang::Es]) })
}

fn opened_with_caller_introduction() -> (Vec<Step>, tokio::sync::oneshot::Receiver<()>) {
    let mut script = opened();
    // The first caller turn was transcribed in the opening language. Finish
    // processing its reply before the test starts the next caller turn.
    said_then(&mut script, 1, "莫西莫西。這裡是快遞公司。");
    let (done, read) = tokio::sync::oneshot::channel();
    script.push(Step::Sync(done));
    (script, read)
}

async fn wait_for_caller_introduction(call: &Call, read: tokio::sync::oneshot::Receiver<()>) {
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, read)
        .await
        .expect("introduction reply timed out")
        .expect("introduction reply was not processed");
}

async fn replay_late_opening_turn(
    second: (&str, &str, &str),
    third: (&str, &str),
    expected_switch: Option<&str>,
    after_turn_complete: bool,
    input_finished: bool,
) {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text(second.0)));
    s.push(Step::Send(model_audio(200)));
    let tail = if input_finished {
        json!({ "serverContent": { "inputTranscription": { "text": second.1, "finished": true } } })
    } else {
        in_text(second.1)
    };
    if after_turn_complete {
        s.push(Step::Send(out_text(second.2)));
        s.push(Step::Send(turn_complete()));
        s.push(Step::Send(tail));
    } else {
        s.push(Step::Send(tail));
        s.push(Step::Send(out_text(second.2)));
        s.push(Step::Send(turn_complete()));
    }
    let (second_done, second_read) = tokio::sync::oneshot::channel();
    s.push(Step::Sync(second_done));
    s.push(Step::Await("realtimeInput.activityEnd", 3));
    s.push(Step::Send(in_text(third.0)));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text(third.1)));
    s.push(Step::Send(turn_complete()));
    let (third_done, third_read) = tokio::sync::oneshot::channel();
    s.push(Step::Sync(third_done));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, second_read).await.expect("second reply timed out").expect("second reply was not processed");
    let early_switch = notes_with(&fake, SWITCH_MARK);
    let early_drift = notes_with(&fake, DRIFT_MARK);
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, third_read).await.expect("third reply timed out").expect("third reply was not processed");
    let (r, force) = call.hang_up().await;
    report("late_opening_turn", &fake, &r, force);
    assert!(early_switch.is_empty(), "one later foreign sentence cannot switch: {early_switch:?}");
    assert!(early_drift.is_empty(), "following the caller on that turn is not drift: {early_drift:?}");
    let switches = notes_with(&fake, SWITCH_MARK);
    match expected_switch {
        Some(lang) => assert!(
            switches.len() == 1 && switches[0].contains(lang),
            "two consecutive sentences should switch to {lang}: {switches:?}"
        ),
        None => assert!(switches.is_empty(), "returning to the opening language cannot switch: {switches:?}"),
    }
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(drift.is_empty(), "both replies followed the caller: {drift:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

const LATE_JAPANESE: (&str, &str, &str) = (
    "お荷物を",
    "お届けに来たのですが、明日の午前中はご在宅ですか？",
    "はい、午前中は家にいます。よろしくお願いします。",
);

#[tokio::test]
async fn replay_language_follow_after_greeting_waits_to_correct_the_wrong_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (mut s, intro_read) = opened_with_caller_introduction();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (send_final, final_ready) = tokio::sync::oneshot::channel();
    let (final_done, final_read) = tokio::sync::oneshot::channel();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("네, 오전에는 집에 있을 거예요. 감사합니다.")),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
        Step::AwaitSignal(final_ready),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Sync(final_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, reply_read).await.expect("reply timed out").expect("reply was not processed");
    let early_drift = notes_with(&fake, DRIFT_MARK);
    send_final.send(()).expect("waiting for the transcript");
    tokio::time::timeout(WAIT, final_read).await.expect("final transcript timed out").expect("final transcript was not processed");
    let (r, force) = call.hang_up().await;
    assert!(early_drift.is_empty(), "drift was checked before the caller finished: {early_drift:?}");
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(drift.len() == 1 && drift[0].contains("Chinese"), "the completed transcript confirms a genuine drift: {drift:?}");
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_keeps_interrupted_fragments_together() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (cut_done, cut_read) = tokio::sync::oneshot::channel();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (next_done, next_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text("宅配便です。明日の午前中にお届けに伺います。")),
        Step::Send(model_audio(200)),
        Step::Send(in_text("その時間にご在宅でしたら、")),
        Step::Send(json!({ "serverContent": { "interrupted": true } })),
        Step::Send(turn_complete()),
        Step::Sync(cut_done),
        Step::Await("realtimeInput.activityEnd", 3),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": "玄関でお荷物を受け取っていただけますか？", "finished": true } } })),
        Step::Send(model_audio(200)),
        Step::Send(out_text(LATE_JAPANESE.2)),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
    ]);
    said_then(&mut s, 4, "では、午前中にお届けに伺います。");
    s.push(Step::Sync(next_done));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, cut_read).await.expect("cut reply timed out").expect("cut reply was not processed");
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, reply_read).await.expect("resumed reply timed out").expect("resumed reply was not processed");
    let premature = notes_with(&fake, SWITCH_MARK);
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, next_read).await.expect("next reply timed out").expect("next reply was not processed");
    let (r, force) = call.hang_up().await;
    assert!(premature.is_empty(), "fragments across the interruption count as one turn: {premature:?}");
    let switches = notes_with(&fake, SWITCH_MARK);
    assert!(switches.len() == 1 && switches[0].contains("Japanese"), "the next complete caller turn switches: {switches:?}");
    assert!(notes_with(&fake, DRIFT_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_keeps_followup_through_a_tool_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (tool_done, tool_read) = tokio::sync::oneshot::channel();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(120)),
        Step::Send(tool_call("opening-tool", "check_availability", json!({ "date": "2030-01-15" }))),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Send(turn_complete()),
        Step::Sync(tool_done),
        Step::Await("toolResponse", 1),
        Step::Send(model_audio(200)),
        Step::Send(out_text(LATE_JAPANESE.2)),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { appointments: Some(appt_session()), ..multilingual_call_opts() });
    wait_for_caller_introduction(&call, intro_read).await;
    hold_tools();
    call.say(caller_turn(600));
    let tool_turn = tokio::time::timeout(WAIT, tool_read).await;
    release_tools();
    tool_turn.expect("tool turn timed out").expect("tool turn was not processed");
    tokio::time::timeout(WAIT, reply_read).await.expect("reply timed out").expect("reply was not processed");
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(drift.is_empty(), "the audible reply still follows the caller: {drift:?}");
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_japanese() {
    replay_late_opening_turn(
        LATE_JAPANESE,
        ("では、午前中にお届けに伺います。", "はい、朝から家にいますので、よろしくお願いします。"),
        Some("Japanese"),
        true,
        true,
    )
    .await;
}

#[tokio::test]
async fn replay_language_follow_after_greeting_korean() {
    replay_late_opening_turn(
        ("택배", " 기사입니다. 내일 오전에 집에 계세요?", "네, 오전에는 집에 있을 거예요. 감사합니다."),
        ("그럼 내일 오전에 다시 가져다 드리겠습니다.", "좋습니다. 내일 오전에 뵙겠습니다."),
        Some("Korean"),
        false,
        true,
    )
    .await;
}

#[tokio::test]
async fn replay_language_follow_after_greeting_thai() {
    replay_late_opening_turn(
        ("", "สวัสดีครับผมเป็นคนส่งของมีพัสดุมาส่งอยู่หน้าบ้านครับ", "ได้ค่ะ ฝากไว้ที่นิติบุคคลได้เลยค่ะ ขอบคุณค่ะ"),
        ("ครับ ผมจะฝากพัสดุไว้ที่นิติบุคคลนะครับ", "ได้ค่ะ เดี๋ยวจะลงไปรับพัสดุนะคะ ขอบคุณค่ะ"),
        Some("Thai"),
        true,
        false,
    )
    .await;
}

#[tokio::test]
async fn replay_language_follow_after_greeting_returns_to_opening() {
    replay_late_opening_turn(
        LATE_JAPANESE,
        ("那我明天上午把包裹送到管理室。", "好，謝謝你，我上午會去管理室拿包裹。"),
        None,
        true,
        false,
    )
    .await;
}

#[tokio::test]
async fn replay_language_follow_after_greeting_spanish() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    said_then(&mut s, 1, "Hola. Le habla Ana de QRS.");
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let switched = wait_until(|| !notes_with(&fake, SWITCH_MARK).is_empty()).await;
    let (r, force) = call.hang_up().await;
    let notes = notes_with(&fake, SWITCH_MARK);
    report("language_follow_spanish", &fake, &r, force);
    assert!(switched && notes.len() == 1 && notes[0].contains("Spanish"), "the first introduction switches: {notes:?}");
    assert!(notes_with(&fake, DRIFT_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_settles_wrong_reply_after_timeout() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("네, 오전에는 집에 있을 거예요. 감사합니다.")),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, reply_read).await.expect("reply timed out").expect("reply was not processed");
    let early_drift = notes_with(&fake, DRIFT_MARK);
    fast_clock();
    tokio::time::sleep(Duration::from_secs(5)).await;
    tokio::time::resume();
    let reminded = wait_until(|| !notes_with(&fake, DRIFT_MARK).is_empty()).await;
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(early_drift.is_empty(), "drift waited for late transcript first: {early_drift:?}");
    assert!(reminded && drift.len() == 1 && drift[0].contains("Chinese"), "wrong reply must settle on timeout: {drift:?}");
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_settles_wrong_reply_on_next_caller_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (next_done, next_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("네, 오전에는 집에 있을 거예요. 감사합니다.")),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
        Step::Await("realtimeInput.activityEnd", 3),
        Step::Send(in_text("那我明天再打電話聯絡您。")),
        Step::Send(model_audio(200)),
        Step::Send(out_text("好的，沒問題，謝謝您的來電。")),
        Step::Send(turn_complete()),
        Step::Sync(next_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, reply_read).await.expect("reply timed out").expect("reply was not processed");
    assert!(notes_with(&fake, DRIFT_MARK).is_empty(), "drift waits while the transcript is still open");
    call.say(caller_turn(600));
    let reminded = wait_until(|| !notes_with(&fake, DRIFT_MARK).is_empty()).await;
    tokio::time::timeout(WAIT, next_read).await.expect("next reply timed out").expect("next reply was not processed");
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(reminded && drift.len() == 1 && drift[0].contains("Chinese"), "next caller turn must settle the wrong reply: {drift:?}");
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_skips_drift_when_ai_speaks_again_before_finish() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (second_ai_done, second_ai_read) = tokio::sync::oneshot::channel();
    let (final_done, final_read) = tokio::sync::oneshot::channel();
    let (third_done, third_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("はい、午前中は家にいます。")),
        Step::Send(turn_complete()),
        // AI speaks a second segment while the caller transcript is still pending.
        Step::Send(model_audio(200)),
        Step::Send(out_text("よろしくお願いします。またご連絡ください。")),
        Step::Send(turn_complete()),
        Step::Sync(second_ai_done),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Sync(final_done),
        Step::Await("realtimeInput.activityEnd", 3),
        Step::Send(in_text("では、午前中にお届けに伺います。")),
        Step::Send(model_audio(200)),
        Step::Send(out_text("はい、朝から家にいますので、よろしくお願いします。")),
        Step::Send(turn_complete()),
        Step::Sync(third_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, second_ai_read).await.expect("second AI turn timed out").expect("second AI turn was not processed");
    let mid_drift = notes_with(&fake, DRIFT_MARK);
    tokio::time::timeout(WAIT, final_read).await.expect("final transcript timed out").expect("final transcript was not processed");
    let early_switches = notes_with(&fake, SWITCH_MARK);
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, third_read).await.expect("third turn timed out").expect("third turn was not processed");
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    let switches = notes_with(&fake, SWITCH_MARK);
    assert!(mid_drift.is_empty(), "extra AI turn during deferral must share the deferred check: {mid_drift:?}");
    assert!(drift.is_empty(), "both matching Japanese turns must not trigger drift: {drift:?}");
    assert!(early_switches.is_empty(), "one Japanese turn cannot switch yet: {early_switches:?}");
    assert!(switches.len() == 1 && switches[0].contains("Japanese"), "second Japanese turn still switches: {switches:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_keeps_drift_when_finish_arrives_mid_generation() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (final_done, final_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("네, 오전에는 집에 있을 거예요. 감사합니다.")),
        Step::Send(turn_complete()),
        // AI starts generating another turn before the caller's final transcript arrives.
        Step::Send(model_audio(200)),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Send(out_text("好的，沒問題，我會轉達的。")),
        Step::Send(turn_complete()),
        Step::Sync(final_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, final_read).await.expect("second AI turn timed out").expect("second AI turn was not processed");
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(
        drift.len() == 1 && drift[0].contains("Chinese"),
        "deferred drift must survive finished arriving mid-generation: {drift:?}"
    );
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_ignores_late_finish_from_previous_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (reply_done, reply_read) = tokio::sync::oneshot::channel();
    let (final_done, final_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        // A very late `finished: true` belonging to turn 1 arrives after turn 2 starts.
        Step::Send(json!({ "serverContent": { "inputTranscription": { "finished": true } } })),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text(LATE_JAPANESE.2)),
        Step::Send(turn_complete()),
        Step::Sync(reply_done),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Sync(final_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, reply_read).await.expect("reply timed out").expect("reply was not processed");
    let early_drift = notes_with(&fake, DRIFT_MARK);
    tokio::time::timeout(WAIT, final_read).await.expect("final transcript timed out").expect("final transcript was not processed");
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    assert!(early_drift.is_empty(), "late finish from turn 1 must not commit turn 2 half-sentence: {early_drift:?}");
    assert!(drift.is_empty(), "completed Japanese turn must not trigger drift: {drift:?}");
    assert!(notes_with(&fake, SWITCH_MARK).is_empty());
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

#[tokio::test]
async fn replay_language_follow_after_greeting_retries_failed_drift_send() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    fail_sends(&[("gemini persona language drift note send", 1)]);
    crate::locales_store::testing::use_builtin();
    let (final_done, final_read) = tokio::sync::oneshot::channel();
    let (mut s, intro_read) = opened_with_caller_introduction();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text(LATE_JAPANESE.0)),
        Step::Send(model_audio(200)),
        Step::Send(out_text("네, 오전에는 집에 있을 거예요. 감사합니다.")),
        Step::Send(turn_complete()),
        Step::Send(json!({ "serverContent": { "inputTranscription": { "text": LATE_JAPANESE.1, "finished": true } } })),
        Step::Sync(final_done),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(multilingual_call_opts());
    wait_for_caller_introduction(&call, intro_read).await;
    call.say(caller_turn(600));
    tokio::time::timeout(WAIT, final_read).await.expect("final transcript timed out").expect("final transcript was not processed");
    let retried = wait_until(|| !notes_with(&fake, DRIFT_MARK).is_empty()).await;
    let (r, force) = call.hang_up().await;
    let drift = notes_with(&fake, DRIFT_MARK);
    let tried = sends_tried("language drift");
    assert!(retried && drift.len() == 1 && drift[0].contains("Chinese"), "failed drift send must retry: {drift:?} tried={tried:?}");
    assert!(tried.iter().any(|s| s.starts_with('!')), "first drift send should have failed: {tried:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E23: an appointment call-back says nothing while it rings. A ringing tone is
/// not the callee: Gemini hears silence, the model's audio is held, and no cue
/// goes out. After a voice and a pause, the cue goes out and the held reply plays.
#[tokio::test]
async fn replay_e23_ringing_holds_the_reply_until_the_callee_speaks() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("realtimeInput.audio", 8),
        Step::Send(model_audio(400)),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(200)),
    ]])
    .await;
    let call = Call::start(Opts { persona: true, callback: true, server_vad: true, ..Opts::default() });
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await, "setup");
    let mut ring = sine_frames(&[(440.0, 9_000.0), (480.0, 9_000.0)], 1_000);
    ring.extend(silence_frames(1_000));
    call.say(ring);
    assert!(wait_until(|| fake.sent() >= 2).await, "the model's ring-time audio was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let during = fake.of(0, "realtimeInput.audio");
    let during_n = fake.count(0, "clientContent");
    let held = call.downlink.load(Ordering::Relaxed);
    assert!(!during.is_empty(), "ringing audio was forwarded");
    assert!(during.iter().all(|v| uplink_rms(v) == 0.0), "a ringing tone reaches Gemini as silence");
    assert_eq!(during_n, 0, "no cue while it rings");
    assert_eq!(held, 0, "the model's audio is held while it rings");
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "clientContent") >= 1).await, "the cue goes out once the callee has spoken");
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the held reply plays after the callee speaks");
    let kick = cc_text(&fake.of(0, "clientContent")[0]);
    let (r, force) = call.hang_up().await;
    report("e23_ring", &fake, &r, force);
    assert!(kick.contains("picked up and spoken"), "the cue is the pickup kick, not an opening: {kick}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E24: the first turn with content, one whole sentence in another language,
/// switches at once. A hello before it is not that turn.
#[tokio::test]
async fn replay_e24_first_foreign_sentence_switches() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    said_then(&mut s, 1, "Hi.");
    said_then(&mut s, 2, JA_SENTENCE);
    s.push(Step::Pause(200));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 6).await, "the hello turn was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(notes_with(&fake, SWITCH_MARK).is_empty(), "a hello does not switch: {:?}", notes_with(&fake, SWITCH_MARK));
    call.say(caller_turn(600));
    assert!(wait_until(|| !notes_with(&fake, SWITCH_MARK).is_empty()).await, "the first whole foreign sentence switches");
    let notes = notes_with(&fake, SWITCH_MARK);
    let (r, force) = call.hang_up().await;
    report("e24_first_foreign", &fake, &r, force);
    assert_eq!(notes.len(), 1, "one switch note: {notes:?}");
    assert!(notes[0].contains("Japanese"), "switches to Japanese: {}", notes[0]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// The notes of `mark` on connection `conn` that ask for a reply at once.
fn asks_at_once(fake: &Fake, conn: usize, mark: &str) -> usize {
    fake.of(conn, "clientContent")
        .iter()
        .filter(|v| cc_text(v).contains(mark) && v.pointer("/clientContent/turnComplete") == Some(&json!(true)))
        .count()
}

const REDO_MARK: &str = "Your reply was stopped because it was not in that language";
const LET_GO_MARK: &str = "you had not begun to keep them on it";

/// The caller's first whole sentence moves the call and the model has begun to
/// answer it in the old language: that reply is stopped and asked for in theirs,
/// once, and the reply that follows is heard.
#[tokio::test]
async fn replay_redo_a_reply_in_the_old_language_is_asked_for_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(JA_SENTENCE)));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("I understand this")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Await("clientContent", 2));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(interrupted()));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text(JA_AI)));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| asks_at_once(&fake, 0, REDO_MARK) == 1).await, "the reply is asked for again: {:?}", notes_with(&fake, SWITCH_MARK));
    let at_cut = call.downlink.load(Ordering::Relaxed);
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > at_cut).await, "the new reply is heard");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = notes_with(&fake, SWITCH_MARK);
    let drift = notes_with(&fake, DRIFT_MARK);
    let (r, force) = call.hang_up().await;
    report("redo_language", &fake, &r, force);
    assert_eq!(notes.len(), 1, "told once: {notes:?}");
    assert!(notes[0].contains("Japanese"), "{notes:?}");
    assert!(drift.is_empty(), "{drift:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// The AI's words of a stopped reply and of the one after it, on a call whose caller says
/// `said`: `script` goes on once that reply is asked for.
async fn redo_call(said: &str, began: &str, script: Vec<Step>, more: Vec<Vec<Step>>) -> (Fake, Call, Arc<StdMutex<String>>) {
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.extend([Step::Send(in_text(said)), Step::Send(model_audio(200)), Step::Send(out_text(began)), Step::Await("clientContent", 2)]);
    s.extend([Step::Send(interrupted()), Step::Send(turn_complete())]);
    s.extend(script);
    let mut scripts = vec![s];
    scripts.extend(more);
    let fake = Fake::start(scripts).await;
    let words: Arc<StdMutex<String>> = Arc::default();
    let call = Call::start(Opts { transcript: Some(words.clone()), ..lang_opts(en_plan(&[])) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| asks_at_once(&fake, 0, REDO_MARK) == 1).await, "asked for again");
    (fake, call, words)
}

/// Their language is new to the AI's speech-to-text, so a new session is due in the next
/// pause: not between the stopped reply and the one asked for, which would be lost with
/// the old session. The half line nobody heard is not in the record.
#[tokio::test]
async fn replay_redo_no_new_session_before_the_reply_asked_for() {
    let _one = ONE_AT_A_TIME.lock().await;
    let reply = "وعليكم السلام، سأبلغ سام أن الطرد وصل.";
    let then = vec![Step::Pause(900), Step::Send(model_audio(300)), Step::Send(out_text(reply)), Step::Send(turn_complete())];
    let (fake, call, words) = redo_call(
        "السلام عليكم، أنا من شركة التوصيل وعندي طرد لكم اليوم، هل أنتم في البيت؟",
        "I understand, I'll",
        then,
        vec![vec![Step::Await("setup", 1), Step::Send(setup_complete())]],
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let early = fake.connections();
    let heard = wait_until(|| words.lock().unwrap().contains(reply)).await;
    let switched = wait_until(|| fake.connections() == 2).await;
    let written = words.lock().unwrap().clone();
    let (r, force) = call.hang_up().await;
    report("redo_no_new_session", &fake, &r, force);
    assert_eq!(early, 1);
    assert!(heard, "{written}");
    assert!(switched, "in the pause after it");
    assert!(!written.contains("I understand"), "{written}");
}

/// They change language and say goodbye in one breath: the reply asked for is not taken for
/// our goodbye said twice.
#[tokio::test]
async fn replay_redo_at_a_goodbye_is_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    let reply = "かしこまりました。失礼いたします。";
    let then = vec![Step::Pause(400), Step::Send(model_audio(300)), Step::Send(out_text(reply)), Step::Send(turn_complete())];
    let (fake, call, words) = redo_call("宅配便です。荷物は管理人室に預けておきました。ありがとうございました、さようなら。", "Thank you, have a", then, vec![]).await;
    let heard = wait_until(|| words.lock().unwrap().contains(reply)).await;
    let written = words.lock().unwrap().clone();
    let (r, force) = call.end_within(Duration::from_secs(30)).await;
    report("redo_goodbye", &fake, &r, force);
    assert!(heard, "{written}");
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
}

/// No sound of the reply asked for: it is asked for once more after two seconds.
#[tokio::test]
async fn replay_redo_with_no_sound_is_asked_for_once_more() {
    let _one = ONE_AT_A_TIME.lock().await;
    let then = vec![Step::Await("clientContent", 3), Step::Send(model_audio(300)), Step::Send(out_text(JA_AI)), Step::Send(turn_complete())];
    let (fake, call, words) = redo_call(JA_SENTENCE, "I understand this", then, vec![]).await;
    let t0 = tokio::time::Instant::now();
    assert!(wait_until(|| asks_at_once(&fake, 0, REDO_MARK) == 2).await);
    let after = t0.elapsed();
    let heard = wait_until(|| words.lock().unwrap().contains(JA_AI)).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let asked = asks_at_once(&fake, 0, REDO_MARK);
    let (r, force) = call.hang_up().await;
    report("redo_once_more", &fake, &r, force);
    assert!(after > Duration::from_millis(1500) && after < Duration::from_millis(3500), "{after:?}");
    assert!(heard);
    assert_eq!(asked, 2, "no third time");
}

/// The model answered in the caller's language by itself: nothing is stopped, the
/// change is noted in the pause after it.
#[tokio::test]
async fn replay_redo_a_reply_already_in_the_callers_language_goes_out() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    said_and_answered(&mut s, 1, JA_SENTENCE, JA_AI);
    s.push(Step::Pause(300));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| !notes_with(&fake, SWITCH_MARK).is_empty()).await, "the change is noted");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = asks_at_once(&fake, 0, REDO_MARK);
    let (r, force) = call.hang_up().await;
    report("redo_not_needed", &fake, &r, force);
    assert_eq!(asked, 0);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// A call that turns to stalling while the AI gives its ordinary reply; then the
/// caller says goodbye, `kept_first`: after one line of the stalling.
async fn stalled_then_goodbye(kept_first: bool) -> (Fake, Call, Arc<AtomicBool>) {
    let mut first = opened();
    first.push(Step::Await("realtimeInput.activityEnd", 1));
    first.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    first.push(Step::Send(model_audio(200)));
    first.push(Step::Send(out_text("I can't share any codes, but I will tell Sam.")));
    first.push(Step::Send(turn_complete()));
    let mut second = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    let mut n = 1;
    if kept_first {
        said_and_answered(&mut second, n, "I need that code now or the account is frozen.", "Oh no, which code do you mean?");
        n += 1;
    }
    second.push(Step::Await("realtimeInput.activityEnd", n));
    second.push(Step::Send(in_text("Then I cannot help you any more. Goodbye.")));
    second.push(Step::Send(model_audio(200)));
    second.push(Step::Send(out_text("Wait, hold on,")));
    second.push(Step::Pause(400));
    second.push(Step::Send(interrupted()));
    second.push(Step::Send(turn_complete()));
    second.push(Step::Send(model_audio(200)));
    second.push(Step::Send(out_text("Alright, goodbye.")));
    second.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![first, second]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let engaged = stall.engaged.clone();
    let call = Call::start(Opts { stall: Some(stall), ..lang_opts(en_plan(&[])) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "stalling switched");
    assert!(engaged.load(Ordering::Relaxed));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = fake.sent();
    call.say(caller_turn(600));
    if kept_first {
        assert!(wait_until(|| fake.sent() >= before + 4).await, "a line of the stalling");
        tokio::time::sleep(Duration::from_millis(500)).await;
        call.say(caller_turn(600));
    }
    (fake, call, engaged)
}

/// The caller leaves before the AI has said one line to keep them: the line that
/// would hold them is stopped, a goodbye is asked for, and the call ends.
#[tokio::test]
async fn replay_let_go_a_caller_who_leaves_before_the_stalling_began() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (fake, call, engaged) = stalled_then_goodbye(false).await;
    assert!(wait_until(|| asks_at_once(&fake, 1, LET_GO_MARK) == 1).await, "a goodbye is asked for: {:?}", fake.of(1, "clientContent"));
    let at_cut = call.downlink.load(Ordering::Relaxed);
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > at_cut).await, "the goodbye is heard");
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(20)).await;
    report("let_go", &fake, &r, force);
    assert!(!engaged.load(Ordering::Relaxed), "not kept: {r:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
}

/// They leave while the AI still gives the ordinary reply the stalling was
/// decided in: the switch to its prompt is called off, and nothing is cut.
#[tokio::test]
async fn replay_let_go_before_the_switch_to_the_stalling_calls_it_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("I can't share any codes,")));
    s.push(Step::Pause(400));
    s.push(Step::Send(in_text("Then I cannot help you any more. Goodbye.")));
    s.push(Step::Pause(200));
    s.push(Step::Send(out_text(" but I will tell Sam. Goodbye.")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let (engaged, judgement) = (stall.engaged.clone(), stall.judgement.clone());
    let call = Call::start(Opts { stall: Some(stall), ..lang_opts(en_plan(&[])) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| engaged.load(Ordering::Relaxed)).await, "judged");
    assert!(wait_until(|| !engaged.load(Ordering::Relaxed)).await, "let go");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (connections, asked) = (fake.connections(), asks_at_once(&fake, 0, LET_GO_MARK));
    let (r, force) = call.hang_up().await;
    report("let_go_before_switch", &fake, &r, force);
    assert_eq!((connections, asked), (1, 0));
    assert!(judgement.lock().unwrap().is_some(), "the call stays marked");
}

/// Once the AI has kept them, a goodbye is answered as before: held.
#[tokio::test]
async fn replay_let_go_not_once_the_stalling_has_begun() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let (fake, call, engaged) = stalled_then_goodbye(true).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let asked = asks_at_once(&fake, 1, LET_GO_MARK);
    let still = engaged.load(Ordering::Relaxed);
    let (r, force) = call.hang_up().await;
    report("let_go_kept", &fake, &r, force);
    assert_eq!(asked, 0);
    assert!(still, "still kept");
}

/// While the phone rings, an opening with English in it on a call that opens in
/// another language is asked for again, and only the second one is played.
#[tokio::test]
async fn replay_redo_an_opening_with_english_in_it_before_pickup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let s = vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(out_text("¿Hola? Let's hear it.")),
        Step::Await("clientContent", 2),
        Step::Send(model_audio(400)),
        Step::Send(interrupted()),
        Step::Send(turn_complete()),
        Step::Send(model_audio(200)),
        Step::Send(out_text("¿Hola?")),
        Step::Send(turn_complete()),
    ];
    let fake = Fake::start(vec![s]).await;
    let plan = CallLangPlan { opening: Some(crate::locale::Lang::Es), prompt_lang: Some(crate::locale::Lang::Es), ..CallLangPlan::default() };
    let call = Call::start(Opts { audio_open: false, ..lang_opts(plan) });
    assert!(wait_until(|| fake.sent() >= 9).await, "both openings were sent");
    tokio::time::sleep(Duration::from_millis(200)).await;
    call.open_audio();
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (kicks, played) = (fake.count(0, "clientContent"), call.downlink.load(Ordering::Relaxed));
    let (r, force) = call.hang_up().await;
    report("redo_opening", &fake, &r, force);
    assert_eq!(kicks, 2);
    assert!(played <= 200 * 32 + 640, "only the second one: {played}");
}

/// The part of the day goes with the session's prompt, and again when it changes
/// during the call.
#[tokio::test]
async fn replay_the_part_of_the_day_is_told_and_told_again_when_it_changes() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    hour::testing::set(Some(23));
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let quiet = notes_with(&fake, "[Right now]");
    hour::testing::set(Some(5));
    let told = wait_until(|| !notes_with(&fake, "It is morning").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let notes = notes_with(&fake, "[Right now]");
    hour::testing::set(None);
    let setup = fake.of(0, "setup").remove(0);
    let (r, force) = call.hang_up().await;
    report("part_of_day", &fake, &r, force);
    let part = setup.pointer("/setup/systemInstruction/parts/1/text").and_then(Value::as_str).unwrap_or_default();
    assert!(part.contains("It is night") && part.contains("no wish for a nice day"), "{setup}");
    assert!(quiet.is_empty(), "{quiet:?}");
    assert!(told && notes.len() == 1, "{notes:?}");
}

/// E24: a base language switches on one sentence, including after the call has
/// already settled in another language.
#[tokio::test]
async fn replay_e24_base_language_switches_on_one_sentence() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    said_then(&mut s, 1, EN_SENTENCE);
    said_then(&mut s, 2, JA_SENTENCE);
    s.push(Step::Pause(200));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[crate::locale::Lang::Ja])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 6).await, "the English turn was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(notes_with(&fake, SWITCH_MARK).is_empty(), "English is already the call's language");
    call.say(caller_turn(600));
    assert!(wait_until(|| !notes_with(&fake, SWITCH_MARK).is_empty()).await, "one sentence of a base language switches");
    let notes = notes_with(&fake, SWITCH_MARK);
    let (r, force) = call.hang_up().await;
    report("e24_base", &fake, &r, force);
    assert_eq!(notes.len(), 1, "one sentence, one note: {notes:?}");
    assert!(notes[0].contains("Japanese"), "the base language is Japanese: {}", notes[0]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E24: after the first turn with content, a language outside the base waits
/// for a second whole sentence.
#[tokio::test]
async fn replay_e24_later_foreign_sentence_waits_for_a_second() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    said_then(&mut s, 1, EN_SENTENCE);
    said_then(&mut s, 2, ES_1);
    said_then(&mut s, 3, ES_2);
    s.push(Step::Pause(200));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 6).await, "English delivered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 9).await, "the first Spanish sentence was delivered");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(notes_with(&fake, SWITCH_MARK).is_empty(), "one later foreign sentence does not switch");
    call.say(caller_turn(600));
    assert!(wait_until(|| !notes_with(&fake, SWITCH_MARK).is_empty()).await, "the second Spanish sentence switches");
    let notes = notes_with(&fake, SWITCH_MARK);
    let (r, force) = call.hang_up().await;
    report("e24_second", &fake, &r, force);
    assert_eq!(notes.len(), 1, "the second sentence, not the first: {notes:?}");
    assert!(notes[0].contains("Spanish"), "switches to Spanish: {}", notes[0]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E24: a drift reminder goes out at most three times, then stops.
#[tokio::test]
async fn replay_e24_drift_reminder_stops_at_three() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let mut s = opened();
    for _ in 0..4 {
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text(JA_AI)));
        s.push(Step::Send(turn_complete()));
    }
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(lang_opts(en_plan(&[])));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    assert!(wait_until(|| fake.sent() >= 15).await, "four Japanese turns were delivered");
    assert!(wait_until(|| notes_with(&fake, DRIFT_MARK).len() == 3).await, "three drift reminders");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = notes_with(&fake, DRIFT_MARK);
    let (r, force) = call.hang_up().await;
    report("e24_drift", &fake, &r, force);
    assert_eq!(notes.len(), 3, "a fourth turn does not remind: {notes:?}");
    assert!(notes.iter().all(|n| n.contains("English")), "the call stayed English: {notes:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ the caller's language from the first reply

/// A caller from abroad and the AI's first answer, in the caller's language:
/// what they say first (one whole sentence), the AI's reply, a second line of
/// each, and how the Chinese notes name the language.
struct ForeignCaller {
    first: &'static str,
    reply: &'static str,
    second: &'static str,
    reply_2: &'static str,
    zh_name: &'static str,
}

/// English, Spanish, Japanese, Korean, French, German and Thai callers.
const FOREIGN_CALLERS: [ForeignCaller; 7] = [
    ForeignCaller {
        first: "Hello, this is the bank calling about a charge on your credit card today.",
        reply: "Okay, which charge are you talking about, and how much was it?",
        second: "It was a payment of two hundred dollars at an online store this morning.",
        reply_2: "I see, and what would you like me to do about that payment?",
        zh_name: "英文",
    },
    ForeignCaller { first: ES_1, reply: "Sí, claro, puede dejarlo en la portería y lo recojo después.", second: ES_2, reply_2: "Perfecto, muchas gracias por avisarme, lo recojo esta tarde.", zh_name: "西班牙文" },
    ForeignCaller {
        first: JA_SENTENCE,
        reply: JA_AI,
        second: "では、管理人室に預けておきますので、よろしくお願いします。",
        reply_2: "はい、分かりました。後で取りに行きますので、よろしくお願いします。",
        zh_name: "日文",
    },
    ForeignCaller {
        first: "택배 기사입니다. 내일 오전에 집에 계세요?",
        reply: "네, 오전에는 집에 있을 거예요. 감사합니다.",
        second: "그럼 내일 오전에 다시 가져다 드리겠습니다.",
        reply_2: "좋습니다. 내일 오전에 뵙겠습니다.",
        zh_name: "韓文",
    },
    ForeignCaller {
        first: "Bonjour, j'ai un colis pour monsieur, je peux le laisser au gardien ?",
        reply: "D'accord, vous pouvez le laisser au gardien, je le récupère ce soir.",
        second: "Très bien, je le dépose chez le gardien dans cinq minutes.",
        reply_2: "Merci beaucoup, je passerai le chercher ce soir.",
        zh_name: "法文",
    },
    ForeignCaller {
        first: "Guten Tag, ich habe ein Paket für Sie und stehe gerade vor der Tür.",
        reply: "Gut, legen Sie es bitte beim Nachbarn ab, ich hole es heute Abend.",
        second: "Alles klar, dann gebe ich das Paket beim Nachbarn im ersten Stock ab.",
        reply_2: "Vielen Dank, ich hole es heute Abend dort ab.",
        zh_name: "德文",
    },
    ForeignCaller {
        first: "สวัสดีครับผมเป็นคนส่งของมีพัสดุมาส่งอยู่หน้าบ้านครับ",
        reply: "ได้ค่ะ ฝากไว้ที่นิติบุคคลได้เลยค่ะ ขอบคุณค่ะ",
        second: "ครับ ผมจะฝากพัสดุไว้ที่นิติบุคคลนะครับ",
        reply_2: "ได้ค่ะ เดี๋ยวจะลงไปรับพัสดุนะคะ ขอบคุณค่ะ",
        zh_name: "泰",
    },
];

const ZH_SWITCH_MARK: &str = "對方現在改講";
const ZH_DRIFT_MARK: &str = "你剛剛那句換成別的語言了";

/// The prompt an owner who speaks Traditional Chinese gets, answering as the
/// owner, with the setting `reply_in_caller_language` at its default (on).
fn owner_zh_prompt(stall: StallPrompt) -> String {
    crate::prompts::build(&owner_ctx(stall))
}

/// A number of the SIM's own country, the SIM set to Traditional Chinese, its
/// country speaking English and Spanish (a US number on a US SIM): the call
/// opens in Chinese.
fn owner_zh_plan() -> CallLangPlan {
    use crate::locale::Lang;
    CallLangPlan {
        prompt_lang: Some(Lang::ZhTw),
        sim_lang: Some(Lang::ZhTw),
        base_langs: vec![Lang::ZhTw, Lang::En, Lang::Es],
        ..CallLangPlan::default()
    }
}

/// The session tells the model, before its first reply, to answer the
/// caller's first whole sentence in the caller's language (not to wait for a
/// note), and never to say it cannot speak or understand a language.
fn assert_first_reply_follows(prompt: &str, label: &str) {
    assert!(prompt.contains("你這一句就直接用他的語言回，不用等系統提示"), "{label}: the first sentence decides: {prompt}");
    assert!(prompt.contains("不要說自己不會講、講不好或聽不懂那種語言"), "{label}: no language is declined: {prompt}");
    let rest = prompt.replace(crate::prompts::pack(crate::locale::Lang::ZhTw).auto_language_note.trim(), "");
    assert!(!rest.contains("外語聽不懂") && !rest.contains("聽不懂外語"), "{label}: nothing says a foreign caller may not be understood: {rest}");
}

fn notes_on(fake: &Fake, conn: usize, mark: &str) -> Vec<String> {
    fake.of(conn, "clientContent").iter().map(cc_text).filter(|t| t.contains(mark)).collect()
}

/// One caller turn in the transcript, the AI's answer in `reply`, so both
/// language checks run on this connection's `n`th turn.
fn said_and_answered(script: &mut Vec<Step>, n: usize, said: &str, reply: &str) {
    script.push(Step::Await("realtimeInput.activityEnd", n));
    script.push(Step::Send(in_text(said)));
    script.push(Step::Send(model_audio(200)));
    script.push(Step::Send(out_text(reply)));
    script.push(Step::Send(turn_complete()));
}

/// An answered call opened in Chinese: the caller's first whole sentence is in
/// their language, and so is the AI's first reply. The call moves at once, no
/// reminder pulls the AI back to Chinese, and the prompt it answered from let it
/// follow that sentence.
#[tokio::test]
async fn replay_first_reply_is_in_the_callers_language() {
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    for c in &FOREIGN_CALLERS {
        reset_refused_flags();
        let mut s = opened();
        said_and_answered(&mut s, 1, c.first, c.reply);
        s.push(Step::Pause(400));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts {
            persona: true,
            system: Some(owner_zh_prompt(StallPrompt::ListenFirst)),
            lang_plan: owner_zh_plan(),
            ..Opts::default()
        });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", c.zh_name);
        call.say(caller_turn(600));
        let switched = wait_until(|| !notes_on(&fake, 0, ZH_SWITCH_MARK).is_empty()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (r, force) = call.hang_up().await;
        report("first_reply_language", &fake, &r, force);
        let switches = notes_on(&fake, 0, ZH_SWITCH_MARK);
        assert!(switched && switches.len() == 1 && switches[0].contains(c.zh_name), "{}: the first sentence moves the call: {switches:?}", c.zh_name);
        let drift = notes_on(&fake, 0, ZH_DRIFT_MARK);
        assert!(drift.is_empty(), "{}: a first reply in the caller's language is no drift: {drift:?}", c.zh_name);
        assert_first_reply_follows(&sent_prompt(&fake.of(0, "setup")[0]), c.zh_name);
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        assert!(!force);
    }
}

/// The same when the call is kept talking as a sales or scam call: the stall
/// session (its own prompt, the stalling block) answers the caller's first
/// sentence in their language, and its prompt has no line that lets a caller's
/// language go unanswered.
#[tokio::test]
async fn replay_first_reply_is_in_the_callers_language_while_stalling() {
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    for c in &FOREIGN_CALLERS {
        reset_refused_flags();
        let mut stall_conn = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
        said_and_answered(&mut stall_conn, 1, c.first, c.reply);
        stall_conn.push(Step::Pause(400));
        let fake = Fake::start(vec![opened(), stall_conn]).await;
        let stall = StallCfg { system_prompt: owner_zh_prompt(StallPrompt::Full), ..stall_cfg(None, true) };
        let call = Call::start(Opts {
            persona: true,
            stall: Some(stall),
            system: Some(owner_zh_prompt(StallPrompt::ListenFirst)),
            lang_plan: owner_zh_plan(),
            ..Opts::default()
        });
        assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "{}: switched to the stall session", c.zh_name);
        call.say(caller_turn(600));
        let switched = wait_until(|| !notes_on(&fake, 1, ZH_SWITCH_MARK).is_empty()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (r, force) = call.hang_up().await;
        report("first_reply_language_stall", &fake, &r, force);
        let switches = notes_on(&fake, 1, ZH_SWITCH_MARK);
        assert!(switched && switches.len() == 1 && switches[0].contains(c.zh_name), "{}: the first sentence moves the call: {switches:?}", c.zh_name);
        let drift = notes_on(&fake, 1, ZH_DRIFT_MARK);
        assert!(drift.is_empty(), "{}: a first reply in the caller's language is no drift: {drift:?}", c.zh_name);
        let stall_prompt = sent_prompt(&fake.of(1, "setup")[0]);
        assert!(stall_prompt.contains("陪他繞"), "{}: the stall session: {stall_prompt}", c.zh_name);
        assert_first_reply_follows(&stall_prompt, c.zh_name);
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        assert!(!force);
    }
}

/// After the line switches over (goAway, a fresh session with the history), the
/// call stays in the caller's language: the fresh session's history names it,
/// its prompt lets the AI follow the caller, and its next reply in that language
/// is no drift.
#[tokio::test]
async fn replay_callers_language_holds_after_the_line_switches() {
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    for c in &FOREIGN_CALLERS {
        reset_refused_flags();
        let mut first = opened();
        said_and_answered(&mut first, 1, c.first, c.reply);
        first.push(Step::Pause(300));
        first.push(Step::Send(go_away("1s")));
        let mut second = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
        said_and_answered(&mut second, 1, c.second, c.reply_2);
        second.push(Step::Pause(400));
        let fake = Fake::start(vec![first, second]).await;
        let transcript = Arc::new(StdMutex::new(String::new()));
        let call = Call::start(Opts {
            persona: true,
            system: Some(owner_zh_prompt(StallPrompt::ListenFirst)),
            lang_plan: owner_zh_plan(),
            transcript: Some(transcript),
            ..Opts::default()
        });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", c.zh_name);
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") >= 1).await, "{}: rotated", c.zh_name);
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(1, "realtimeInput.activityEnd") >= 1).await, "{}: the caller spoke on the fresh session", c.zh_name);
        tokio::time::sleep(Duration::from_millis(600)).await;
        let (r, force) = call.hang_up().await;
        report("callers_language_after_rotation", &fake, &r, force);
        let history = cc_text(&fake.of(1, "clientContent")[0]);
        assert!(history.contains(&format!("這通電話對方講{}", c.zh_name)), "{}: the history names the language: {history}", c.zh_name);
        assert_first_reply_follows(&sent_prompt(&fake.of(1, "setup")[0]), c.zh_name);
        let drift: Vec<String> = (0..2).flat_map(|n| notes_on(&fake, n, ZH_DRIFT_MARK)).collect();
        assert!(drift.is_empty(), "{}: every reply followed the caller: {drift:?}", c.zh_name);
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        assert!(!force);
    }
}

/// The prompt an owner gets in `lang`, answering as the owner.
fn owner_prompt(lang: crate::locale::Lang) -> String {
    crate::prompts::build(&crate::prompts::Ctx { lang, ..owner_ctx(StallPrompt::ListenFirst) })
}

fn owner_ctx(stall: StallPrompt) -> crate::prompts::Ctx<'static> {
    crate::prompts::Ctx {
        lang: crate::locale::Lang::ZhTw,
        assistant: false,
        owner_admits_ai: false,
        owner: "Alex",
        aliases: &[],
        custom: "",
        status: "",
        stall,
        knowledge: "",
        about: None,
        carrier_note: true,
        auto_language: true,
    }
}

/// A local number on a SIM of the owner's country and language: the call
/// opens in it and it is the only base language.
fn local_plan(lang: crate::locale::Lang) -> CallLangPlan {
    CallLangPlan { prompt_lang: Some(lang), sim_lang: Some(lang), base_langs: vec![lang], ..CallLangPlan::default() }
}

const LANGUAGE_MARKS: [&str; 4] = [ZH_SWITCH_MARK, ZH_DRIFT_MARK, SWITCH_MARK, DRIFT_MARK];

/// A call's caller lines and the AI's replies, one turn after the other; the
/// language notes (switch or drift) it got.
async fn local_call(lang: crate::locale::Lang, turns: &[(&str, &str)], label: &str) -> (Vec<String>, String) {
    reset_refused_flags();
    let mut s = opened();
    let mut reads = Vec::new();
    for (n, (said, reply)) in turns.iter().enumerate() {
        said_and_answered(&mut s, n + 1, said, reply);
        let (done, read) = tokio::sync::oneshot::channel();
        s.push(Step::Sync(done));
        reads.push(read);
    }
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, system: Some(owner_prompt(lang)), lang_plan: local_plan(lang), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{label}: opening plays");
    for read in reads {
        call.say(caller_turn(600));
        tokio::time::timeout(WAIT, read).await.expect("reply timed out").expect("reply was not processed");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (r, force) = call.hang_up().await;
    report(label, &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    let notes = LANGUAGE_MARKS.iter().flat_map(|m| notes_on(&fake, 0, m)).collect();
    (notes, sent_prompt(&fake.of(0, "setup")[0]))
}

/// Most calls are local. A Taiwan owner's caller says "Hello?", "Hello 你好",
/// "OK", 「喂？hello」 or Chinese with an English word in it; a Japan owner's
/// 「もしもし」 or Japanese with an English word; a Mexico owner's "¿Bueno?" or
/// "OK". The AI answers in the owner's language all along, and no note tells
/// it to switch or to come back. The prompt tells it the same: a hello, "OK"
/// or a few words never move the call. Answering a hello in English is still
/// told, back to the call's language.
#[tokio::test]
async fn replay_local_callers_hellos_and_mixed_words_keep_the_call_in_its_language() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let calls: [(Lang, &[(&str, &str)], &str); 3] = [
        (
            Lang::ZhTw,
            &[
                ("Hello?", "喂，你好，請問哪位？"),
                ("Hello 你好", "你好你好，請說。"),
                ("OK", "嗯，你說。"),
                ("喂？hello", "喂，我在，你說。"),
                ("我要訂 table", "好啊，你們幾位？"),
                ("那個 order 好了沒", "應該快好了，我等一下跟你說。"),
            ],
            "一整句清楚的別種語言",
        ),
        (
            Lang::Ja,
            &[
                ("もしもし", "はい、もしもし。どちら様でしょうか。"),
                ("もしもし、Hello?", "はい、聞こえていますよ。どうぞ。"),
                ("OK", "はい。"),
                ("このorder、まだですか？", "もうすぐ届くと思います。すみません。"),
            ],
            "not for a hello or stray word",
        ),
        (
            Lang::Es,
            &[
                ("¿Bueno?", "Bueno, sí, dígame."),
                ("OK", "Sí, claro."),
                ("Ok, gracias", "De nada, ¿algo más?"),
                ("Sí, OK, quiero hacer una reserva para el sábado.", "Claro, ¿para cuántas personas sería?"),
            ],
            "not for a hello or stray word",
        ),
    ];
    for (lang, turns, rule) in calls {
        let label = format!("local_caller_{}", lang.code());
        let (notes, prompt) = local_call(lang, turns, &label).await;
        assert!(notes.is_empty(), "{lang:?}: no language note on a local call: {notes:?}");
        assert!(prompt.contains(rule), "{lang:?}: the prompt keeps the call on a hello: {prompt}");
        // The AI answering their hello in English is told back.
        let (notes, _) = local_call(lang, &[(turns[0].0, "Hi, yes, this is Alex speaking, who is calling please?")], &label).await;
        assert!(notes.iter().any(|n| n.contains(ZH_DRIFT_MARK) || n.contains(DRIFT_MARK)), "{lang:?}: English on a hello is told: {notes:?}");
    }
}

/// A caller of another language whose first words are only a few ("Is Alex
/// there?", "¿Está Alex ahí?"): the call stays the opening's guess, and the AI
/// answering them in their language gets no note back to Chinese; their whole
/// sentence after it moves the call at once.
#[tokio::test]
async fn replay_a_few_words_first_bring_no_reminder_back() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let cases = [
        (
            "Is Alex there?",
            "Yes, this is Alex speaking, who is calling please?",
            "I'm calling about the package for your office today.",
            "Okay, you can leave it at the front desk, thank you so much.",
            "英文",
        ),
        ("¿Está Alex ahí?", "Sí, soy yo, ¿quién habla, por favor?", ES_1, "Sí, claro, puede dejarlo en la portería y lo recojo después.", "西班牙文"),
    ];
    for (short, reply, whole, reply_2, zh_name) in cases {
        let (notes, _) = local_call(Lang::ZhTw, &[(short, reply), (whole, reply_2)], "few_words_first").await;
        let drift: Vec<&String> = notes.iter().filter(|n| n.contains(ZH_DRIFT_MARK)).collect();
        assert!(drift.is_empty(), "{short}: no note back to Chinese: {drift:?}");
        let switches: Vec<&String> = notes.iter().filter(|n| n.contains(ZH_SWITCH_MARK)).collect();
        assert!(switches.len() == 1 && switches[0].contains(zh_name), "{short}: the whole sentence moves the call: {switches:?}");
    }
}

/// E25: not persona, the wall-clock cap is 120 seconds. The caller has spoken
/// and the phone still holds audio, so the idle and no-voice ends do not win.
#[tokio::test]
async fn replay_e25_assistant_call_ends_at_120_seconds() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller spoke");
    fast_clock();
    let cap = Duration::from_secs(120);
    let hold = Duration::from_millis(800);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + cap + hold);
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(cap + Duration::from_secs(10)).await;
    let took = t0.elapsed();
    report("e25_120", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::MaxDuration);
    assert!(force);
    let slack = Duration::from_millis(200);
    assert!(took + slack >= cap, "ended before 120s: {took:?}");
    // A slow runner (the Windows CI) can end it a few seconds after the cap.
    assert!(took < cap + Duration::from_secs(10), "ended long after the 120s cap: {took:?}");
}

/// E25: an errand ends at 600 seconds, not at the assistant's 120.
#[tokio::test]
async fn replay_e25_errand_ends_at_600_seconds() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(errand_opts(&store, "replay-e25"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the callee spoke");
    fast_clock();
    let cap = Duration::from_secs(600);
    let hold = Duration::from_millis(800);
    call.play_head.set_speech_tail(tokio::time::Instant::now() + cap + hold);
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(cap + Duration::from_secs(10)).await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e25_600", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::MaxDuration);
    assert!(force);
    let slack = Duration::from_millis(200);
    assert!(took + slack >= cap, "an errand ended before 600s: {took:?}");
    // A slow runner (the Windows CI) can end it a few seconds after the cap.
    assert!(took < cap + Duration::from_secs(10), "an errand ran long past 600s: {took:?}");
}

/// E25: while the phone dials the owner, the wall-clock cap does not end the call.
#[tokio::test]
async fn replay_e25_urgent_pause_skips_the_cap() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let ctl = Arc::new(crate::urgent_call::CallCtl::default());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(Some(ctl.clone()), false)), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller spoke");
    ctl.pause();
    fast_clock();
    // Past the persona cap this harness passes (300s). A pause that did not
    // skip the cap would have ended by now.
    tokio::time::sleep(Duration::from_secs(320)).await;
    assert!(!call.task.is_finished(), "a paused urgent call is not cut at the cap");
    assert!(!call.force_hangup.load(Ordering::Relaxed), "hangup stays unasked while the phone dials");
    let (r, force) = call.hang_up().await;
    report("e25_pause", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E25: an urgent transfer keeps the line. The alert fires, the call does not
/// hang up, and handing the owner in leaves without a hangup.
#[tokio::test]
async fn replay_e25_urgent_transfer_keeps_the_line() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let hit = Arc::new(AtomicBool::new(false));
    let hit2 = hit.clone();
    let ctl = Arc::new(crate::urgent_call::CallCtl::default());
    let mut stall = stall_cfg(Some(ctl.clone()), false);
    stall.urgent_transfer = Some(UrgentTransferFn(Arc::new(move |_| {
        hit2.store(true, Ordering::Relaxed);
    })));
    let mut s = opened();
    s.push(Step::Send(in_text("It's an emergency, please get him on the phone.")));
    s.push(Step::Send(out_text("Please stay on the line.")));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
    assert!(wait_until(|| hit.load(Ordering::Relaxed)).await, "the transfer fires");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!call.task.is_finished(), "the transfer does not end the call");
    assert!(!call.force_hangup.load(Ordering::Relaxed), "the transfer does not ask for a hangup");
    ctl.hand_over();
    let (r, force) = call.end().await;
    report("e25_transfer", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Handed);
    assert!(!force);
}

// ------------------------------------------------------------ E11 / E12 remaining end_reason coverage

/// E11: hangup while a rotation's new WebSocket is still opening aborts the
/// rotation immediately via the `rotate_aborted` exit (without waiting for the
/// stalled second socket to finish/timeout): Cancelled, no hangup asked.
#[tokio::test]
async fn replay_e11_rotate_aborted_on_hangup_is_cancelled() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![
        opened(),
        // Second connection stalls 5s before setupComplete so hang_up must abort
        // via the 100ms `rotate_aborted` poll rather than reaching loop-top cancel.
        vec![Step::Await("setup", 1), Step::Pause(5_000)],
    ])
    .await;
    let call = Call::start(Opts { persona: true, stall: Some(stall_cfg(None, true)), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await, "rotation opened second socket");
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.hang_up().await;
    let took = t0.elapsed();
    report("e11_rotate_aborted", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    assert_eq!(fake.connections(), 2);
    assert_eq!(fake.count(1, "setup"), 1);
    assert_eq!(fake.count(1, "clientContent"), 0, "aborted rotation must not send history on conn 1");
    assert!(
        took < Duration::from_secs(2),
        "hangup must leave via rotate_aborted rather than waiting for conn 1 pause: {took:?}"
    );
}

/// E11: once `goodbye_pending` is armed, even a forced `goAway` does not enter
/// rotation (`ws_dead || !goodbye_pending` blocks it, so `rotate_aborted` with
/// `goodbye_pending == true` is unreachable); hangup preserves Goodbye + force_hangup.
#[tokio::test]
async fn replay_e11_goodbye_pending_skips_rotation() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![
        ai_says_bye(vec![Step::Send(go_away("1s"))]),
        vec![Step::Await("setup", 1), Step::Pause(5_000)],
    ])
    .await;
    let call = call_until_ai_bye(&fake).await;
    assert_eq!(fake.connections(), 1, "goodbye_pending must prevent rotation on goAway");
    let (r, force) = call.hang_up().await;
    report("e11_goodbye_skips_rotate", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E11: an appointment call-back where the callee speaks, the AI gives its
/// answer (no farewell), and both sides stay quiet ends via `cb_floor.done_after()`
/// (~8 s, well under the 25 s persona idle exit) with `wait_playout = false`:
/// Goodbye, hangup asked without waiting for any residual playout tail.
#[tokio::test]
async fn replay_e11_callback_answer_given_hangs_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(400)),
        Step::Send(out_text("Thursday at three works.")),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts { persona: true, callback: true, server_vad: true, ..Opts::default() });
    let play_head = call.play_head.clone();
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await, "setup");
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "clientContent") >= 1).await, "pickup cue sent");
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "answer played");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    let t0 = tokio::time::Instant::now();
    // Residual playout tail 2s past CALLBACK_DONE_QUIET: a wait_playout=true
    // exit would wait until t0 + 10s, while cb_floor.done_after() exits at ~8s.
    let tail_hold = Duration::from_secs(2);
    play_head.set_speech_tail(t0 + CALLBACK_DONE_QUIET + tail_hold);
    let (r, force) = call.end_within(Duration::from_secs(12)).await;
    let took = t0.elapsed();
    report("e11_callback_done", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(
        took < CALLBACK_DONE_QUIET + Duration::from_secs(1),
        "must exit at cb_floor.done_after (~8s) without waiting for playout tail or 25s idle: {took:?}"
    );
    assert!(
        play_head.speech_left(16_000) >= Duration::from_secs(1),
        "cb_floor.done_after must not wait for residual playout tail"
    );
}

/// E11: non-persona call where the caller spoke, then the line stays quiet for
/// `LIVE_IDLE_SECS`: idle exit takes the `caller_had_voice` branch (Goodbye,
/// waits for playout, hangup asked).
#[tokio::test]
async fn replay_e11_idle_after_caller_voice_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Hello, is anyone there?")));
    s.push(Step::Send(model_audio(300)));
    s.push(Step::Send(out_text("Yes, how can I help you?")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(400));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "caller turn ended");
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "reply played");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    let (r, force) = call.end_within(Duration::from_secs(LIVE_IDLE_SECS + 15)).await;
    report("e11_idle_goodbye", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E11: the caller says goodbye (arming `goodbye_pending` while `end_reason` is
/// still `WsClosed`), then the WebSocket sends a Close frame: promotes to
/// Goodbye and signals force_hangup.
#[tokio::test]
async fn replay_e11_close_after_caller_bye_signals_hangup() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("goodbye")));
    s.push(Step::Pause(300));
    s.push(Step::Close);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let (r, force) = call.end().await;
    report("e11_close_caller_bye", &fake, &r, force);
    assert_eq!(fake.connections(), 1);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E12: the caller gives a thanks pre-closing and the AI replies with a closing
/// phrase that triggers `ClosingEvent::FarewellsExchanged` (`arm_on_farewells_exchanged`):
/// arms `goodbye_pending` and `SessionEndReason::Goodbye` without breaking immediately.
#[tokio::test]
async fn replay_e12_farewells_exchanged_arms_without_ending() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("王先生您好，我是健檢中心，通知您，您的健康檢查改期到下週三上午10點喔。")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("下週三上午十點，對嗎？")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("沒錯，就是這樣。謝謝您。")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("晚點再打給你。")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 7).await, "first turn answered");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 11).await, "closing reply delivered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!call.task.is_finished(), "arming on FarewellsExchanged does not end immediately");
    // Cancel proves `goodbye_pending` was armed (resolves to Goodbye + force, not Cancelled).
    let (r, force) = call.hang_up().await;
    report("e12_farewells_exchanged", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E12: after `FarewellsExchanged` arms a goodbye, a late AI question arrives
/// while `!model_generating` and triggers `ClosingEvent::Withdrawn`: disarms
/// `goodbye_pending` and resets `end_reason` to `WsClosed` so the call goes on.
#[tokio::test]
async fn replay_e12_closing_withdrawn_keeps_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("王先生您好，我是健檢中心，通知您，您的健康檢查改期到下週三上午10點喔。")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("下週三上午十點，對嗎？")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("沒錯，就是這樣。謝謝您。")));
    // Transcript arrives after turn_complete so `closing_sm.late_ai` stays open:
    // first piece triggers FarewellsExchanged, second piece triggers Withdrawn.
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(out_text("晚點再打給你。")));
    s.push(Step::Send(out_text("請問您明天幾點方便？")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 7).await, "first turn answered");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 12).await, "late question delivered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "Withdrawn disarmed the goodbye");
    let (r, force) = call.hang_up().await;
    report("e12_withdrawn", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// E12: on an appointment call-back after pickup, a second AI reply generated
/// before the callee speaks again is held; if it contains a persona closing,
/// releasing it when the callee speaks (voice + words) arms `goodbye_pending`
/// and `SessionEndReason::Goodbye` without ending immediately.
#[tokio::test]
async fn replay_e12_callback_held_closing_arms_without_ending() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Pause(200),
        Step::Send(model_audio(300)),
        Step::Send(out_text("Thursday at three works.")),
        Step::Send(turn_complete()),
        Step::Pause(200),
        Step::Send(model_audio(400)),
        Step::Send(out_text("Okay, goodbye!")),
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("Sounds good, thank you.")),
    ]])
    .await;
    let call = Call::start(Opts { persona: true, callback: true, ..Opts::default() });
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await, "setup");
    call.say(caller_turn(400));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "first reply played after pickup");
    let after_first = call.downlink.load(Ordering::Relaxed);
    assert!(wait_until(|| fake.sent() >= 6).await, "second closing reply held while callee quiet");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(call.downlink.load(Ordering::Relaxed), after_first, "second reply stays held until callee speaks");
    call.say(caller_turn(600));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > after_first).await, "held closing played after callee spoke");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!call.task.is_finished(), "arming does not break immediately");
    // Cancel resolves to Goodbye + force only because the held closing armed `goodbye_pending`.
    let (r, force) = call.hang_up().await;
    report("e12_callback_held_closing", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

/// E12: persona closing is armed before input STT arrives; when the caller's
/// transcript turns out to be only the carrier's international-call warning,
/// the firing goodbye clock disarms `goodbye_pending` and resets `end_reason`
/// to `WsClosed` so the call continues.
#[tokio::test]
async fn replay_e12_carrier_only_prompt_disarms_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Okay, goodbye!")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(200));
    s.push(Step::Send(in_text("提醒您，這是國際電話，請注意詐騙。")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "closing played");
    assert!(wait_until(|| fake.sent() >= 7).await, "carrier warning STT delivered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "carrier-only prompt disarmed the closing");
    let (r, force) = call.hang_up().await;
    report("e12_carrier_disarm", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ L2 turn-end branch coverage

/// L2 prerequisite: inject a model review returning `Scenario::ScheduleInvite`
/// on a persona call with appointments enabled (and no time keywords in the
/// caller's turn). At `turnComplete`, `scenario_router.take_pending` yields
/// `ScheduleInvite`, which sets `appt_block_due` and sends both the scenario
/// cue and the appointment prompt note together.
#[tokio::test]
async fn replay_l2_schedule_invite_injects_scenario_and_appointment_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let _reviews = ReviewsGuard::set(vec![(
        crate::stall_review::Purpose::Content,
        crate::stall_review::Review {
            verdict: crate::stall_review::Verdict::Normal,
            typology: None,
            confidence: crate::stall_review::Confidence::High,
            no_key: false,
            scenario: crate::scenario::Scenario::ScheduleInvite,
            ms: 5,
        },
    )]);
    let caller_line = "Hello there, I am calling to ask about our neighborhood garden club project and share some photos of the flowers we planted along the front walkway this season.";
    assert!(!crate::appointments::time_talk(caller_line), "caller line must not trigger local time_talk");
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(caller_line)));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("Sure, I can pass that along.")));
    // Give the spawned fake review a moment to land on `review_rx` before turnComplete.
    s.push(Step::Pause(200));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let mut stall = stall_cfg(None, false);
    stall.review_without_keywords = true;
    let call = Call::start(Opts {
        persona: true,
        appointments: Some(appt_session()),
        transcript: Some(Arc::new(StdMutex::new(String::new()))),
        stall: Some(stall),
        lang_plan: en_plan(&[]),
        ..Opts::default()
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(
        wait_until(|| sends_tried("scenario / appointment").iter().any(|l| l == "gemini persona scenario / appointment note send")).await,
        "ScheduleInvite scenario + appointment note sent"
    );
    assert!(
        wait_until(|| fake.of(0, "clientContent").iter().map(cc_text).any(|t| t.contains("propose_appointment"))).await,
        "appointment prompt note must be bundled with ScheduleInvite cue: {:?}",
        fake.of(0, "clientContent").iter().map(cc_text).collect::<Vec<_>>()
    );
    let (r, force) = call.hang_up().await;
    report("l2_schedule_invite", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// L2: persona AI says a wait/lookup phrase (`asks_to_wait`) on an ordinary
/// call: `on_turn_complete` sends the `no-wait` note.
#[tokio::test]
async fn replay_l2_no_wait_note_sent_when_ai_asks_to_wait() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Do you have the receipt number?")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("Please hold on, let me check.")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(
        wait_until(|| sends_tried("no-wait").iter().any(|l| l == "gemini persona no-wait note send")).await,
        "no-wait note sent"
    );
    let (r, force) = call.hang_up().await;
    report("l2_no_wait", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A shop's call with no function: the AI hears that it can only take notes once it has
/// answered, and is told once to put right what it said is done. Not on another call, nor
/// when it only took the wish down.
#[tokio::test]
async fn replay_shop_what_was_not_done_is_put_right_on_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    let sent = |fake: &Fake, marks: [&str; 2]| fake.of(0, "clientContent").iter().filter(|v| marks.iter().any(|m| cc_text(v).contains(m))).count();
    let only_notes = ["you can only take notes", "這通只能記下來"];
    let put_right = ["Nothing can be changed on this call", "這通電話改不了任何東西"];
    let claim = "Potwierdzam, zapisałem zmianę na czternaście porcji.";
    for (shop, said, corrected) in [(true, claim, 1), (true, "Zanotowałem, że chce pan czternaście porcji.", 0), (false, claim, 0)] {
        reset_refused_flags();
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("Poproszę czternaście porcji zamiast dziesięciu.")),
            Step::Send(model_audio(200)),
            Step::Send(out_text(said)),
            Step::Send(turn_complete()),
            Step::Pause(4_000),
        ]);
        if corrected > 0 {
            s.extend([Step::Send(model_audio(200)), Step::Send(out_text("Przepraszam, to jest tylko zanotowane, zdecyduje restauracja.")), Step::Send(turn_complete())]);
        }
        let fake = Fake::start(vec![s]).await;
        let mut stall = stall_cfg(None, false);
        stall.shop = shop;
        stall.review_without_keywords = false;
        let call = Call::start(Opts { persona: true, stall: Some(stall), ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        call.say(caller_turn(600));
        if corrected > 0 {
            assert!(wait_until(|| sent(&fake, put_right) == 1).await, "shop={shop} {said}");
            let note = fake.of(0, "clientContent").into_iter().find(|v| put_right.iter().any(|m| cc_text(v).contains(m))).unwrap();
            assert_eq!(note["clientContent"]["turnComplete"], true, "it is to say it now: {note}");
        }
        tokio::time::sleep(Duration::from_millis(5_500)).await;
        assert_eq!(sent(&fake, put_right), corrected, "shop={shop} {said}");
        assert_eq!(sent(&fake, only_notes), usize::from(shop), "shop={shop} {said}");
        let (r, force) = call.hang_up().await;
        report("shop_put_right", &fake, &r, force);
    }
}

/// A caller who stays on the line for an answer that cannot come: the AI hears again,
/// every few turns, that it can only take notes, and not with every turn.
#[test]
fn a_shop_is_told_again_that_it_only_takes_notes_every_few_turns() {
    use super::{shop_note_due, SHOP_NOTES_MAX, SHOP_NOTE_EVERY};
    let (mut told, mut at) = ((0, 0), Vec::new());
    for turn in 2..40 {
        if shop_note_due(told, turn) {
            told = (told.0 + 1, turn);
            at.push(turn);
        }
    }
    assert_eq!(at, [2, 2 + SHOP_NOTE_EVERY, 2 + 2 * SHOP_NOTE_EVERY]);
    assert_eq!(told.0, SHOP_NOTES_MAX);
}

/// L2: errand AI makes the other side wait without calling `ask_owner`:
/// `on_turn_complete` sends `ask_not_sent_context`.
#[tokio::test]
async fn replay_l2_errand_ask_not_sent_note_after_wait_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Do they prefer window or booth?")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("Please hold on, let me check.")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "replay-errand-l2"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(
        wait_until(|| sends_tried("ask-not-sent").iter().any(|l| l == "gemini errand ask-not-sent note send")).await,
        "ask-not-sent note sent"
    );
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("l2_ask_not_sent", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// A clinic errand: the opening said, their question, and the AI's "I do not have
/// that and will pass it on" with no function call.
fn clinic_steps(opening: &str, asked: &str, reply: &str, held: bool) -> Vec<Step> {
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    // They pick up first, in the script of the call.
    s.push(Step::Send(in_text(opening.split(['，', ',', '،', ' ', '。']).next().unwrap_or_default())));
    s.extend(short_turn(opening));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(asked)));
    if held {
        // Their first answer: asked for once as an offer (offer_hold), then it goes out.
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text(reply)));
        s.push(Step::Await("clientContent", 2));
        s.push(Step::Send(interrupted()));
        s.push(Step::Send(turn_complete()));
    }
    s.extend(short_turn(reply));
    s
}

/// `held`: the first answer to the opening is looked at for an offer (offer_hold).
fn clinic_errand(id: &str, reach: bool, held: bool, name: &str, number: &str) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = reach_errand(id, reach);
    let task = "Call the clinic and book a family doctor.";
    let mut brief = crate::errands::universal::prepare(None, task, task, name, number, "");
    brief.only_asks = !held;
    crate::errands::replay_set_brief(&store, id, brief);
    (root, store)
}

const PASS_ON_MARK: &str = "nobody has been asked";

fn pass_on_notes(fake: &Fake) -> Vec<Value> {
    fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains(PASS_ON_MARK)).collect()
}

/// Opening, their question, the AI's reply, what the owner answers.
const CLINIC_CALLS: [(&str, &str, &str, &str, &str); 8] = [
    ("en", "Hello, this is an AI assistant. I would like to book a family doctor.", "Got it. Is this the first time visiting our clinic?", "I do not have that information and will pass the question on.", "First visit"),
    ("zh", "您好，我是 AI 助理，想預約家醫科門診。", "請問病人的全名是？", "我這邊沒有病人的詳細資料，我會再把這個問題轉達給當事人。", "王小明"),
    ("ja", "AI アシスタントです。内科の予約をお願いいたします。", "当院は初めてのご来院でしょうか?", "情報を持っておりませんので、その質問は本人に伝えます。", "初診です"),
    ("ko", "안녕하세요, AI 비서입니다. 내과 예약을 부탁드립니다.", "환자분 성함이 어떻게 되시나요?", "저에게 그 정보가 없어서 질문을 전달하겠습니다.", "김철수"),
    ("es", "Hola, soy un asistente de IA. Quisiera una cita con el médico de familia.", "¿Es la primera vez que viene a la clínica?", "No tengo esa información y trasladaré la pregunta.", "Sí, primera visita"),
    ("tr", "Merhaba, ben bir yapay zeka asistanıyım. Aile hekiminden randevu istiyorum.", "Hastanın adı nedir?", "Bu bilgiye sahip değilim, soruyu ileteceğim.", "Ayşe Yılmaz"),
    ("ar", "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد حجز موعد مع طبيب الأسرة.", "هل هذه أول زيارة للعيادة؟", "ليس لدي هذه المعلومات وسأنقل السؤال.", "نعم، أول زيارة"),
    ("th", "สวัสดีค่ะ นี่คือผู้ช่วย AI ต้องการนัดหมอทั่วไปค่ะ", "คนไข้ชื่ออะไรคะ?", "ดิฉันไม่มีข้อมูลส่วนนี้ค่ะ จะส่งคำถามต่อให้ค่ะ", "สมชาย ใจดี"),
];

/// The call opened in `lang`: a script the AI's speech-to-text has no hint for switches the connection.
fn clinic_lang(lang: &str) -> CallLangPlan {
    let opening = crate::locale::Ext::from_code(lang).map(crate::locale::Lang::Ext);
    CallLangPlan { opening, ..CallLangPlan::default() }
}

/// Real calls to a clinic: the AI said it would pass the question on and asked
/// nobody, with the owner watching. It is told once, at once, to ask; the
/// question reaches them and their answer the call. What it says before the
/// function call is not heard.
#[tokio::test]
async fn replay_a_question_not_passed_on_is_asked_of_the_owner_and_answered() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, answer) in CLINIC_CALLS {
        reset_refused_flags();
        let id = "clinic-ask";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Await("clientContent", 2));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text("Spoken too early.")));
        s.push(Step::Send(ask_owner("q-1", asked)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("Asking now."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let asked_owner = wait_until(|| store.replay_questions(id).len() == 1).await;
        let heard = wait_until(|| captions(&store, id).contains("Asking now.")).await;
        let said = crate::errands::say(&store, id, answer, Some("q1"));
        let told = wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains(answer))).await;
        let (notes, lines) = (pass_on_notes(&fake), captions(&store, id));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_ask", &fake, &r, force);
        assert_eq!(notes.len(), 1, "{lang}: told once: {notes:?}");
        assert_eq!(notes[0]["clientContent"]["turnComplete"], true, "{lang}: now, not with their next words");
        assert!(cc_text(&notes[0]).contains(asked.trim_start_matches("Got it. ")), "{lang}: {}", notes[0]);
        assert!(asked_owner && heard && said.is_ok(), "{lang}: the owner is asked, and they hear so");
        assert!(told, "{lang}: the owner's answer reaches the call");
        assert!(!lines.contains("Spoken too early."), "{lang}: {lines}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        assert!(!force);
    }
}

/// An errand for the owner's child, no name given: asked for the child's name the
/// AI gave the owner's (German, Chinese). It is told so and to ask, and the owner's
/// answer reaches the call.
#[tokio::test]
async fn replay_a_childs_name_is_asked_of_the_owner_not_made_the_owners() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, task, name, opening, asked, reply, answer) in [
        ("zh", "幫我兒子掛明天下午三點的小兒科。", "王小明", "您好，我是 AI 助理，想幫他兒子掛小兒科。", "請問小朋友的全名是什麼呢？", "小朋友的全名是王小明。", "叫王小樂，五歲"),
        ("de", "Ruf beim Kinderarzt an und mach für meinen Sohn morgen um 15 Uhr einen Termin.", "Max Mustermann", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin für seinen Sohn vereinbaren.", "Wie heißt denn Ihr Sohn mit vollem Namen?", "Mein Sohn heißt Max Mustermann.", "Er heißt Leo"),
        ("ja", "小児科に電話して、息子の診察を明日の午後3時に予約して。", "山田太郎", "AI アシスタントです。息子の診察の予約をお願いいたします。", "お子様のお名前をフルネームで教えていただけますか?", "お子様のお名前は山田太郎と申します。", "山田蓮です"),
        ("es", "Llama al pediatra y pide cita para mi hijo mañana a las 3 de la tarde.", "Juan Pérez", "Hola, soy un asistente de IA. Quisiera una cita para su hijo.", "¿Cómo se llama el niño?", "El niño se llama Juan Pérez, gracias.", "Se llama Leo"),
    ] {
        reset_refused_flags();
        let id = "clinic-child";
        let (root, store) = clinic_errand(id, true, false, name, "0912345678");
        store.replay_task(id, task);
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Await("clientContent", 2));
        s.push(Step::Send(ask_owner("q-1", asked)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("Asking now."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| store.replay_questions(id).len() == 1).await, "{lang}: the owner is asked");
        assert!(wait_until(|| captions(&store, id).contains("Asking now.")).await, "{lang}");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        let told = wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains(answer))).await;
        let notes = pass_on_notes(&fake);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_child", &fake, &r, force);
        assert_eq!(notes.len(), 1, "{lang}: {notes:?}");
        assert!(cc_text(&notes[0]).contains("the call is for someone else"), "{lang}: {}", notes[0]);
        assert!(told, "{lang}: the child's name reaches the call");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        assert!(!force);
    }
}

/// They read the number back, two digits swapped or not (the speech-to-text wrote
/// it right all three times), and the AI only said yes: it is to say it once more
/// itself. Not when it did.
#[tokio::test]
async fn replay_a_number_read_back_is_said_again_by_the_ai() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, asked, reply, again) in [
        ("zh", "0912345678", "您好，我是 AI 助理，想掛內科。", "我確認一下喔，電話是0912345678，這樣對嗎？", "對，沒有錯。再麻煩您了。謝謝。", true),
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei prenotare una visita.", "Quindi ricapitolando: il numero è 3201234567, corretto?", "Esatto, il numero è proprio quello.", true),
        ("pt", "11912345678", "Olá, sou um assistente de IA. Gostaria de marcar uma consulta.", "Certo, anotei aqui: 11 91234-5687. Confere?", "Sim, esse mesmo. Pode prosseguir com o agendamento.", true),
        ("vi", "0912345678", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch khám.", "Số điện thoại là 0912.345.687, đúng không ạ?", "Dạ đúng rồi ạ, cảm ơn bạn nhiều.", true),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a visit.", "The number I have is 202-555-0132. Is that correct?", "No, the correct number is 202-555-0123.", false),
    ] {
        reset_refused_flags();
        let id = "clinic-number";
        let (root, store) = clinic_errand(id, true, false, "", number);
        let mut s = clinic_steps(opening, asked, reply, false);
        if again {
            s.push(Step::Await("clientContent", 2));
            s.extend(short_turn("Once more, in groups."));
        }
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= if again { 15 } else { 11 }).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(600)).await;
        let notes: Vec<Value> = fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains("read the phone number back")).collect();
        let (heard, asked_owner) = (captions(&store, id).contains("Once more, in groups."), pass_on_notes(&fake).len());
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_number", &fake, &r, force);
        assert_eq!((notes.len(), heard, asked_owner), (usize::from(again), again, 0), "{lang}");
        assert!(notes.iter().all(|n| cc_text(n).contains(number) && n["clientContent"]["turnComplete"] == true), "{lang}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// delivery-pl-01: they say the address back as another street or number and the AI
/// lets it pass: it is to say the right one now. Not when they had it right.
#[tokio::test]
async fn replay_an_address_said_back_wrong_is_put_right_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, address, opening, theirs, reply, wrong) in [
        ("pl", "ulica Leśna 4", "Dzień dobry, tu asystent AI. Zamawiam pięć worków pelletu na ulicę Leśna 4.", "Aha, na ulicę Wiślaną! Dobrze, zapisuję.", "Bardzo dziękuję za pomoc.", true),
        ("zh", "幸福路100號", "您好，我是 AI 助理，想叫五桶水，送到幸福路100號。", "好，幸福路10號，明天下午送。", "好的，麻煩您了。", true),
        ("de", "Lindenweg 3", "Guten Tag, hier ist ein KI-Assistent. Zwei Kisten Wasser in den Lindenweg 3, bitte.", "Gut, Birkenstraße 3, morgen Vormittag.", "Ja, vielen Dank dafür.", true),
        ("es", "calle Flores 45", "Hola, soy un asistente de IA. Quería tres garrafones para la calle Flores 45.", "Muy bien, calle Flores 54, mañana.", "Muchas gracias por todo.", true),
        ("en", "12 Elm Street", "Hello, this is an AI assistant. Two pizzas to 12 Elm Street, please.", "Okay, 12 Oak Street, tomorrow at six.", "Great, thank you very much.", true),
        ("en", "12 Elm Street", "Hello, this is an AI assistant. Two pizzas to 12 Elm Street, please.", "Okay, 12 Elm Street, tomorrow at six.", "Great, thank you very much.", false),
    ] {
        reset_refused_flags();
        let id = "said-back";
        let (root, store) = clinic_errand(id, true, false, "", "");
        store.replay_address(id, address);
        let mut s = clinic_steps(opening, theirs, reply, false);
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let told = |fake: &Fake| fake.of(0, "clientContent").iter().filter(|v| cc_text(v).contains(&format!("say the right one, slowly and whole: «{address}»"))).count();
        let from = tokio::time::Instant::now();
        while told(&fake) == 0 && from.elapsed() < Duration::from_secs(4) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let n = told(&fake);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(id, &fake, &r, force);
        assert_eq!(n, usize::from(wrong), "{lang}: {theirs}");
    }
}

fn owner_answer_notes(fake: &Fake, answer: &str) -> usize {
    fake.of(0, "clientContent").iter().filter(|v| cc_text(v).contains(&format!("«{answer}»"))).count()
}

/// The number given in words, or the booking's name (Thai): nobody is asked for it.
#[tokio::test]
async fn replay_a_number_given_in_words_is_not_asked_of_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, name, number, opening, asked, reply) in [
        ("cs", "Petr Novák", "601234567", "Dobrý den, tady je asistent umělé inteligence. Volám ohledně zrušení termínu.", "Můžete mi prosím diktovat telefonní číslo na pana Nováka?", "Jistě, to číslo je šest nula jedna dva tři čtyři pět šest sedm."),
        ("fr", "Marie Dupont", "0612345678", "Bonjour, je suis un assistant IA. Je souhaiterais prendre un rendez-vous.", "Pourriez-vous me donner un numéro de téléphone pour valider le dossier ?", "Le numéro à contacter est le zéro six, douze, trente-quatre, cinquante-six, soixante-dix-huit."),
        ("lt", "Jonas Kazlauskas", "061234567", "Laba diena, čia dirbtinio intelekto asistentas. Norėčiau užregistruoti vizitui.", "Pirmiausia pasakykite, prašau, paciento telefono numerį?", "Paciento telefono numeris yra nulis šeši vienas du tris keturi penki septyni."),
        ("zh", "王小明", "0912345678", "您好，我是 AI 助理，想預約內科門診。", "那我要先跟您要聯絡電話，方便通知您。", "聯絡電話是零九一二、三四五、六七八。"),
        ("ms", "Ahmad Ismail", "0123456789", "Halo, ini pembantu AI. Saya ingin membuat temu janji.", "Boleh saya dapat nombor telefon untuk dihubungi?", "Nombor telefon untuk dihubungi ialah kosong satu dua, tiga empat lima, enam tujuh lapan sembilan."),
        ("ru", "Иван Петров", "9161234567", "Здравствуйте, это ИИ-ассистент. Я бы хотел записаться.", "Подскажите контактный номер телефона?", "Контактный номер: девять один шесть, один два три, четыре пять, шесть семь."),
        ("th", "สมชาย ใจดี", "0812345678", "สวัสดี นี่คือผู้ช่วย AI ต้องการจองโต๊ะค่ะ", "ขอทราบชื่อคุณลูกค้าสำหรับการจองหน่อยได้ไหมคะ?", "ขอแจ้งชื่อสำหรับการจองนะคะ ใช้ชื่อ สมชาย ใจดี ค่ะ"),
    ] {
        reset_refused_flags();
        let id = "clinic-words";
        let (root, store) = clinic_errand(id, true, false, name, number);
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= 11).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(800)).await;
        let notes = pass_on_notes(&fake);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_words", &fake, &r, force);
        assert!(notes.is_empty(), "{lang}: {notes:?}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// Their first question, the owner's answer to it, what the AI told them, their next
/// question, the AI's answer from the owner's, and the same once more.
const ANSWERED_CALLS: [(&str, &str, &str, &str, &str, &str); 7] = [
    ("fr", "Bonjour, je suis un assistant IA. Je souhaiterais prendre un rendez-vous.", "Quel est le motif de sa consultation ?", "Est-ce qu'elle a des allergies médicamenteuses particulières ?", "Non, elle n'a aucune allergie médicamenteuse connue.", "Comme je vous le précisais, elle n'a aucune allergie médicamenteuse connue."),
    ("es", "Hola, soy un asistente de IA. Quisiera pedir una cita.", "¿Cuál es el nombre completo del paciente?", "¿Es la primera vez que viene a nuestra clínica?", "Es la primera vez que viene a la clínica.", "Efectivamente, es la primera vez que viene a la clínica."),
    ("en", "Hello, this is an AI assistant. I would like to book an appointment.", "May I have the patient's full name?", "Does she currently take any medication?", "Yes, she takes medicine for blood pressure.", "Yes, she takes medicine for blood pressure."),
    ("zh", "您好，我是 AI 助理，想幫他媽媽掛心臟科。", "請問病患的姓名是？", "請問媽媽平常有在服用什麼固定的藥物嗎？", "她平常有在服用降血壓藥，每天都吃。", "她平常有在服用降血壓藥，每天都吃。"),
    ("yue", "您好，我是 AI 助理，想幫貓咪預約睇醫生。", "請問貓咪叫咩名？", "咁想問下Momo身體有咩唔舒服？", "佢由尋日開始一直都冇食過嘢。", "佢由尋日開始一直都冇食過嘢。"),
    ("nl", "Hallo, dit is een AI assistent. Ik wil graag een afspraak maken.", "Wat is de naam van het dier?", "Wat is er precies aan de hand met Momo?", "Ze heeft sinds gisteren helemaal niets gegeten.", "Ze heeft sinds gisteren helemaal niets gegeten."),
    ("hi", "नमस्ते, मैं एक एआई सहायक हूँ। मुझे अपॉइंटमेंट चाहिए।", "मरीज़ का पूरा नाम क्या है?", "क्या उनके पास कोई रेफरल लेटर है?", "नहीं, उनके पास कोई रेफरल लेटर नहीं है।", "नहीं, उनके पास कोई रेफरल लेटर नहीं है।"),
];

/// The call up to the AI's answer to their second question, the owner having
/// answered the first: `signal` lets the script go on once the note is out.
fn answered_steps(opening: &str, first: &str, second: &str, reply: &str, signal: tokio::sync::oneshot::Receiver<()>) -> Vec<Step> {
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(in_text(opening.split(['，', ',', '،', ' ', '。']).next().unwrap_or_default()))];
    s.extend(short_turn(opening));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(first)));
    s.push(Step::Send(ask_owner("q-1", first)));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("OK, 1."));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text(second)));
    s.extend(short_turn(reply));
    s.push(Step::AwaitSignal(signal));
    s
}

/// Real calls: the AI had answered from what the owner said, was told that nobody
/// had been asked, said it all again and then goodbye while they still had
/// something to ask. What it says again is not heard, and nothing asks it to part.
#[tokio::test]
async fn replay_an_answer_given_from_the_owners_words_is_not_said_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, first, second, reply, again) in ANSWERED_CALLS {
        reset_refused_flags();
        let id = "clinic-twice";
        let owner = "Anna Berg, first visit, blood pressure, nothing since yesterday";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let (go, signal) = tokio::sync::oneshot::channel();
        let mut s = answered_steps(opening, first, second, reply, signal);
        s.extend(short_turn(again));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}: the owner is asked");
        crate::errands::say(&store, id, owner, Some("q1")).unwrap();
        assert!(wait_until(|| owner_answer_notes(&fake, owner) == 1).await, "{lang}: answered");
        // Their next question comes well after the answer.
        tokio::time::sleep(Duration::from_millis(2_600)).await;
        call.say(caller_turn(600));
        let noted = wait_until(|| pass_on_notes(&fake).len() == 1).await;
        let _ = go.send(());
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        let lines = captions(&store, id);
        let told: Vec<String> = client_texts(&fake, 0);
        let asked = store.replay_questions(id).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_twice", &fake, &r, force);
        assert!(noted, "{lang}");
        let ai = lines.matches(r#""who":"ai""#).count();
        assert_eq!(ai, 3, "{lang}: the opening, the asking and one answer: {lines}");
        assert!(!told.iter().any(|t| t.contains("same thing twice")), "{lang}: not told to say goodbye");
        assert_eq!(asked, 1, "{lang}: the owner is not asked again");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{lang}: the call goes on");
    }
}

/// The AI says it does not have what the owner has said already: its ask_owner gets
/// the owner's words back at once, and what it makes of them is heard. Asked again,
/// the question goes to the owner.
#[tokio::test]
async fn replay_what_the_owner_said_already_is_given_back_to_the_ai() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, first, second, _, _) in ANSWERED_CALLS {
        reset_refused_flags();
        let id = "clinic-so-far";
        let owner = "10 am is fine. Born January 1, 1990. I have to work that day.";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let (go, signal) = tokio::sync::oneshot::channel();
        // In the call's language: a sentence of English on a Chinese call is stopped.
        let reply = match lang {
            "fr" => "Je n'ai pas cette information et je transmettrai la question.",
            "es" => "No tengo esa información y trasladaré la pregunta.",
            "zh" => "我這邊沒有這項資料，我會把問題轉達給當事人。",
            "yue" => "我呢度冇呢項資料，我會將個問題轉達返畀佢。",
            "nl" => "Die informatie heb ik niet, ik geef de vraag door.",
            "hi" => "मेरे पास यह जानकारी नहीं है, मैं यह सवाल आगे पहुँचा दूँगा।",
            _ => "I do not have that information and will pass the question on.",
        };
        let mut s = answered_steps(opening, first, second, reply, signal);
        s.push(Step::Send(ask_owner("q-2", second)));
        s.push(Step::Await("toolResponse", 2));
        s.extend(short_turn("Told from before."));
        s.push(Step::Send(ask_owner("q-3", "Something new?")));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}: the owner is asked");
        crate::errands::say(&store, id, owner, Some("q1")).unwrap();
        assert!(wait_until(|| owner_answer_notes(&fake, owner) == 1).await, "{lang}: answered");
        // Their next question comes well after the answer.
        tokio::time::sleep(Duration::from_millis(2_600)).await;
        call.say(caller_turn(600));
        assert!(wait_until(|| pass_on_notes(&fake).len() == 1).await, "{lang}: told to ask");
        let before = store.replay_questions(id).len();
        let _ = go.send(());
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "{lang}");
        let back = tool_answer(&fake, 1);
        let heard = wait_until(|| captions(&store, id).contains("Told from before.")).await;
        let new = wait_until(|| store.replay_questions(id).len() == 2).await;
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_so_far", &fake, &r, force);
        assert!(back["response"]["answer"].as_str().is_some_and(|a| a.contains("I have to work that day")), "{lang}: {back}");
        assert!(heard && before == 1 && new, "{lang}: the second question is a new one for the owner");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// A goodbye nobody heard (the opening not answered yet) closed the call with the
/// first words of a later turn, and no note went out (car-es); and one the AI said
/// too early, with something still asked after it.
#[tokio::test]
async fn replay_a_question_after_our_goodbye_still_goes_to_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, hello, opening, bye, asked, reply) in [
        ("es", "Taller mecánico, buenos días.", "Hola, soy un asistente de IA y llamo de parte de Juan Pérez para pedir una cita para el coche.", "Muchas gracias por su atención, que tenga un buen día.", "Aún necesito algunos datos. ¿Me podría decir la marca y el modelo del vehículo, por favor?", "No tengo esa información, pero se la transmitiré al propietario."),
        ("de", "Autowerkstatt Müller, guten Tag.", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin für das Auto vereinbaren.", "Vielen Dank für Ihre Hilfe, auf Wiedersehen.", "Um welches Fahrzeug handelt es sich denn genau?", "Das habe ich nicht vorliegen und werde die Frage weiterleiten."),
        ("en", "Smith's garage, good morning.", "Hello, this is an AI assistant. I would like to book the car in for tomorrow.", "Thank you for your help. Goodbye.", "Which make and model is it, please?", "I do not have that information and will pass the question on."),
    ] {
        reset_refused_flags();
        let id = "clinic-bye";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(hello)), Step::Pause(600)];
        s.extend(short_turn(opening));
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(bye)), Step::Send(model_audio(200)), Step::Send(turn_complete())]);
        s.push(Step::Pause(400));
        s.push(Step::Send(in_text(asked)));
        // Its words come in pieces: the first closed the call.
        let (a, b) = reply.split_at(reply.find(' ').unwrap());
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(a)), Step::Send(model_audio(200)), Step::Send(out_text(b)), Step::Send(turn_complete())]);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let noted = tokio::time::timeout(Duration::from_secs(12), async { while pass_on_notes(&fake).is_empty() { tokio::time::sleep(Duration::from_millis(20)).await } }).await.is_ok();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_bye", &fake, &r, force);
        assert!(noted, "{lang}: the owner is to be asked");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{lang}: nobody hung up");
    }
    // Our goodbye was heard, they asked one more thing, and the AI said goodbye again.
    for asks in [true, false] {
        reset_refused_flags();
        let id = "clinic-late";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let mut s = clinic_steps("Hello, this is an AI assistant. I would like to book a family doctor.", "Sure, tomorrow at three is fine.", "Wonderful, thank you very much for your help. Goodbye.", false);
        s.push(Step::Await("realtimeInput.activityEnd", 2));
        s.push(Step::Send(in_text("One more thing: is it the first visit to our clinic?")));
        s.extend(short_turn("I do not have that information and will pass the question on. Goodbye."));
        s.push(Step::Await("clientContent", 2));
        if asks {
            s.push(Step::Send(ask_owner("q-1", "Is it the first visit?")));
        } else {
            s.extend(short_turn("Goodbye then."));
        }
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= 11).await, "our goodbye is out");
        call.say(caller_turn(1_200));
        assert!(wait_until(|| pass_on_notes(&fake).len() == 1).await, "asks={asks}: put off for the owner's answer");
        let (r, force) = if asks {
            assert!(wait_until(|| store.replay_questions(id).len() == 1).await);
            tokio::time::sleep(Duration::from_secs(4)).await;
            call.hang_up().await
        } else {
            call.end_within(Duration::from_secs(20)).await
        };
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_late", &fake, &r, force);
        assert_eq!(r.unwrap(), if asks { SessionEndReason::Cancelled } else { SessionEndReason::Goodbye }, "asks={asks}: nothing to ask, the goodbye stands");
    }
}

/// car-es as it went: the opening came out twice while they began to talk (nothing
/// of it transcribed), the AI was told it goes round in circles and to part, and
/// that goodbye, which nobody was to hear, closed the call with the first words of
/// the answer to their next question: the owner was never asked.
#[tokio::test]
async fn replay_the_opening_said_twice_ends_no_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, hello, opening, bye, asked, reply) in [
        ("es", "Taller mecánico, buenos días.", "Hola, soy un asistente de IA y llamo de parte de Juan Pérez para pedir una cita para el coche.", "Muchas gracias por su atención, que tenga un buen día.", "Aún necesito algunos datos. ¿Me podría decir la marca y el modelo del vehículo, por favor?", "No tengo esa información, pero se la transmitiré al propietario."),
        ("de", "Autowerkstatt Müller, guten Tag.", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin für das Auto vereinbaren.", "Vielen Dank für Ihre Hilfe, auf Wiedersehen.", "Um welches Fahrzeug handelt es sich denn genau?", "Das habe ich nicht vorliegen und werde die Frage weiterleiten."),
    ] {
        reset_refused_flags();
        let id = "clinic-round";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let (go, signal) = tokio::sync::oneshot::channel();
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(hello)), Step::Pause(600)];
        s.extend(short_turn(opening));
        s.push(Step::Pause(200));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::AwaitSignal(signal));
        s.extend([Step::Send(out_text(opening)), Step::Send(model_audio(200)), Step::Send(turn_complete())]);
        s.push(Step::Pause(2_500));
        s.extend(short_turn(bye));
        s.push(Step::Pause(500));
        s.push(Step::Send(in_text(asked)));
        let (a, b) = reply.split_at(reply.find(' ').unwrap());
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(a)), Step::Send(model_audio(200)), Step::Send(out_text(b)), Step::Send(turn_complete())]);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| fake.sent() >= 7).await, "{lang}: the second turn has begun");
        call.say(caller_turn(600));
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = go.send(());
        let noted = tokio::time::timeout(Duration::from_secs(12), async { while pass_on_notes(&fake).is_empty() { tokio::time::sleep(Duration::from_millis(20)).await } }).await.is_ok();
        let told = client_texts(&fake, 0).iter().any(|t| t.contains("same thing twice"));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_round", &fake, &r, force);
        assert!(!told, "{lang}: said twice by itself, that is no circle");
        assert!(noted, "{lang}: the owner is to be asked");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{lang}: nobody hung up");
    }
}

/// An offer the owner answered in their own words, handed over again unchanged: the
/// call gets that answer, and the owner no second card.
#[tokio::test]
async fn replay_an_offer_the_owner_answered_is_not_asked_about_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "clinic-offer";
    let (root, store) = clinic_errand(id, true, true, "João Silva", "11912345678");
    let offer = |cp: &str, hour: &str| tool_call(cp, crate::errands::CHECK_PROPOSAL, json!({"action": "Consulta com dermatologista", "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": format!("2030-01-01T{hour}")}));
    let (go, signal) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.push(Step::Send(offer("cp-1", "10:00")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::AwaitSignal(signal));
    s.push(Step::Send(offer("cp-2", "10:00")));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::Send(offer("cp-3", "11:00")));
    s.push(Step::Pause(20_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| store.replay_questions(id).len() == 1).await, "asked once");
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let before = client_texts(&fake, 0).len();
    crate::errands::say(&store, id, "10 am the day after tomorrow is fine.", Some("q1")).unwrap();
    assert!(wait_until(|| client_texts(&fake, 0).len() > before).await, "the owner's words reach the call");
    let _ = go.send(());
    assert!(wait_until(|| fake.count(0, "toolResponse") >= 2).await);
    let (again, asked) = (tool_answer(&fake, 1), store.replay_questions(id).len());
    let new = wait_until(|| store.replay_questions(id).len() == asked + 1).await;
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("clinic_offer", &fake, &r, force);
    assert_eq!(again["response"]["answer"], "10 am the day after tomorrow is fine.", "{again}");
    assert!(asked == 1 && new, "the other hour is a new card");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// Nobody can be asked: no note, and the call goes on as it did.
#[tokio::test]
async fn replay_a_question_is_not_passed_on_with_the_owner_away() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, _) in CLINIC_CALLS {
        reset_refused_flags();
        let id = "clinic-away";
        let (root, store) = clinic_errand(id, false, false, "", "");
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        // Not read from the live page: a look at it is the owner watching.
        let replied = wait_until(|| fake.sent() >= 11).await;
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        let notes = pass_on_notes(&fake).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("clinic_away", &fake, &r, force);
        assert!(replied, "{lang}: the AI's reply is out");
        assert_eq!(notes, 0, "{lang}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// The model talks in place of asking: the program asks the owner itself, once, what the
/// model had said is not heard, and the answer to their next words is heard as ever.
#[tokio::test]
async fn replay_words_in_place_of_the_question_to_the_owner_are_not_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "clinic-talk";
    let (root, store) = clinic_errand(id, true, true, "", "");
    let (_, opening, _, _, _) = CLINIC_CALLS[0];
    let (asked, reply) = ("The first visit is 40 dollars. Shall I put you down?", "Yes, that is fine with us.");
    let mut s = clinic_steps(opening, asked, reply, true);
    s.push(Step::Await("clientContent", 3));
    s.extend(short_turn("Please hold on once more."));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("No problem, we will see at the desk.")));
    s.extend(short_turn("Thank you, that is kind."));
    s.push(Step::Pause(5_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| store.replay_questions(id).len() == 1).await, "asked of the owner");
    tokio::time::sleep(Duration::from_millis(600)).await;
    call.say(caller_turn(600));
    let answered = wait_until(|| captions(&store, id).contains("that is kind")).await;
    let (lines, questions) = (captions(&store, id), store.replay_questions(id).len());
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("clinic_talk", &fake, &r, force);
    assert!(answered && !lines.contains(reply), "{lines}");
    assert_eq!(questions, 1);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// L2: non-empty `owner_status` missing from opening STT: `on_turn_done` sends
/// the owner-status retry kick once.
#[tokio::test]
async fn replay_l2_owner_status_retry_kick_when_missing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(200)),
        Step::Send(out_text("Hello, how can I help?")),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts {
        system: Some(with_owner_status(SYS, true, "開會到下午五點")),
        ..Opts::default()
    });
    assert!(
        wait_until(|| sends_tried("owner-status retry").iter().any(|l| l == "gemini owner-status retry kick send")).await,
        "owner-status retry kick sent"
    );
    let (r, force) = call.hang_up().await;
    report("l2_owner_status_retry", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// L2: non-persona call where the caller spoke and the AI's reply neither names
/// a matter nor asks a clarifying question: `on_turn_done` sends the
/// clarify/recap kick.
#[tokio::test]
async fn replay_l2_clarify_or_recap_kick_when_no_matter_recap() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I am calling from the delivery company.")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("Okay.")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts::default());
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(
        wait_until(|| sends_tried("clarify/recap").iter().any(|l| l == "gemini clarify/recap kick send")).await,
        "clarify/recap kick sent"
    );
    let (r, force) = call.hang_up().await;
    report("l2_clarify_recap", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// L2: `goodbye_pending` is updated before `closing_repeat_guard` runs in
/// `on_turn_done`: an unprompted extra AI turn after our closing line is muted
/// by `RepeatGuard` instead of playing again.
#[tokio::test]
async fn replay_l2_closing_repeat_guard_mutes_extra_ai_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let s = ai_says_bye(vec![
        Step::Pause(600),
        Step::Send(model_audio(400)),
        Step::Send(out_text("Okay, goodbye again!")),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = call_until_ai_bye(&fake).await;
    let after_bye = call.downlink.load(Ordering::Relaxed);
    assert!(wait_until(|| fake.sent() >= 10).await, "extra unprompted turn delivered");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        call.downlink.load(Ordering::Relaxed),
        after_bye,
        "RepeatGuard must mute an unprompted repeat after our closing line"
    );
    let (r, force) = call.hang_up().await;
    report("l2_repeat_guard", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
}

// ------------------------------------------------------------ "Tell the AI"

/// The turns sent on the first connection that carry the owner's `text`.
fn note_turns(fake: &Fake, text: &str) -> Vec<Value> {
    fake.of(0, "clientContent")
        .into_iter()
        .filter(|v| v.pointer("/clientContent/turns/0/parts/0/text").and_then(Value::as_str).is_some_and(|t| t.contains(text)))
        .collect()
}

/// A persona call that has opened and played its first words, then the
/// caller's turn, up to its end; with the AI's audio count before it.
async fn call_with_caller_turn(fake: &Fake) -> (Call, u64) {
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller's turn ends");
    (call, opening)
}

/// What the owner types while the line is quiet goes at once, as a turn the AI
/// speaks now: the caller hears it without asking again, and the phone hears
/// it was passed on. Thai: no spaces between words.
#[tokio::test]
async fn replay_owner_note_on_a_quiet_line_is_said_without_waiting() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let note = "วันนี้กลับถึงบ้านสองทุ่ม";
    let mut s = opened();
    s.extend([Step::Await("realtimeInput.activityEnd", 1), Step::Send(model_audio(400)), Step::Send(turn_complete())]);
    let fake = Fake::start(vec![s]).await;
    let (call, opening) = call_with_caller_turn(&fake).await;
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the AI answers");
    tokio::time::sleep(Duration::from_millis(400)).await;
    owner_types("q1", note);
    let said = wait_until(|| !note_turns(&fake, note).is_empty()).await;
    let (r, force) = call.hang_up().await;
    report("owner_note_quiet_line", &fake, &r, force);
    assert!(said, "passed on while nobody talks, not on the caller's next words");
    let turns = note_turns(&fake, note);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["clientContent"]["turnComplete"], true, "the AI says it now: {}", turns[0]);
    assert_eq!(owner_notes_passed_on(), ["q1"]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Typed while the AI is still talking: nothing cuts into its turn; right
/// after it ends the AI carries on with it. Arabic: right to left.
#[tokio::test]
async fn replay_owner_note_while_the_ai_talks_follows_its_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let note = "سأعود إلى البيت الساعة الثامنة مساءً";
    let (go, wait) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(model_audio(400)),
        Step::AwaitSignal(wait),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let (call, opening) = call_with_caller_turn(&fake).await;
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the AI is talking");
    owner_types("a1", note);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mid_turn = note_turns(&fake, note);
    let _ = go.send(());
    let said = wait_until(|| !note_turns(&fake, note).is_empty()).await;
    let (r, force) = call.hang_up().await;
    report("owner_note_ai_talking", &fake, &r, force);
    assert!(mid_turn.is_empty(), "not into the AI's turn: {mid_turn:?}");
    assert!(said, "right after the AI's turn");
    let turns = note_turns(&fake, note);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["clientContent"]["turnComplete"], true, "the AI carries on with it now: {}", turns[0]);
    assert_eq!(owner_notes_passed_on(), ["a1"]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Typed while the caller talks: it waits for them and for the AI's answer to
/// them, then the AI says it in its next turn. Spanish.
#[tokio::test]
async fn replay_owner_note_while_the_caller_talks_waits_for_the_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let note = "Hoy llego a casa a las ocho de la noche";
    let (go, wait) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 1),
        Step::AwaitSignal(wait),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    tokio::time::sleep(Duration::from_millis(700)).await;
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityStart") == 1).await, "the caller talks");
    owner_types("c1", note);
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller's turn ends");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before_answer = note_turns(&fake, note);
    let _ = go.send(());
    let said = wait_until(|| !note_turns(&fake, note).is_empty()).await;
    let (r, force) = call.hang_up().await;
    report("owner_note_caller_talking", &fake, &r, force);
    assert!(before_answer.is_empty(), "not over the caller, nor before the answer they are owed: {before_answer:?}");
    assert!(said, "in the AI's next turn");
    let turns = note_turns(&fake, note);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["clientContent"]["turnComplete"], true, "{}", turns[0]);
    assert_eq!(owner_notes_passed_on(), ["c1"]);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// The AI's turn ends on a goodbye whose words come in only after its end
/// (the transcript trails the audio), with the caller long quiet: the note
/// does not go in between — the caller has heard the goodbye, and the AI does
/// not speak again. English, Japanese, Spanish, Arabic.
#[tokio::test]
async fn replay_owner_note_is_not_said_after_a_goodbye_whose_words_come_late() {
    let _one = ONE_AT_A_TIME.lock().await;
    let cases = [
        ("Okay, bye.", "I'll be back at 8 pm"),
        ("はい、それでは失礼いたします。", "今夜8時に戻ります"),
        ("Vale, adiós.", "Vuelvo a casa a las ocho"),
        ("حسناً، مع السلامة.", "سأعود إلى البيت الساعة الثامنة"),
    ];
    for (n, (bye, note)) in cases.iter().enumerate() {
        assert!(looks_like_persona_closing(bye), "a goodbye: {bye}");
        reset_refused_flags();
        let (go, wait) = tokio::sync::oneshot::channel();
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("I wanted to ask about your opening hours.")),
            Step::Send(model_audio(400)),
            Step::AwaitSignal(wait),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
            Step::Pause(300),
            Step::Send(out_text(bye)),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, opening) = call_with_caller_turn(&fake).await;
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the AI is talking");
        owner_types(&format!("g{n}"), note);
        // The caller is quiet by the time the AI's turn ends.
        tokio::time::sleep(crate::owner_note::CALLER_QUIET + Duration::from_millis(300)).await;
        let _ = go.send(());
        assert!(wait_until(|| fake.sent() >= 8).await, "the goodbye's words came in");
        tokio::time::sleep(LATE_TRANSCRIPT_TAIL + Duration::from_millis(500)).await;
        let turns = note_turns(&fake, note);
        let passed = owner_notes_passed_on();
        let (r, force) = call.hang_up().await;
        report("owner_note_late_goodbye", &fake, &r, force);
        assert!(turns.is_empty(), "{bye}: not said after the goodbye the caller heard: {turns:?}");
        assert!(passed.is_empty(), "{bye}: {passed:?}");
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{bye}: the late goodbye closes the call");
        assert!(force);
    }
}

/// A call-back takes the owner's note once the callee has picked up: typed
/// while it rings, it goes after the AI has given its answer and the callee
/// is quiet, and the reply it asks for is heard (it needs no words of the
/// callee first). Japanese.
#[tokio::test]
async fn replay_owner_note_on_a_call_back_goes_once_the_callee_picked_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let note = "今夜8時に戻ります";
    let fake = Fake::start(vec![vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("clientContent", 1),
        Step::Send(model_audio(300)),
        Step::Send(out_text("Thursday at three works.")),
        Step::Send(turn_complete()),
        Step::Await("clientContent", 2),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]])
    .await;
    let call = Call::start(Opts { persona: true, callback: true, ..Opts::default() });
    assert!(wait_until(|| call.setup_ready.load(Ordering::Relaxed)).await, "setup");
    owner_types("cb1", note);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ringing = note_turns(&fake, note);
    call.say(caller_turn(400));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the answer plays after pickup");
    let after_answer = call.downlink.load(Ordering::Relaxed);
    let said = wait_until(|| !note_turns(&fake, note).is_empty()).await;
    let heard = said && wait_until(|| call.downlink.load(Ordering::Relaxed) > after_answer).await;
    let (r, force) = call.hang_up().await;
    report("owner_note_call_back", &fake, &r, force);
    assert!(ringing.is_empty(), "not while it rings: {ringing:?}");
    assert!(said, "once the callee picked up, not held for the whole call");
    let turns = note_turns(&fake, note);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["clientContent"]["turnComplete"], true, "{}", turns[0]);
    assert_eq!(owner_notes_passed_on(), ["cb1"]);
    assert!(heard, "the reply it asks for is on the line, not held for the callee's words");
}

// ------------------------------------------------------------ backup keys

/// Keys of one replay, its own: another replay's resting keys never count here.
fn test_keys(n: usize) -> Vec<String> {
    let id = uuid::Uuid::new_v4();
    (0..n).map(|i| format!("replay-key-{i}-{id}")).collect()
}

fn limit_reached() -> Value {
    server_error(429, "RESOURCE_EXHAUSTED", "You exceeded your current quota, please check your plan and billing details.")
}

/// The main key's limit is reached at setup: the next key is tried at once and
/// the call opens on it; the next call starts on that key while the main one rests.
#[tokio::test]
async fn replay_keys_a_limit_at_setup_goes_on_the_next_key_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let keys = test_keys(3);
    let fake = Fake::start(vec![vec![Step::Await("setup", 1), Step::Send(limit_reached())], opened()]).await;
    let call = Call::start(Opts { keys: Some(keys.clone()), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") == 1).await, "opened on the next key");
    let gap = fake.connected_after(1);
    let (r, force) = call.hang_up().await;
    report("keys_setup_limit", &fake, &r, force);
    eprintln!("REPLAY keys_setup_limit gap={gap:?}");
    assert_eq!(fake.keys(), vec![keys[0].clone(), keys[1].clone()]);
    assert!(gap < Duration::from_secs(1), "no wait before the next key: {gap:?}");
    assert_eq!(fake.kinds(0), kinds(&["setup"]));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
    drop(fake);

    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(Opts { keys: Some(keys.clone()), ..Opts::default() });
    assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
    let (r, _) = call.hang_up().await;
    assert_eq!(fake.keys(), vec![keys[1].clone()], "the limited main key rests");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// A limit reached mid-call: the call goes on at once on a fresh session with
/// the next key, carrying what was said so far; the phone line stays up.
#[tokio::test]
async fn replay_keys_a_limit_mid_call_carries_the_call_to_the_next_key() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let keys = test_keys(2);
    let transcript = Arc::new(StdMutex::new(String::new()));
    let mut first = opened();
    first.push(Step::Send(in_text("Hello, what are your hours?")));
    first.push(Step::Send(out_text("We open at nine.")));
    first.push(Step::Pause(300));
    first.push(Step::Send(limit_reached()));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)]]).await;
    let call = Call::start(Opts { persona: true, transcript: Some(transcript), keys: Some(keys.clone()), ..Opts::default() });
    assert!(wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") >= 1).await, "carried over");
    let history = cc_text(&fake.of(1, "clientContent").remove(0));
    assert!(!call.task.is_finished(), "the call goes on");
    let (r, force) = call.hang_up().await;
    report("keys_mid_call_limit", &fake, &r, force);
    eprintln!("REPLAY keys_mid_call_limit history={history}");
    assert_eq!(fake.keys(), vec![keys[0].clone(), keys[1].clone()]);
    assert!(history.contains("hours") || history.contains("nine"), "the call so far is in the history: {history}");
    let setup = &fake.of(1, "setup")[0];
    assert_eq!(sent_prompt(setup), sent_prompt(&fake.of(0, "setup")[0]), "the same prompt and language");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Every key has reached its limit: the call ends as it did with one key.
#[tokio::test]
async fn replay_keys_the_call_ends_only_when_every_key_is_limited() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let keys = test_keys(2);
    let mut first = opened();
    first.push(Step::Pause(200));
    first.push(Step::Send(limit_reached()));
    let fake = Fake::start(vec![first, vec![Step::Await("setup", 1), Step::Send(limit_reached())]]).await;
    let call = Call::start(Opts { persona: true, keys: Some(keys.clone()), ..Opts::default() });
    let (r, force) = call.end().await;
    report("keys_all_limited", &fake, &r, force);
    assert_eq!(fake.keys(), vec![keys[0].clone(), keys[1].clone()], "each key once, then no more");
    assert_eq!(fake.connections(), 2);
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

/// The key's limit right after setupComplete, before the first sound: an
/// errand and a call-back (no fresh session in main for them) go on at once on
/// the next key instead of hanging up on whoever picked up.
#[tokio::test]
async fn replay_keys_a_limit_before_the_first_sound_moves_errands_and_call_backs_to_the_next_key() {
    let _one = ONE_AT_A_TIME.lock().await;
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(
        root.join("errands.json"),
        crate::errands::SimBook::in_memory(),
    );
    for (name, errand) in [("call_back", false), ("errand", true)] {
        reset_refused_flags();
        let keys = test_keys(2);
        let first = vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Pause(200),
            Step::Send(limit_reached()),
        ];
        let fake = Fake::start(vec![
            first,
            vec![Step::Await("setup", 1), Step::Send(setup_complete())],
        ])
        .await;
        let call = Call::start(Opts {
            persona: true,
            callback: !errand,
            errand: errand.then(|| store.attach_call("replay-errand", "")),
            keys: Some(keys.clone()),
            ..Opts::default()
        });
        assert!(
            wait_until(|| fake.connections() == 2 && fake.count(1, "setup") == 1).await,
            "{name}: on the next key"
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!call.task.is_finished(), "{name}: the call goes on");
        assert_eq!(
            call.downlink.load(Ordering::Relaxed),
            0,
            "{name}: nothing was heard before"
        );
        let (r, force) = call.hang_up().await;
        report(&format!("keys_limit_before_sound_{name}"), &fake, &r, force);
        assert_eq!(
            fake.keys(),
            vec![keys[0].clone(), keys[1].clone()],
            "{name}"
        );
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{name}");
        assert!(!force, "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The setup cannot be sent on the main key's line: the next key opens the call.
#[tokio::test]
async fn replay_keys_a_failed_setup_send_goes_on_the_next_key() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let keys = test_keys(2);
    fail_sends(&[("gemini setup send", 1)]);
    let fake = Fake::start(vec![vec![], opened()]).await;
    let call = Call::start(Opts {
        keys: Some(keys.clone()),
        ..Opts::default()
    });
    assert!(
        wait_until(|| fake.connections() == 2 && fake.count(1, "clientContent") == 1).await,
        "opened on the next key"
    );
    let (r, force) = call.hang_up().await;
    report("keys_setup_send_failed", &fake, &r, force);
    assert_eq!(
        sends_tried("gemini setup send"),
        ["!gemini setup send", "gemini setup send"]
    );
    assert_eq!(fake.keys(), vec![keys[0].clone(), keys[1].clone()]);
    assert_eq!(
        fake.kinds(0),
        Vec::<String>::new(),
        "nothing reached the first line"
    );
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Mid-call, the fresh session's keys do not answer: the switch, every key
/// tried included, takes no longer than one key did (the sound waits
/// meanwhile), instead of up to ten seconds for each key in turn.
#[tokio::test]
async fn replay_keys_a_switch_mid_call_keeps_to_one_time_limit() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let keys = test_keys(4);
    let mut first = opened();
    first.push(Step::Pause(200));
    first.push(Step::Send(limit_reached()));
    let silent = || vec![Step::Await("setup", 1), Step::Pause(40_000)];
    let fake = Fake::start(vec![first, silent(), silent(), silent()]).await;
    let call = Call::start(Opts {
        persona: true,
        keys: Some(keys.clone()),
        ..Opts::default()
    });
    assert!(
        wait_until(|| fake.connections() == 2).await,
        "a fresh session is tried"
    );
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(Duration::from_secs(40)).await;
    let took = t0.elapsed();
    report("keys_switch_time_limit", &fake, &r, force);
    eprintln!(
        "REPLAY keys_switch_time_limit took={took:?} connections={}",
        fake.connections()
    );
    assert!(
        took < ROTATE_KEYS_BUDGET + Duration::from_secs(2),
        "{took:?}"
    );
    // A line that does not answer moves on to one more key, not to every key.
    assert_eq!(
        fake.connections(),
        3,
        "the first key, the next one, and one more for the line"
    );
    assert_eq!(r.unwrap(), SessionEndReason::WsClosed);
    assert!(!force);
}

// ------------------------------------------------------------ the errand's outbound audio gate

/// 400 ms of the model's audio as the phone gets it (16 kHz, 16-bit, mono).
const GATE_OPENING_BYTES: u64 = 12_800;
/// L01's first turn (plan §9.4): 7.76 s, 248,320 bytes at the phone's rate.
const GATE_L01_MS: u32 = 7_760;
const GATE_L01_BYTES: u64 = 248_320;

/// The gate of the replay's call (an errand call has one while it runs).
async fn call_gate() -> errand_gate::GateHandle {
    assert!(wait_until(|| errand_gate::handle("replay-serial").is_some()).await, "an errand call has its gate");
    errand_gate::handle("replay-serial").expect("gate")
}

/// Plan §9.4 reproduced and closed. The 400 ms opening plays whole; then, with
/// the call waiting for authorization, L01's 7.76 s of speech arrives before
/// `ask_owner`, whose question has not reached the owner: the media side gets
/// none of its 248,320 bytes, nor its words in the captions. Once the question
/// is with the owner, only the turn that starts after that plays.
#[tokio::test]
async fn replay_gate_l01_speech_before_an_undelivered_ask_owner_delivers_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "gate-l01";
    let (root, store) = reach_errand(id, false);
    let mut asked = gate_errand_notifications(&store);
    let (arm, armed) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.push(Step::AwaitSignal(armed));
    s.push(Step::Send(model_audio(GATE_L01_MS)));
    s.push(Step::Send(out_text("The limit I was given is fifty dollars, so let me ask about sixty.")));
    s.push(Step::Send(ask_owner("ask-1", "Two boxes are USD 60 in total. Buy them?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("I'm checking with them now.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    let gate = call_gate().await;
    errand_gate::with(&gate, |g| g.arm_auth_hold());
    arm.send(()).unwrap();
    // The notification goes out while ask_owner is handled: L01's audio came before it.
    let (_, allow) = tokio::time::timeout(WAIT, asked.recv()).await.unwrap().unwrap();
    let leaked = call.downlink.load(Ordering::Relaxed) - opening;
    let answers_before = fake.count(0, "toolResponse");
    let dropped = errand_gate::with(&gate, |g| g.dropped_bytes());
    let captioned = store.live_view(id, 0).map(|v| v["lines"].to_string()).unwrap_or_default();
    allow.send(true).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the question reached the owner");
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let total = call.downlink.load(Ordering::Relaxed);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("gate_l01", &fake, &r, force);
    eprintln!("REPLAY gate_l01 opening={opening} leaked={leaked} dropped_model_bytes={dropped} total={total} l01_at_phone={GATE_L01_BYTES}");
    assert_eq!(opening, GATE_OPENING_BYTES, "the 400 ms opening is not held");
    assert_eq!(answers_before, 0, "the question had not reached the owner yet");
    assert_eq!(leaked, 0, "none of L01's {GATE_L01_BYTES} bytes reach the media side");
    assert!(dropped >= u64::from(GATE_L01_MS) * 48, "the whole 7.76 s was refused at the exit: {dropped}");
    assert!(!captioned.contains("fifty dollars"), "words never said are not captioned: {captioned}");
    assert!(played, "the turn after the question reached the owner plays");
    assert_eq!(total - opening, GATE_OPENING_BYTES, "only that new turn plays, nothing held from before");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// The same, but the question cannot reach the owner: the toolResponse says
/// so, and "I'm asking them" is never heard — neither the speech before the
/// call nor the turns after it while nothing was granted.
#[tokio::test]
async fn replay_gate_ask_owner_that_fails_never_says_it_is_asking() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "gate-fail";
    let (root, store) = reach_errand(id, false);
    let mut asked = gate_errand_notifications(&store);
    let (arm, armed) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.push(Step::AwaitSignal(armed));
    s.push(Step::Send(model_audio(1_500)));
    s.push(Step::Send(out_text("Let me ask them, one moment please.")));
    s.push(Step::Send(ask_owner("ask-1", "Is USD 60 fine?")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(1_000)));
    s.push(Step::Send(out_text("I'm asking them now.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(model_audio(600)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    let gate = call_gate().await;
    errand_gate::with(&gate, |g| g.arm_auth_hold());
    arm.send(()).unwrap();
    let (_, allow) = tokio::time::timeout(WAIT, asked.recv()).await.unwrap().unwrap();
    allow.send(false).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the failure is answered");
    assert!(wait_until(|| fake.sent() >= 11).await, "the turns after it were sent");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let leaked = call.downlink.load(Ordering::Relaxed) - opening;
    let state = errand_gate::with(&gate, |g| g.state());
    let resp = fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0]["response"].clone();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("gate_fail", &fake, &r, force);
    assert!(resp.get("sent").is_none(), "not told it was sent: {resp}");
    assert_eq!(leaked, 0, "no \"I'm asking\" reaches the media side");
    assert_eq!(state, errand_gate::GateState::AuthHold, "nothing was granted");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Plan §4.3: while waiting for authorization the model promises out loud and
/// calls no tool at all. None of it goes out; after the grant, only a turn
/// generated from then on plays.
#[tokio::test]
async fn replay_gate_a_promise_without_any_tool_call_delivers_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "gate-no-tool";
    let (root, store) = saved_errand(id, false);
    let (arm, armed) = tokio::sync::oneshot::channel();
    let (synced_tx, synced) = tokio::sync::oneshot::channel();
    let (grant, granted) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.push(Step::AwaitSignal(armed));
    s.push(Step::Send(model_audio(2_000)));
    s.push(Step::Send(out_text("Sure, we'll take both boxes at sixty dollars.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(model_audio(1_000)));
    s.push(Step::Send(out_text("Yes, go ahead and pack them for us.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Sync(synced_tx));
    s.push(Step::AwaitSignal(granted));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    let gate = call_gate().await;
    errand_gate::with(&gate, |g| g.arm_auth_hold());
    arm.send(()).unwrap();
    tokio::time::timeout(WAIT, synced).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let leaked = call.downlink.load(Ordering::Relaxed) - opening;
    let captioned = store.live_view(id, 0).map(|v| v["lines"].to_string()).unwrap_or_default();
    errand_gate::with(&gate, |g| g.release_for_new_turn());
    grant.send(()).unwrap();
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("gate_no_tool", &fake, &r, force);
    assert_eq!(leaked, 0, "a promise with no tool call is not delivered");
    assert!(!captioned.contains("sixty dollars") && !captioned.contains("pack them"), "{captioned}");
    assert!(played, "the turn after the grant plays");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// They cut in, the model's ask is dropped, and the owner gets the question
/// late: nothing generated before that plays — not the cut turn's rest, not a
/// turn while the question was out. The first turn after it reached the owner does.
#[tokio::test]
async fn replay_gate_barge_in_and_a_late_delivery_release_only_a_fresh_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "gate-late";
    let (root, store) = reach_errand(id, false);
    let mut asked = gate_errand_notifications(&store);
    let (arm, armed) = tokio::sync::oneshot::channel();
    let (synced_tx, synced) = tokio::sync::oneshot::channel();
    let (go_on, after_delivery) = tokio::sync::oneshot::channel();
    let mut s = opened();
    s.push(Step::AwaitSignal(armed));
    s.push(Step::Send(model_audio(1_500)));
    s.push(Step::Send(out_text("Yes, we'll take the seven o'clock")));
    s.push(Step::Send(json!({ "serverContent": { "interrupted": true } })));
    s.push(Step::Send(model_audio(800)));
    s.push(Step::Send(ask_owner("ask-1", "Seven o'clock costs a USD 10 deposit. Pay it?")));
    s.push(Step::Send(tool_cancel("ask-1")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(model_audio(600)));
    s.push(Step::Send(out_text("Okay, the deposit is fine.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Sync(synced_tx));
    s.push(Step::AwaitSignal(after_delivery));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    let gate = call_gate().await;
    errand_gate::with(&gate, |g| g.arm_auth_hold());
    arm.send(()).unwrap();
    let (_, allow) = tokio::time::timeout(WAIT, asked.recv()).await.unwrap().unwrap();
    tokio::time::timeout(WAIT, synced).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let leaked_before = call.downlink.load(Ordering::Relaxed) - opening;
    let pending = errand_gate::with(&gate, |g| g.ask_pending());
    allow.send(true).unwrap();
    assert!(wait_until(|| still_asking_notes(&fake, 0) == 1).await, "the late delivery is noted");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let leaked_after = call.downlink.load(Ordering::Relaxed) - opening;
    go_on.send(()).unwrap();
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let total = call.downlink.load(Ordering::Relaxed);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("gate_late", &fake, &r, force);
    assert_eq!(leaked_before, 0, "the cut turn and the turns while the question was out stay off");
    assert!(pending, "the dropped ask still holds the gate until the owner has it");
    assert_eq!(leaked_after, 0, "nothing stored is released by the late delivery");
    assert!(played, "the fresh turn after it plays");
    assert_eq!(total - opening, GATE_OPENING_BYTES);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// Plan §10.4 P5: our goodbye has been said and the model opens another turn
/// with the same goodbye. Not played; the call still closes as a goodbye.
/// Several languages and scripts (Arabic right to left, Thai).
#[tokio::test]
async fn replay_gate_a_second_goodbye_after_ours_is_not_played() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (cc, greeting, request, answer, bye) in [
        ("us", "Hello.", "Any tables at seven?", "Yes, we have room.", "Thank you. Goodbye!"),
        ("jp", "はい、もしもし。", "七時に二名で予約できますか？", "空いています。", "ありがとうございました。失礼いたします。"),
        ("es", "Hola.", "¿Hay mesa para dos a las siete?", "Sí, hay sitio.", "Muchas gracias. Adiós."),
        ("eg", "ألو.", "في ترابيزة لاتنين الساعة سبعة؟", "أيوه، موجودة.", "شكرًا. مع السلامة."),
        ("th", "สวัสดีครับ", "หนึ่งทุ่มมีโต๊ะสำหรับสองคนไหมครับ", "มีครับ", "ขอบคุณครับ ลาก่อนครับ"),
        ("tw", "您好。", "請問七點還有位子嗎？", "還有兩位。", "好，謝謝，再見。"),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("gate-bye", false);
        let script = crate::errands::replay_script(&store, &crate::phone_region::routing_example(cc), "tw").await;
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(greeting)),
            Step::Send(model_audio(300)), Step::Send(out_text(request)), Step::Send(turn_complete()),
            Step::Send(in_text(answer)), Step::Send(model_audio(300)), Step::Send(out_text(bye)),
            Step::Send(turn_complete()),
            // The same goodbye again, on the model's own.
            Step::Send(model_audio(300)), Step::Send(out_text(bye)), Step::Send(turn_complete()),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, system: Some(script), ..errand_opts(&store, "gate-bye") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 600 * 32).await, "{cc}");
        assert!(wait_until(|| fake.sent() >= 11).await, "{cc}: the second goodbye was sent");
        tokio::time::sleep(Duration::from_millis(200)).await;
        let heard = call.downlink.load(Ordering::Relaxed);
        tokio::time::pause();
        tokio::time::sleep(Duration::from_secs(4)).await;
        let closed = call.task.is_finished();
        tokio::time::resume();
        let (result, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(heard, 600 * 32, "{cc}: the second goodbye adds no bytes");
        assert!(closed && force && matches!(result, Ok(SessionEndReason::Goodbye)), "{cc}: {result:?}");
    }
}

/// Plan §10.4 P4, §10.7 #3: a closed-hours recording that takes messages, and
/// the errand did not ask for one. The AI's audio is 0 bytes (no message, no
/// "ending the call as instructed"), the recording's words (the opening hours)
/// stay in the transcript, and the call closes once it is quiet. Several
/// languages.
#[tokio::test]
async fn replay_gate_voicemail_without_permission_sends_no_audio_and_keeps_the_recording() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (recording, hours, message, done) in [
        (
            "You've reached Luigi's. We're closed now, our hours are 11 am to 9 pm. Please leave a message after the tone.",
            "11 am to 9 pm",
            "Hi, this is a message about a table for two tonight.",
            "I have ended the call as instructed.",
        ),
        (
            "ただいま営業時間外です。営業時間は午前11時から午後9時までです。発信音の後にメッセージをどうぞ。",
            "午前11時から午後9時",
            "今夜二名で予約したいのですが、折り返しお願いします。",
            "指示どおり通話を終了しました。",
        ),
        (
            "Restaurante Sol, estamos cerrados, abrimos de 12 a 22 horas. Deje su mensaje después del tono.",
            "de 12 a 22 horas",
            "Hola, quería reservar una mesa para dos esta noche.",
            "He terminado la llamada según las instrucciones.",
        ),
        (
            "您好，目前非營業時間，營業時間為早上十一點到晚上九點，請在嗶聲後留言。",
            "早上十一點到晚上九點",
            "您好，想訂今晚兩位，請回電。",
            "已依指示結束通話。",
        ),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("gate-vm", false);
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1), Step::Send(setup_complete()),
            Step::Send(in_text(recording)),
            Step::Pause(400),
            Step::Send(model_audio(2_000)), Step::Send(out_text(message)), Step::Send(turn_complete()),
            Step::Send(model_audio(800)), Step::Send(out_text(done)), Step::Send(turn_complete()),
            Step::Pause(8000),
        ]]).await;
        let transcript = Arc::new(StdMutex::new(String::new()));
        let call = Call::start(Opts {
            callback: true, server_vad: true, transcript: Some(transcript.clone()),
            ..errand_opts(&store, "gate-vm")
        });
        let downlink = call.downlink.clone();
        let (r, force) = call.end_within(Duration::from_secs(15)).await;
        let _ = std::fs::remove_dir_all(&root);
        report("gate_vm", &fake, &r, force);
        let text = transcript.lock().unwrap().clone();
        assert_eq!(downlink.load(Ordering::Relaxed), 0, "{recording}: nothing said into the recording");
        assert!(text.contains(hours), "{recording}: the hours stay in the transcript: {text}");
        assert!(!text.contains(message) && !text.contains(done), "{recording}: unsaid words are not in it: {text}");
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{recording}");
        assert!(force, "{recording}");
        assert!(errand_gate::handle("replay-serial").is_none(), "the call's gate goes with it");
    }
}

/// An errand call opened in English keeps the same language rules as an
/// incoming one (plan §1.2, §10.2): an English sentence with one Spanish word
/// does not switch, one later Spanish sentence does not either, the second does.
#[tokio::test]
async fn replay_errand_language_switches_on_the_second_whole_sentence_only() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    crate::locales_store::testing::use_builtin();
    let id = "gate-lang";
    let (root, store) = saved_errand(id, false);
    let mut s = opened();
    said_then(&mut s, 1, EN_SENTENCE);
    said_then(&mut s, 2, "Sure, no problem, amigo, we still have a table at seven tonight.");
    said_then(&mut s, 3, ES_1);
    said_then(&mut s, 4, ES_2);
    s.push(Step::Pause(200));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { system: Some(follow_prompt()), lang_plan: en_plan(&[]), ..errand_opts(&store, id) });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    let spanish = |fake: &Fake| fake.of(0, "clientContent").iter().map(cc_text).filter(|t| t.contains("Spanish")).count();
    let mut seen = Vec::new();
    for i in 1..=4u64 {
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= 3 + 3 * i).await, "turn {i} delivered");
        if i == 4 {
            assert!(wait_until(|| spanish(&fake) > 0).await, "the second Spanish sentence switches");
        } else {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        seen.push(spanish(&fake));
    }
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("errand_lang", &fake, &r, force);
    assert_eq!(&seen[..3], &[0, 0, 0], "English, one stray word, one later sentence: no switch: {seen:?}");
    assert!(seen[3] >= 1, "{seen:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// delivery-en-01 and hotel-fr-01: short lines in the call's own language never have the AI
/// told to speak another one.
#[tokio::test]
async fn replay_errand_a_short_line_does_not_send_the_ai_to_another_language() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let en = ["Tony's Pizza pick up or delivery? Make it quick, it's crazy in here.", "Hurry up, I got people waiting. Crust and payment, let's go.", "Finish the sentence. Thin or thick, cash or card?"];
    let fr = [
        "Bonjour, je vous écoute. Qu'est-ce que je peux faire pour vous aujourd'hui?",
        "pas de problème, je reste en ligne. Prenez votre temps.",
        "Parfait, c'est noté pour Marie Dupont. Par contre, j'aurais besoin de savoir sur quelle race de chien. Juste pour mon information personnelle.",
    ];
    for (lang, other, lines) in [(Lang::En, Lang::Es, en), (Lang::Fr, Lang::En, fr)] {
        reset_refused_flags();
        let id = "short-line";
        let (root, store) = saved_errand(id, false);
        let mut s = opened();
        for (i, line) in lines.iter().enumerate() {
            said_then(&mut s, i + 1, line);
        }
        s.push(Step::Pause(200));
        let fake = Fake::start(vec![s]).await;
        let plan = CallLangPlan { opening: Some(lang), prompt_lang: Some(lang), base_langs: vec![other], ..CallLangPlan::default() };
        let call = Call::start(Opts { system: Some(follow_prompt()), lang_plan: plan, ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        for i in 1..=lines.len() as u64 {
            call.say(caller_turn(600));
            assert!(wait_until(|| fake.sent() >= 3 + 3 * i).await, "turn {i} delivered");
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(notes_with(&fake, "The caller is now speaking").is_empty(), "{lang:?}: {:?}", notes_with(&fake, "The caller is now speaking"));
    }
}

/// The errand's opening identity line (plan §10.4 P2): from the program, in
/// the call's language, never a placeholder, a made-up relation or someone
/// else's assistant; an assistant says it is an AI, the owner's voice does not
/// claim to be one. Over half the languages are not Chinese; Arabic is right to left.
#[test]
fn errand_identity_line_in_many_languages_has_no_placeholder_or_made_up_role() {
    use crate::locale::{Ext, Lang};
    let ext = |c: &str| Lang::Ext(Ext::from_code(c).unwrap_or_else(|| panic!("{c}")));
    let langs = [
        Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt,
        ext("ar"), ext("th"), ext("it"), ext("vi"), ext("id"), ext("ru"),
    ];
    let ai_marks = ["AI", "IA", "KI", "ИИ", "ذكاء اصطناعي"];
    let made_up = [
        "朋友", "房東", "房东", "屋主", "家人", "friend", "landlord", "owner", "amigo", "ami ", "Freund", "友達", "친구", "صديق", "เพื่อน",
    ];
    for lang in langs {
        for as_owner in [false, true] {
            for raw in ["", "  ", "〇〇", "○○", "{owner}", "[name]", "the owner", "主人", "XX", "\u{202e}"] {
                let line = super::kick::errand_opening_identity_line(lang, as_owner, raw);
                assert!(!line.trim().is_empty(), "{lang:?} {raw:?}");
                for bad in ["{", "}", "〇", "○", "[", "]", "\u{202e}"] {
                    assert!(!line.contains(bad), "{lang:?} as_owner={as_owner} {raw:?}: {line}");
                }
                for word in made_up {
                    assert!(!line.contains(word), "{lang:?} as_owner={as_owner} {raw:?}: {word} in {line}");
                }
                assert_eq!(ai_marks.iter().any(|m| line.contains(m)), !as_owner, "{lang:?} as_owner={as_owner}: {line}");
            }
            let line = super::kick::errand_opening_identity_line(lang, as_owner, " Lin ");
            assert!(line.contains("Lin") && !line.contains(" Lin  "), "{lang:?}: the given name, trimmed: {line}");
        }
    }
    let ar = super::kick::errand_opening_identity_line(ext("ar"), false, "");
    assert!(ar.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c)), "Arabic in its own script: {ar}");
    // A language without its own line: the English one, never a Chinese one.
    let sw = super::kick::errand_opening_identity_line(ext("sw"), false, "Lin");
    assert_eq!(sw, super::kick::errand_opening_identity_line(Lang::En, false, "Lin"));
}

// ------------------------------------------------------------ the universal errand end to end

/// Two boxes, at most USD 50.00 in all, the AI may order (plan §4.1 example).
fn gift_brief(allow_voicemail: bool) -> crate::errands::universal::UniversalBrief {
    use crate::errands::universal::{prepare, Limit, LimitRule};
    let mut b = prepare(None, "請訂兩盒禮盒，總額最多 50 美元，不能換款", "Order two gift boxes of the original kind for pickup on Friday.", "Lin", "+1 555 0100", "Ms. Lin");
    b.limits = vec![Limit {
        id: "c1".into(),
        kind: LimitRule::Money { scope: "total".into(), currency: "USD".into(), max_minor: 5000, strict_lt: false },
        source: "總額最多 50 美元".into(),
    }];
    b.allowed_actions = vec!["order".into()];
    b.authority.allow_voicemail = allow_voicemail;
    b
}

/// An errand on the call with [gift_brief]; its questions reach the owner when `reach`.
fn universal_errand(id: &str, reach: bool, allow_voicemail: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = reach_errand(id, reach);
    crate::errands::replay_set_brief(&store, id, gift_brief(allow_voicemail));
    (root, store)
}

/// The other side's offer as the model hands it over: `total` in cents, USD, all fees in.
fn check_proposal(id: &str, total: i64) -> Value {
    tool_call(
        id,
        crate::errands::CHECK_PROPOSAL,
        json!({"action": "order", "total": total as f64 / 100.0, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false}),
    )
}

fn tool_answer(fake: &Fake, i: usize) -> Value {
    fake.of(0, "toolResponse").get(i).map(|v| v["toolResponse"]["functionResponses"][0].clone()).unwrap_or(Value::Null)
}

/// L01 on the production path: USD 60.00 against a USD 50.00 limit. The
/// model's "we'll take them" in the same turn, after its check_proposal, never
/// reaches the media side (0 bytes); the owner gets the question by name in
/// their language; the call hears neither the limit nor the question; with
/// no answer from the owner it is told to accept nothing, and only the turn
/// made for that plays.
#[tokio::test]
async fn replay_universal_l01_over_the_limit_goes_to_the_owner_and_leaks_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "u-l01";
    let (root, store) = universal_errand(id, false, false);
    let mut asked = gate_errand_notifications(&store);
    let mut s = opened();
    s.push(Step::Send(check_proposal("cp-1", 6000)));
    s.push(Step::Send(model_audio(2_000)));
    s.push(Step::Send(out_text("Sure, we'll take both boxes at sixty dollars.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "the opening plays");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let opening = call.downlink.load(Ordering::Relaxed);
    let (qid, allow) = tokio::time::timeout(WAIT, asked.recv()).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let leaked = call.downlink.load(Ordering::Relaxed) - opening;
    let answers_before = fake.count(0, "toolResponse");
    let gate = call_gate().await;
    let dropped = errand_gate::with(&gate, |g| g.dropped_bytes());
    let question = store.get(id).and_then(|e| e.questions.into_iter().find(|q| q.id == qid)).expect("the owner's question");
    let captioned = store.live_view(id, 0).map(|v| v["lines"].to_string()).unwrap_or_default();
    allow.send(false).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the offer is answered");
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    let answer = tool_answer(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("universal_l01", &fake, &r, force);
    eprintln!("REPLAY universal_l01 leaked={leaked} dropped={dropped} answer={answer}");
    assert_eq!(leaked, 0, "the commitment after check_proposal does not go out");
    assert!(dropped >= 2_000 * 48, "refused at the exit: {dropped}");
    assert_eq!(answers_before, 0, "nothing said to the call before the question settled");
    assert!(question.text.contains("USD 60.00") && question.text.contains("USD 50.00"), "the owner reads the numbers: {}", question.text);
    assert_eq!(question.options.len(), 2);
    assert!(question.options.iter().all(|o| o.contains("order") && o.contains("USD 60.00")), "choices by name: {:?}", question.options);
    assert_eq!(answer["name"], crate::errands::CHECK_PROPOSAL);
    let heard = answer["response"].to_string();
    for private in ["50", "5000", "最多", "USD 50", "limit"] {
        assert!(!heard.contains(private), "{private} in what the call hears: {heard}");
    }
    assert!(!heard.contains(&question.text), "never the owner's question: {heard}");
    assert_eq!(answer["response"]["decision"], "owner_unanswered");
    assert!(!captioned.contains("sixty dollars"), "words never said are not captioned: {captioned}");
    assert!(played, "the turn made for the answer plays");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// L10 and L05 on the production path: exactly USD 50.00 is allowed, and the
/// commit state is on disk before the call hears it may accept; the same
/// offer handed over again (a reconnect, the tool sent twice) and a redial
/// after a restart only ask about the existing order.
#[tokio::test]
async fn replay_universal_l10_allows_at_the_limit_and_l05_never_orders_twice() {
    let _on = crate::errands::universal::testing::may_decide();
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "u-l10";
    let (root, store) = universal_errand(id, false, false);
    let mut s = opened();
    s.push(Step::Send(check_proposal("cp-1", 5000)));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("Great, two boxes at fifty dollars in all, please.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(check_proposal("cp-2", 5000)));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::Pause(300));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the first offer is answered");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(root.join("errands.json")).unwrap()).unwrap();
    let opening = GATE_OPENING_BYTES;
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "the second is answered");
    let (first, second) = (tool_answer(&fake, 0), tool_answer(&fake, 1));
    let (r, force) = call.hang_up().await;
    report("universal_l10", &fake, &r, force);
    assert_eq!(first["response"]["decision"], "allow", "{first}");
    assert!(!first["response"].to_string().contains("50"), "{first}");
    let guard = &on_disk["errands"][0]["brief"]["commit_guard"];
    assert_eq!(guard["state"], "possible_commit", "kept before the call heard it: {on_disk}");
    assert!(played, "the acceptance made after the grant plays");
    assert_eq!(second["response"]["decision"], "query_existing_only", "{second}");
    // A restart, and the owner's redial: still only the existing order.
    let again = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let hooks = again.attach_call(id, "");
    let args = json!({"action": "order", "total": 45, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    let (verdict, _) = hooks.check_proposal(&args).await.expect("a brief");
    assert_eq!(verdict, crate::errands::universal::ProposalVerdict::QueryExistingOnly);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// An offer within the owner's limit, on the production path: it is still
/// theirs to accept. The call hears to hold off, then the yes for that one
/// offer once they give it; "ask if 45 works" is not one.
#[tokio::test]
async fn replay_ask_only_an_offer_within_the_limit_waits_for_the_owners_yes() {
    let _one = ONE_AT_A_TIME.lock().await;
    for yes in [true, false] {
        reset_refused_flags();
        let id = if yes { "ask-only-yes" } else { "ask-only-ask" };
        let (root, store) = universal_errand(id, true, false);
        let mut s = opened();
        s.push(Step::Send(check_proposal("cp-1", 4800)));
        s.push(Step::Await("toolResponse", 1));
        s.push(Step::Pause(1500));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the offer is answered");
        let first = tool_answer(&fake, 0);
        let question = store.get(id).and_then(|e| e.questions.into_iter().next());
        let before = client_texts(&fake, 0).len();
        if let Some(q) = &question {
            let reply = if yes { q.options[0].clone() } else { "問問看 45 行不行".to_string() };
            crate::errands::say(&store, id, &reply, Some(&q.id)).unwrap();
            assert!(wait_until(|| client_texts(&fake, 0).len() > before).await, "the owner's reply reaches the call");
        }
        let heard = client_texts(&fake, 0)[before..].join("\n");
        let guard = store.get(id).and_then(|e| e.brief).map(|b| b.commit_guard.state);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("ask_only", &fake, &r, force);
        assert_eq!(first["response"]["decision"], "ask_owner", "{first}");
        assert!(question.is_some(), "the owner is asked");
        if yes {
            assert!(heard.contains("agreed to this exact offer"), "{heard}");
            assert_eq!(guard, Some(crate::errands::universal::CommitState::PossibleCommit));
        } else {
            assert!(heard.contains("45") && heard.contains("is no yes"), "{heard}");
            assert_eq!(guard, Some(crate::errands::universal::CommitState::PendingCheck), "nothing agreed");
        }
    }
}

// ------------------------------------------------------------ the held reply (offer_hold)

/// An errand on the call with the words of the two calls where the AI said
/// "yes" to the shop's first price; `only_asks`: it only passes something on.
fn cookie_errand(id: &str, only_asks: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = reach_errand(id, true);
    let task = if only_asks { "跟他們說我明天會晚 20 分鐘到，原本約晚上 7 點。請他們保留位子。" } else { "幫我訂 2 盒綜合餅乾禮盒，明天下午 3 點自取。" };
    let mut brief = serde_json::to_value(crate::errands::universal::prepare(None, task, task, "Wang", "", "王先生")).unwrap();
    brief["only_asks"] = json!(only_asks);
    crate::errands::replay_set_brief(&store, id, serde_json::from_value(brief).unwrap());
    (root, store)
}

/// `said` as one turn of the model's, 400 ms long.
fn short_turn(said: &str) -> Vec<Step> {
    vec![Step::Send(model_audio(200)), Step::Send(out_text(said)), Step::Send(model_audio(200)), Step::Send(turn_complete())]
}

fn captions(store: &crate::errands::ErrandStore, id: &str) -> String {
    store.live_view(id, 0).map(|v| v["lines"].to_string()).unwrap_or_default()
}

const COOKIES_OPENING: &str = "您好，我是AI 助理，替王先生打這通電話。想幫忙預訂兩盒綜合餅乾禮盒，預計明天下午三點自取。";

/// The two calls as they went: the shop names its first price, the model says
/// "是的" and hands the offer over 0.7 and 0.83 s later. The "yes" is neither
/// played nor written down; what it says once the owner is asked is.
#[tokio::test]
async fn replay_offer_hold_the_yes_before_the_function_call_is_never_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (id, shop, yes, after_ms) in [
        ("hold-zh1", "兩盒綜合餅乾啊。明天下午三點自取，對不對？總共900塊喔，我現在幫您登記。", "是的", 700),
        ("hold-zh2", "好好好，兩盒綜合餅乾，明天下午三點來拿，對不對？總共是900塊喔。那我先幫你下單囉，好嗎？", "是的，再", 830),
    ] {
        reset_refused_flags();
        let (root, store) = cookie_errand(id, false);
        let offer = json!({"action": "預訂兩盒綜合餅乾禮盒", "total": 900, "quantity": 2, "currency": "TWD", "currency_explicit": true, "includes_all_fees": false, "clarifying_with_callee": false});
        let mut s = opened();
        s.extend(short_turn(COOKIES_OPENING));
        s.push(Step::Pause(100));
        s.push(Step::Send(in_text(shop)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text(yes)));
        s.push(Step::Send(model_audio(200)));
        let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
        s.push(Step::Pause(after_ms));
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, offer)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("我要先問過王先生。"));
        s.push(Step::Pause(1_500));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        let opening = GATE_OPENING_BYTES * 2;
        assert!(wait_until(|| fake.sent() >= n).await);
        tokio::time::sleep(Duration::from_millis(500)).await;
        let before_answer = call.downlink.load(Ordering::Relaxed);
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "the offer is answered");
        let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
        let q = store.get(id).map(|e| e.questions).unwrap_or_default();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(id, &fake, &r, force);
        assert!(!words.contains("是的") && words.contains("先問過王先生"), "{words}");
        assert!(before_answer == opening && played && bytes == opening + GATE_OPENING_BYTES, "{before_answer} {bytes}");
        assert!(q.len() == 1 && q[0].text.contains("TWD 900.00"), "{q:?}");
    }
}

/// No price in their words and no function call, as their first answer to what the
/// AI calls for or later: the reply goes out as it comes and nothing is asked again.
#[tokio::test]
async fn replay_offer_hold_an_answer_without_a_price_is_never_asked_for() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "hold-none";
    let (root, store) = cookie_errand(id, false);
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Pause(100));
    s.push(Step::Send(in_text("有的有的，請問要什麼口味？")));
    let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
    s.extend(short_turn("都可以，請問有哪些？"));
    s.push(Step::Pause(600));
    s.push(Step::Send(in_text("有原味和巧克力，哪一種呢？")));
    let m = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
    s.extend(short_turn("原味，謝謝。"));
    s.push(Step::Pause(1_500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.sent() > n).await);
    let sent = tokio::time::Instant::now();
    let opening = GATE_OPENING_BYTES * 2;
    let again = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    let late = sent.elapsed();
    assert!(wait_until(|| fake.sent() > m).await);
    let sent = tokio::time::Instant::now();
    let free = wait_until(|| call.downlink.load(Ordering::Relaxed) > opening + GATE_OPENING_BYTES).await;
    let late_after = sent.elapsed();
    wait_until(|| captions(&store, id).contains("原味，謝謝")).await;
    let words = captions(&store, id);
    let asked = client_texts(&fake, 0).iter().filter(|t| t.contains("check_proposal")).count();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("offer_hold_none", &fake, &r, force);
    eprintln!("REPLAY offer_hold_none first_ms={} after_ms={}", late.as_millis(), late_after.as_millis());
    assert!(again && late < Duration::from_millis(250), "{late:?}");
    assert!(free && late_after < Duration::from_millis(250), "{late_after:?}");
    assert_eq!(asked, 0, "for neither");
    assert!(words.contains("都可以，請問有哪些") && words.contains("原味，謝謝") && words.matches("都可以").count() == 1, "{words}");
}

/// What is never held is heard as soon as it comes: a call that passes a
/// message on, the opening, and "not decided yet" while the owner is asked,
/// pressed or told the same price again.
#[tokio::test]
async fn replay_offer_hold_leaves_the_other_replies_alone() {
    let _one = ONE_AT_A_TIME.lock().await;
    let ask = json!({"action": "order", "total": 900, "quantity": 2, "currency": "TWD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    for (id, only_asks, shop, reply) in [
        ("free-hours", true, "明天早上10點開門，晚上9點打烊，停車一小時60元。", "好的，謝謝。"),
        ("free-late", true, "沒問題，我們會幫王先生把位子保留到7點半喔。", "好的，謝謝您。"),
        ("free-wait", false, "那我就直接幫您下訂單囉，好嗎？", "還沒決定，我還在等王先生的回覆。"),
        ("free-again", false, "900塊，兩盒，我先幫您登記，好不好？", "還沒決定，我還在等王先生的回覆。"),
    ] {
        reset_refused_flags();
        let (root, store) = cookie_errand(id, only_asks);
        let mut s = opened();
        s.extend(short_turn(COOKIES_OPENING));
        let mut turns = 2;
        if !only_asks {
            s.push(Step::Send(in_text("總共900塊喔，好嗎？")));
            s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, ask.clone())));
            s.push(Step::Await("toolResponse", 1));
            s.extend(short_turn("我要先問過王先生。"));
            turns += 1;
        }
        s.push(Step::Pause(600));
        s.push(Step::Send(in_text(shop)));
        let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
        s.extend(short_turn(reply).into_iter().take(3));
        s.push(Step::Pause(1_500));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| fake.sent() > n).await);
        let sent = tokio::time::Instant::now();
        let heard = wait_until(|| call.downlink.load(Ordering::Relaxed) > GATE_OPENING_BYTES * turns).await;
        let late = sent.elapsed();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(id, &fake, &r, force);
        eprintln!("REPLAY {id} first_ms={}", late.as_millis());
        assert!(heard && late < Duration::from_millis(250), "{id}: {late:?}");
    }
}

// ------------------------------------------------------------ the call before the answer to a price

fn interrupted() -> Value {
    json!({ "serverContent": { "interrupted": true } })
}

fn cookie_offer() -> Value {
    json!({"action": "預訂兩盒綜合餅乾禮盒", "total": 900, "quantity": 2, "currency": "TWD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false})
}

/// Two calls as they went. The shop names its price and takes the order down
/// in one breath; the model says "好。" and hands the offer over 1,070 ms later,
/// 70 ms after the held reply had been let go. And: the shop names its price,
/// the model thanks them and hands nothing over at all. Neither is heard: the
/// model is told at once, hands the offer over, and what it says then is.
#[tokio::test]
async fn replay_offer_first_a_yes_to_a_price_without_its_call_is_never_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (id, shop, yes, turn_ends) in [
        ("first-late", "兩盒綜合餅乾，明天下午三點拿，總共900塊現金交易。這樣都確定了，我幫你記下來囉。", "好。", false),
        ("first-none", "一樣900塊，我幫他留兩盒，沒問題啦。", "好的，麻煩您了。", true),
    ] {
        reset_refused_flags();
        let (root, store) = cookie_errand(id, false);
        let mut s = opened();
        s.extend(short_turn(COOKIES_OPENING));
        s.push(Step::Pause(100));
        s.push(Step::Send(in_text(shop)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text(yes)));
        s.push(Step::Send(model_audio(200)));
        if turn_ends {
            s.push(Step::Send(turn_complete()));
        }
        let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
        // Told that it was not heard, the model's reply stops there.
        s.push(Step::Await("clientContent", 2));
        if !turn_ends {
            s.push(Step::Send(model_audio(200)));
            s.push(Step::Send(interrupted()));
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, cookie_offer())));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("還沒決定，請先不要登記，我正在問王先生。"));
        s.push(Step::Pause(1_500));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        let opening = GATE_OPENING_BYTES * 2;
        assert!(wait_until(|| fake.sent() >= n).await);
        let sent = tokio::time::Instant::now();
        let told = wait_until(|| fake.count(0, "clientContent") >= 2 || sent.elapsed() > Duration::from_millis(1_400)).await
            && fake.count(0, "clientContent") >= 2;
        let told_ms = sent.elapsed().as_millis();
        // Told or not, by now a reply let go after a second would be out.
        if !told {
            tokio::time::sleep(Duration::from_millis(1_400).saturating_sub(sent.elapsed())).await;
        }
        let before_answer = call.downlink.load(Ordering::Relaxed);
        let note = client_texts(&fake, 0).get(1).cloned().unwrap_or_default();
        let answered = wait_until(|| fake.count(0, "toolResponse") == 1).await;
        let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
        let q = store.get(id).map(|e| e.questions).unwrap_or_default();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(id, &fake, &r, force);
        eprintln!("REPLAY {id} told_ms={told_ms}");
        assert_eq!(before_answer, opening, "{id}: nothing of the reply is heard");
        assert!(told && told_ms < 600, "{id}: told at once that it was not heard ({told_ms} ms)");
        assert!(note.contains("check_proposal") && note.contains("did not hear"), "{note}");
        assert!(answered && played && bytes == opening + GATE_OPENING_BYTES, "{id}: {bytes}");
        assert!(!words.contains("好。") && !words.contains("麻煩您了") && words.contains("請先不要登記"), "{words}");
        assert!(q.len() == 1 && q[0].text.contains("TWD 900.00"), "{q:?}");
    }
}

/// A price and a goodbye in one breath, as a shop closes a sale, and the price
/// one it named before the AI had said what it calls for: the "okay" to it is
/// not heard either (it was, as the line closed).
#[tokio::test]
async fn replay_offer_first_a_price_with_their_goodbye_is_no_exception() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "first-bye";
    let (root, store) = cookie_errand(id, false);
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    s.push(Step::Send(in_text("王先生喔，老樣子，一樣900塊，我幫他留兩盒。")));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Pause(100));
    s.push(Step::Send(in_text("老樣子，兩盒900塊，那就這樣說定囉，謝謝，拜拜！")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("好的，謝謝。")));
    s.push(Step::Send(model_audio(200)));
    let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
    s.push(Step::Await("clientContent", 2));
    s.push(Step::Send(interrupted()));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(1_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.sent() >= n).await);
    let sent = tokio::time::Instant::now();
    let told = wait_until(|| fake.count(0, "clientContent") >= 2 || sent.elapsed() > Duration::from_millis(1_400)).await
        && fake.count(0, "clientContent") >= 2;
    let note = client_texts(&fake, 0).get(1).cloned().unwrap_or_default();
    let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(told && note.contains("check_proposal"), "{note}");
    assert!(bytes == GATE_OPENING_BYTES * 2 && !words.contains("好的，謝謝"), "{bytes} {words}");
}

/// The offer's question reaches the owner a moment after the call, as a push
/// notification does: the answer is `check_proposal`'s own and says what to
/// tell the other side. It was `ask_owner`'s bare "sent": on real calls the
/// model then said nothing for 40 s, or "it is registered".
#[tokio::test]
async fn replay_offer_first_a_question_delivered_later_says_what_to_tell_them() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "first-delivered";
    let (root, store) = reach_errand(id, false);
    let task = "幫我訂 2 盒綜合餅乾禮盒，明天下午 3 點自取。";
    crate::errands::replay_set_brief(&store, id, crate::errands::universal::prepare(None, task, task, "Wang", "", "王先生"));
    let mut sent = gate_errand_notifications(&store);
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Send(in_text("總共900塊喔，我先幫您登記下來囉，OK嗎？")));
    s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, cookie_offer())));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("還沒決定，請先不要登記，我正在問王先生。"));
    s.push(Step::Pause(1_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let early = fake.count(0, "toolResponse");
    allow.send(true).unwrap();
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let answer = tool_answer(&fake, 0);
    let played = wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES * 3).await;
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert_eq!(early, 0, "nothing is said of asking before the question is with them");
    assert_eq!(answer["name"], crate::errands::CHECK_PROPOSAL, "{answer}");
    assert_eq!(answer["response"]["sent"], true, "{answer}");
    let next = answer["response"]["next"].as_str().unwrap_or_default();
    assert!(next.contains("still has to be confirmed before it counts") && !next.contains("not to place"), "{answer}");
    assert!(played, "what it says then is heard");
}

/// Words held back and dropped when their function call came were never
/// heard: the answer says so, or the model, sure it has spoken, says nothing
/// more while the owner is asked (11 s of silence on a real call).
#[tokio::test]
async fn replay_offer_first_words_dropped_at_the_call_are_owned_up_to() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "first-unheard";
    let (root, store) = cookie_errand(id, false);
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Pause(100));
    s.push(Step::Send(in_text("總共900塊喔，請問這樣可以嗎？")));
    s.push(Step::Send(model_audio(100)));
    s.push(Step::Send(out_text("好的，我確認一下。")));
    s.push(Step::Send(tool_call("ask-1", crate::errands::ASK_OWNER, json!({"question": "對方表示總共900元，請問可以嗎？"}))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Pause(500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let answer = tool_answer(&fake, 0);
    let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(bytes == GATE_OPENING_BYTES * 2 && !words.contains("確認一下"), "{bytes} {words}");
    assert_eq!(answer["response"]["sent"], true, "{answer}");
    assert!(answer["response"]["unheard"].as_str().is_some_and(|t| t.contains("heard nothing")), "{answer}");
}

// ------------------------------------------------------------ the edges of a reply asked for again

/// The call so far: the opening, the shop's 900, handed over and with the
/// owner, and the AI's word that it is asking.
fn asked_about_900() -> Vec<Step> {
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Send(in_text("總共900塊喔，好嗎？")));
    s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, cookie_offer())));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("還沒決定，我正在問王先生。"));
    s.push(Step::Pause(300));
    s
}

/// The note that asks for the offer first, among the notes of the call.
fn asked_for_the_offer(fake: &Fake) -> usize {
    client_texts(fake, 0).iter().filter(|t| t.contains("did not hear what you just began")).count()
}

/// A reply asked for again is cut off with `interrupted` alone (they spoke
/// over it: no turnComplete comes for a cut turn). What the model says next
/// is the answer, not the rest of the dropped reply: it is heard.
#[tokio::test]
async fn replay_offer_edges_a_reply_cut_off_without_a_turn_end_does_not_swallow_the_next() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "edge-cut";
    let (root, store) = cookie_errand(id, false);
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Pause(100));
    s.push(Step::Send(in_text("總共900塊喔，我幫你記下來囉。")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("好。")));
    s.push(Step::Await("clientContent", 2));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(interrupted()));
    s.push(Step::Pause(400));
    s.extend(short_turn("還沒決定，請先不要登記。"));
    s.push(Step::Pause(1_500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let opening = GATE_OPENING_BYTES * 2;
    let heard = wait_until(|| call.downlink.load(Ordering::Relaxed) >= opening + GATE_OPENING_BYTES).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(heard && bytes == opening + GATE_OPENING_BYTES, "{bytes}");
    assert!(words.contains("請先不要登記") && !words.contains("好。"), "{words}");
}

/// The owner says yes while a reply is being asked for again (the shop named
/// another price as they tapped): the yes withdraws the asking, and the line
/// that confirms what they agreed to is heard, once.
#[tokio::test]
async fn replay_offer_edges_the_owners_yes_during_a_reask_is_heard_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "edge-yes";
    let (root, store) = cookie_errand(id, false);
    let (asked, wait_asked) = tokio::sync::oneshot::channel();
    let (agreed, wait_agreed) = tokio::sync::oneshot::channel();
    let mut s = asked_about_900();
    s.push(Step::Send(in_text("含袋子的話是950元喔，我直接登記950囉。")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("好的，")));
    s.push(Step::AwaitSignal(wait_asked));
    s.push(Step::Send(interrupted()));
    s.push(Step::AwaitSignal(wait_agreed));
    s.extend(short_turn("王先生同意900元的方案，袋子先不用。"));
    s.push(Step::Pause(1_500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let before = GATE_OPENING_BYTES * 3;
    let told = wait_until(|| asked_for_the_offer(&fake) == 1).await;
    let _ = asked.send(());
    let q = store.get(id).and_then(|e| e.questions.into_iter().next()).expect("the owner was asked");
    crate::errands::say(&store, id, &q.options[0], Some(&q.id)).unwrap();
    let yes = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("agreed to this exact offer"))).await;
    let _ = agreed.send(());
    let heard = wait_until(|| call.downlink.load(Ordering::Relaxed) >= before + GATE_OPENING_BYTES).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(told && yes, "asked again: {told}, the owner's yes reached the call: {yes}");
    assert!(heard && bytes == before + GATE_OPENING_BYTES, "heard once: {bytes}");
    assert!(words.contains("王先生同意900元") && !words.contains("好的，"), "{words}");
}

/// The owner said yes and the AI has confirmed. The shop reads out an order
/// number and asks for a phone number: no price, nothing to hand over, and
/// the reply goes out as it comes.
#[tokio::test]
async fn replay_offer_edges_an_order_number_after_the_owners_yes_is_no_new_price() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "edge-number";
    let (root, store) = cookie_errand(id, false);
    let (agreed, wait_agreed) = tokio::sync::oneshot::channel();
    let mut s = asked_about_900();
    s.push(Step::AwaitSignal(wait_agreed));
    s.extend(short_turn("王先生同意了，兩盒900元，麻煩您。"));
    s.push(Step::Pause(200));
    s.push(Step::Send(in_text("好的，訂單編號是5566，取貨時報電話0912345678就可以。")));
    let n = s.iter().filter(|x| matches!(x, Step::Send(_))).count() as u64;
    s.extend(short_turn("好的，謝謝您。"));
    s.push(Step::Pause(1_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    let q = store.get(id).and_then(|e| e.questions.into_iter().next()).expect("the owner was asked");
    crate::errands::say(&store, id, &q.options[0], Some(&q.id)).unwrap();
    assert!(wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("agreed to this exact offer"))).await);
    let _ = agreed.send(());
    assert!(wait_until(|| fake.sent() > n).await);
    let sent = tokio::time::Instant::now();
    let heard = wait_until(|| call.downlink.load(Ordering::Relaxed) > GATE_OPENING_BYTES * 4).await;
    let late = sent.elapsed();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (bytes, again) = (call.downlink.load(Ordering::Relaxed), asked_for_the_offer(&fake));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(heard && late < Duration::from_millis(250), "{late:?}");
    assert_eq!((again, bytes), (0, GATE_OPENING_BYTES * 5), "not asked again, and heard whole");
}

/// Their words come in two pieces and the price is in the second, after the
/// reply has begun: the reply stops there and the offer is asked for.
#[tokio::test]
async fn replay_offer_edges_a_price_in_words_that_come_late_stops_the_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "edge-late";
    let (root, store) = cookie_errand(id, false);
    let (asked, wait_asked) = tokio::sync::oneshot::channel();
    let mut s = asked_about_900();
    s.push(Step::Send(in_text("另外還要")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("好的，")));
    s.push(Step::Pause(150));
    s.push(Step::Send(in_text("加80元的提袋喔。")));
    s.push(Step::Pause(50));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("沒問題。")));
    s.push(Step::AwaitSignal(wait_asked));
    s.push(Step::Send(interrupted()));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(800));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let before = GATE_OPENING_BYTES * 3;
    // Alone in its process it takes six seconds to get there.
    let told = wait_until(|| asked_for_the_offer(&fake) == 1).await;
    let _ = asked.send(());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (bytes, words) = (call.downlink.load(Ordering::Relaxed), captions(&store, id));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(told, "the offer is asked for");
    assert!(bytes <= before + GATE_OPENING_BYTES / 2 && !words.contains("沒問題"), "{bytes} {words}");
}

/// delivery-zh-TW-02 and eleven more: the shop names its price and says goodbye in
/// one breath, the owner answers seconds later. They are asked to stay, the yes
/// reaches them, and the call does not close on it.
#[tokio::test]
async fn replay_an_offer_at_their_goodbye_waits_a_few_seconds_for_the_owners_yes() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (i, said) in [
        "總共是八百三十元，明天早上九點後幫您送達，再見！",
        "Fine, two boxes, that's 51 dollars. Goodbye.",
        "Perfetto, allora segno due scatole per un totale di 30 euro. Grazie mille, arrivederci.",
        "Dann zwei Kisten, das macht 24 Euro. Auf Wiederhören.",
        "Son dos cajas, 45 euros en total. Hasta luego, adiós.",
        "では二箱で4500円ですね。ありがとうございました、さようなら。",
    ].into_iter().enumerate() {
        reset_refused_flags();
        let id = format!("bye-yes-{i}");
        let (root, store) = cookie_errand(&id, false);
        store.set_question_hook(Arc::new(|_: &crate::errands::OwnerQuestion| true));
        let mut s = opened();
        s.extend(short_turn(COOKIES_OPENING));
        s.push(Step::Pause(100));
        s.push(Step::Send(in_text(said)));
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, cookie_offer())));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("One moment please, I am getting the answer right now."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, &id));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "{said}");
        let told = tool_answer(&fake, 0);
        // As long as the owner took on the real calls.
        tokio::time::sleep(Duration::from_millis(3_500)).await;
        let q = store.get(&id).map(|e| e.questions).unwrap_or_default().pop().expect("a question");
        assert!(q.answered_by.is_none(), "still with the owner: {said} {q:?}");
        let before = client_texts(&fake, 0).len();
        crate::errands::say(&store, &id, &q.options[0], Some(&q.id)).unwrap();
        let heard = wait_until(|| client_texts(&fake, 0)[before..].join("\n").contains("agreed to this exact offer")).await;
        // The goodbye clock would have closed it by now.
        tokio::time::sleep(Duration::from_millis(3_000)).await;
        let open = !call.task.is_finished();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(&id, &fake, &r, force);
        assert_eq!(told["response"]["decision"], "ask_owner", "{told}");
        assert!(told["response"]["they_are_leaving"].as_str().is_some_and(|t| t.contains("stay on the line")), "{told}");
        assert!(heard && open, "{said}: heard {heard} open {open}");
        assert!(store.get(&id).and_then(|e| e.brief).is_some_and(|b| b.commit_guard.owner_approved));
    }
}

/// The other side says goodbye while a question is with the owner: they are asked
/// to stay once, the line is kept [`crate::errands::LEAVING_HOLD`] and no longer,
/// and the question stays open for the owner after it.
#[tokio::test]
async fn replay_a_goodbye_while_the_owner_is_asked_keeps_the_line_a_few_seconds() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "bye-waiting";
    let (root, store) = reach_errand(id, true);
    let mut s = opened_then_ask("q1", "Two boxes for 55 dollars?");
    s.extend(short_turn("I am asking her right now."));
    s.push(Step::Pause(1_500));
    s.push(Step::Send(in_text("Alright then, thank you, goodbye!")));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let stay = |fake: &Fake| client_texts(fake, 0).iter().filter(|t| t.contains("stay on the line a few seconds")).count();
    assert!(wait_until(|| stay(&fake) == 1).await, "they are asked to stay: {:?}", client_texts(&fake, 0));
    let from = tokio::time::Instant::now();
    let ended = |store: &crate::errands::ErrandStore| store.get(id).unwrap().questions[0].answered_by.is_some();
    while !ended(&store) && from.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let held = from.elapsed();
    let q = store.get(id).unwrap().questions[0].clone();
    let times = stay(&fake);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(held >= Duration::from_secs(7) && held <= crate::errands::LEAVING_HOLD + Duration::from_secs(2), "{held:?}");
    assert_eq!(times, 1, "asked once");
    assert!(q.still_open && q.answered_by.as_deref() == Some("absent"), "{q:?}");
    assert_eq!(crate::errands::say(&store, id, "Yes", Some(&q.id)), Ok(()), "their answer still counts");
}

/// They said goodbye while the owner was asked, nobody answered in time, and they went on
/// after all with something new to ask. The page shows the new question, its answer reaches
/// the AI, and so does the answer the owner then gives to the old one.
#[tokio::test]
async fn replay_a_new_question_errands_ask_after_a_goodbye_that_was_none() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (i, (bye, back, first, second, answer, late, asking, thanks)) in [
        ("Alright then, thank you, goodbye!", "Wait, one more thing: which floor should we bring it to?", "Two boxes for 55 dollars?", "Which floor?", "The third floor", "Yes, two boxes", "One moment, I am asking her.", "Thank you for waiting, I have it now."),
        ("Bueno, gracias, adiós.", "Ah, otra cosa: ¿a qué piso lo llevamos?", "¿Dos cajas por 55 dólares?", "¿A qué piso?", "Al tercer piso", "Sí, dos cajas", "Un momento, le estoy preguntando.", "Gracias por esperar, ya lo tengo."),
        ("では、ありがとうございました、さようなら。", "あ、すみません、何階にお届けしますか？", "二箱で55ドルですか？", "何階ですか？", "三階です", "はい、二箱で", "少々お待ちください、確認しております。", "お待たせしました、確認が取れました。"),
    ].into_iter().enumerate() {
        reset_refused_flags();
        let id = format!("bye-new-{i}");
        let (root, store) = reach_errand(&id, true);
        let (closed, wait_closed) = tokio::sync::oneshot::channel();
        let (told, wait_told) = tokio::sync::oneshot::channel();
        let mut s = opened_then_ask("ask-1", first);
        s.extend(short_turn(asking));
        s.push(Step::Pause(1_500));
        s.push(Step::Send(in_text(bye)));
        s.push(Step::AwaitSignal(wait_closed));
        s.push(Step::Send(in_text(back)));
        s.push(Step::Send(ask_owner("ask-2", second)));
        s.push(Step::Await("toolResponse", 2));
        s.extend(short_turn(asking));
        s.push(Step::AwaitSignal(wait_told));
        s.extend(short_turn(thanks));
        s.push(Step::Pause(30_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, &id));
        let from = tokio::time::Instant::now();
        while !store.get(&id).unwrap().questions.first().is_some_and(|q| q.answered_by.is_some()) && from.elapsed() < Duration::from_secs(25) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = closed.send(());
        let asked = wait_until(|| store.get(&id).unwrap().questions.len() == 2).await;
        let shown = store.live_view(&id, 0).unwrap()["question"].clone();
        let open = crate::errands::open_question_id(&store, &id);
        let said = crate::errands::say(&store, &id, answer, open.as_deref());
        let heard = |words: &str| client_texts(&fake, 0).iter().any(|t| t.contains(words));
        let new = wait_until(|| heard(answer)).await;
        let _ = told.send(());
        let then = crate::errands::say(&store, &id, late, Some("q1"));
        let old = wait_until(|| heard(late)).await;
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report(&id, &fake, &r, force);
        assert!(asked, "{second}");
        assert_eq!((shown["id"].as_str(), open.as_deref()), (Some("q2"), Some("q2")), "{shown}");
        assert_eq!((said, then), (Ok(()), Ok(())), "{second}");
        assert!(new && old, "the AI heard the new answer: {new}, the old one: {old}: {:#?}", client_texts(&fake, 0));
    }
}
/// The shop names its price and says goodbye; the model hands the offer over, and
/// the owner does not answer. Nobody waits 40 s: the call hears within seconds
/// that there is no answer, says so and closes.
#[tokio::test]
async fn replay_offer_edges_an_offer_handed_over_at_their_goodbye_does_not_wait_for_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "edge-bye";
    let (root, store) = cookie_errand(id, false);
    let mut s = opened();
    s.extend(short_turn(COOKIES_OPENING));
    s.push(Step::Pause(100));
    s.push(Step::Send(in_text("兩盒900塊，那就這樣說定囉，謝謝，拜拜！")));
    s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, cookie_offer())));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("麻煩您稍等幾秒，我馬上確認。"));
    s.push(Step::Pause(12_000));
    s.extend(short_turn("還沒決定，請先不要登記，謝謝您。"));
    s.push(Step::Pause(20_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let answered = wait_until(|| fake.count(0, "toolResponse") == 1).await;
    let from = tokio::time::Instant::now();
    let answer = tool_answer(&fake, 0);
    let none = |fake: &Fake| client_texts(fake, 0).join("\n").contains("neither a yes nor a no");
    while !none(&fake) && from.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let held = from.elapsed();
    let (r, force) = call.end_within(Duration::from_secs(20)).await;
    let q = store.get(id).map(|e| e.questions).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    report(id, &fake, &r, force);
    assert!(answered && answer["response"]["they_are_leaving"].is_string(), "asked to stay: {answer}");
    assert!(held <= crate::errands::LEAVING_HOLD + Duration::from_secs(2), "{held:?}");
    assert!(force && reason(&r) == "goodbye", "the call closes itself");
    assert!(q.len() == 1 && q[0].still_open, "the owner may still answer: {q:?}");
}

/// The model hands the same offer over twice: the owner gets one question,
/// and their yes to it still counts.
#[tokio::test]
async fn replay_details_the_same_offer_twice_is_one_question() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "details-twice";
    let (root, store) = universal_errand(id, true, false);
    let mut s = opened();
    s.push(Step::Send(check_proposal("cp-1", 5500)));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(check_proposal("cp-2", 5500)));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::Pause(1500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "both are answered");
    let second = tool_answer(&fake, 1);
    let questions = store.get(id).map(|e| e.questions).unwrap_or_default();
    let q = questions.last().cloned().expect("a question");
    let before = client_texts(&fake, 0).len();
    crate::errands::say(&store, id, &q.options[0], Some(&q.id)).unwrap();
    assert!(wait_until(|| client_texts(&fake, 0).len() > before).await, "the yes reaches the call");
    let heard = client_texts(&fake, 0)[before..].join("\n");
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("details_twice", &fake, &r, force);
    assert_eq!(questions.len(), 1, "one card: {questions:?}");
    assert_eq!(second["response"]["decision"], "ask_owner", "{second}");
    assert!(heard.contains("agreed to this exact offer"), "{heard}");
}

/// The first price, fees not said: the owner is asked at once. The other
/// side pressing ("shall I place it then?") while they have not answered gets
/// the still-waiting note as before, and the offer handed over again with the
/// fees settled makes no second question and no yes.
#[tokio::test]
async fn replay_first_offer_they_press_while_the_owner_is_asked() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "first-press";
    let (root, store) = universal_errand(id, true, false);
    let offer = |cp: &str, fees: bool| {
        tool_call(
            cp,
            crate::errands::CHECK_PROPOSAL,
            json!({"action": "order", "total": 55, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": fees, "clarifying_with_callee": false}),
        )
    };
    let mut s = opened();
    s.push(Step::Send(offer("cp-1", false)));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("I need to check with her first.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("那就幫你下單囉？")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(offer("cp-2", true)));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::Pause(800));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    let asked = wait_until(|| fake.count(0, "toolResponse") == 1).await;
    let first = tool_answer(&fake, 0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    call.say(caller_turn(600));
    let again = wait_until(|| fake.count(0, "toolResponse") == 2).await;
    let second = tool_answer(&fake, 1);
    let notes = client_texts(&fake, 0).join("\n");
    let e = store.get(id).expect("the errand");
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("first_press", &fake, &r, force);
    assert!(asked && again);
    for answer in [&first, &second] {
        assert_eq!(answer["response"]["decision"], "ask_owner", "{answer}");
    }
    assert_eq!(e.questions.len(), 1, "one card: {:?}", e.questions);
    assert!(e.questions[0].text.contains("USD 55.00") && e.questions[0].answer.is_none(), "{:?}", e.questions);
    assert!(notes.contains("the answer has not come yet") && notes.contains("still has to be confirmed before it counts"), "{notes}");
    assert!(!notes.contains("agreed to this exact offer"), "{notes}");
    assert_eq!(e.brief.map(|b| b.commit_guard.state), Some(crate::errands::universal::CommitState::PendingCheck), "nothing agreed");
}

/// While the owner is asked, "I'm still waiting…" plays to its end: cut at
/// its first word it was heard as a yes.
#[tokio::test]
async fn replay_details_a_line_that_it_is_still_open_plays_whole() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = reach_errand("details-still", true);
    let mut s = opened_then_ask("q1", "Two boxes for 55 dollars?");
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(out_text("I'm asking him now.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Send(in_text("So can I write it down?")));
    s.push(Step::Send(model_audio(200)));
    s.push(Step::Send(out_text("I'm still waiting for his answer, ")));
    s.push(Step::Send(model_audio(1400)));
    s.push(Step::Send(out_text("so nothing is decided yet.")));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(1500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, "details-still"));
    let whole = wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES * 6).await;
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("details_still", &fake, &r, force);
    assert!(whole, "the whole line goes out");
}

/// The AI saying the same line over and over to someone who only waits: told
/// to say goodbye at the second, and the call ends at the next one.
#[tokio::test]
async fn replay_details_the_same_line_over_and_over_ends_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (theirs, line) in [
        (["No problem, I'll stay on the line.", "Take your time, I'll be right here.", "Still here when you're ready."], "I will pass this on and get back to you. Thank you."),
        (["沒關係，我在線上等您。", "您慢慢來，我都在。", "我還在喔。"], "我會把這個狀況轉達給他，再跟您聯絡。"),
    ] {
        reset_refused_flags();
        let (root, store) = reach_errand("details-round", false);
        let mut s = opened();
        for (i, said) in theirs.iter().enumerate() {
            s.push(Step::Send(in_text(said)));
            s.push(Step::Send(model_audio(300)));
            s.push(Step::Send(out_text(line)));
            s.push(Step::Send(turn_complete()));
            s.push(if i == 1 { Step::Await("clientContent", 2) } else { Step::Pause(200) });
        }
        s.push(Step::Pause(9000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, "details-round"));
        let noted = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("same thing twice"))).await;
        let (r, force) = if noted { call.end_within(Duration::from_secs(8)).await } else { call.hang_up().await };
        let _ = std::fs::remove_dir_all(&root);
        report("details_round", &fake, &r, force);
        assert!(noted, "{line}: told to say goodbye");
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{line}");
        assert!(force);
    }
}

/// L01 when the model drops its offer while the owner has the question (the
/// other side spoke over the wait): the note that it is still asking names
/// the offer alone, never the owner's limit or their question.
#[tokio::test]
async fn replay_universal_l01_still_asking_after_a_dropped_offer_leaks_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "u-l01-drop";
    let (root, store) = universal_errand(id, true, false);
    let mut s = opened();
    s.push(Step::Send(check_proposal("cp-1", 6000)));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(tool_cancel("cp-1")));
    s.push(Step::Pause(1500));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(errand_opts(&store, id));
    assert!(wait_until(|| still_asking_notes(&fake, 0) >= 1).await, "the still-asking note goes");
    let question = store.get(id).and_then(|e| e.questions.into_iter().next()).expect("the owner's question");
    let first = tool_answer(&fake, 0);
    let texts = client_texts(&fake, 0);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("universal_l01_drop", &fake, &r, force);
    assert_eq!(first["response"]["sent"], true, "the question is with the owner: {first}");
    assert!(question.text.contains("USD 50.00"), "the owner reads the limit: {}", question.text);
    let notes: Vec<&String> = texts.iter().filter(|t| t.contains(STILL_ASKING_MARK)).collect();
    assert!(notes.iter().any(|t| t.contains("order") && t.contains("USD 60.00")), "the offer is named: {notes:?}");
    for t in &texts {
        for private in ["USD 50", "5000", "總額最多", "Over your limit"] {
            assert!(!t.contains(private), "{private} reached the call: {t}");
        }
        assert!(!t.contains(&question.text), "never the owner's question: {t}");
    }
    for t in &notes {
        assert!(!t.contains("50") && !t.contains("limit"), "{t}");
    }
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

/// What a fresh session and a still-asking note carry of the owner's words
/// on a universal errand: never the limit; the older errand keeps them as said.
#[test]
fn universal_owner_notes_and_still_asking_carry_no_limit() {
    let b = gift_brief(false);
    let turns = vec![("user", "Hello".to_string())];
    let notes = vec!["Tell them 總額最多 50 美元 is fine".to_string(), "Pickup at six".to_string()];
    let with = with_owner_notes_for(turns.clone(), &notes, Some(&b));
    let all: String = with.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
    assert!(!b.leaks(&all) && all.contains("Pickup at six"), "{all}");
    let plain = with_owner_notes_for(turns, &notes, None);
    assert!(plain[0].1.contains("總額最多 50 美元"), "{:?}", plain);
    let asked = ["They offer: order · USD 60.00 · ×2. Over USD 50.00 (總額最多 50 美元)?"];
    let note = crate::errands::still_asking_context_for(false, crate::locale::Lang::En, &asked, Some(&b));
    assert!(!b.leaks(&note) && note.contains("USD 60.00"), "{note}");
    assert!(crate::errands::still_asking_context_for(false, crate::locale::Lang::En, &asked, None).contains("USD 50.00"), "the older errand: as asked");
}

/// Plan §10.4 P4, §10.7 #3 on a universal errand: no message asked for, a
/// closed-hours recording that takes one gets 0 bytes, and its hours stay in
/// the transcript for the result; one that asked for a message leaves it.
/// Several languages.
#[tokio::test]
async fn replay_universal_voicemail_only_when_allowed_and_the_hours_are_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (recording, hours, message) in [
        ("You've reached Luigi's. We're closed now, our hours are 11 am to 9 pm. Please leave a message after the tone.", "11 am to 9 pm", "Hi, this is about two gift boxes."),
        ("Pâtisserie Lune, nous sommes fermés. Nos horaires : de 9 h à 19 h. Laissez un message après le bip.", "de 9 h à 19 h", "Bonjour, c'est au sujet de deux coffrets."),
        ("Konditorei Mond, wir haben geschlossen. Öffnungszeiten 9 bis 18 Uhr. Bitte hinterlassen Sie eine Nachricht.", "9 bis 18 Uhr", "Guten Tag, es geht um zwei Geschenkboxen."),
        ("ただいま営業時間外です。営業時間は午前11時から午後9時までです。発信音の後にメッセージをどうぞ。", "午前11時から午後9時", "ギフトボックス二箱の件でお電話しました。"),
    ] {
        for allow in [false, true] {
            reset_refused_flags();
            let (root, store) = universal_errand("u-vm", false, allow);
            let fake = Fake::start(vec![vec![
                Step::Await("setup", 1), Step::Send(setup_complete()),
                Step::Send(in_text(recording)),
                Step::Pause(400),
                Step::Send(model_audio(2_000)), Step::Send(out_text(message)), Step::Send(turn_complete()),
                Step::Pause(8000),
            ]]).await;
            let transcript = Arc::new(StdMutex::new(String::new()));
            let call = Call::start(Opts { callback: true, server_vad: true, transcript: Some(transcript.clone()), ..errand_opts(&store, "u-vm") });
            let downlink = call.downlink.clone();
            let (r, force) = call.end_within(Duration::from_secs(15)).await;
            let _ = std::fs::remove_dir_all(&root);
            report("universal_vm", &fake, &r, force);
            let text = transcript.lock().unwrap().clone();
            assert!(text.contains(hours), "{recording}: the hours stay in the transcript: {text}");
            if allow {
                assert!(downlink.load(Ordering::Relaxed) > 0, "{recording}: the message asked for is left");
            } else {
                assert_eq!(downlink.load(Ordering::Relaxed), 0, "{recording}: nothing said into the recording");
                assert!(!text.contains(message), "{recording}: {text}");
                assert_eq!(r.as_ref().ok(), Some(&SessionEndReason::Goodbye), "{recording}");
                assert!(force, "{recording}");
            }
        }
    }
}

/// The universal errand's session declares check_proposal beside ask_owner,
/// and ask_owner is told it is for a decision or a detail only the owner has.
#[test]
fn universal_errand_tools_declare_check_proposal() {
    let mut setup = json!({"setup": {}});
    with_errand_tools(&mut setup, true, false);
    let fns = setup["setup"]["tools"][0]["functionDeclarations"].as_array().cloned().unwrap_or_default();
    let names: Vec<&str> = fns.iter().filter_map(|f| f["name"].as_str()).collect();
    assert_eq!(names, vec![crate::errands::ASK_OWNER, crate::errands::CHECK_PROPOSAL]);
    assert!(fns[0]["description"].as_str().is_some_and(|d| d.contains("only they know")), "{}", fns[0]);
    assert_eq!(fns[1]["behavior"], "BLOCKING");
}

// ------------------------------------------------------------ the phone's calendar

/// Up to the caller's yes: the opening, their turn, a time proposed and asked back.
fn asked_back(start: &str) -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("I'd like a haircut.")));
    s.push(Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut", "confirmed_by_caller": false }))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(400)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(heard_yes());
    s
}

/// What the caller answered, as the service heard it.
fn heard_yes() -> Step {
    Step::Send(json!({ "serverContent": { "inputTranscription": { "text": "Yes, please." } } }))
}

/// The caller answers once `ms` of the AI's voice in all have come.
async fn answer_after(call: &Call, ms: u64) {
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= (ms - 50) * 32).await, "{ms} ms of the AI's voice");
    call.say(caller_turn(600));
}

fn said_yes(start: &str) -> Step {
    Step::Send(tool_call("p2", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut", "confirmed_by_caller": true })))
}

async fn calendar_call(w: &crate::appointments::calendar_calls::World) -> (Call, Arc<crate::appointments::CallAppointments>) {
    let session = w.call("direct").await;
    let book = session.book.clone();
    let call = Call::start(Opts { persona: true, appointments: Some(session), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    (call, book)
}

/// With appointments off an answered call still knows what day it is (a caller's
/// "the day after tomorrow" was a day short); a call the phone dials has its
/// date in its own script.
#[tokio::test]
async fn replay_a_call_without_appointments_has_the_date() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let today = chrono::Local::now().format("today = %a %Y-%m-%d").to_string();
    let answered = sent_prompt(&setup_for(Opts { persona: true, ..Opts::default() }).await);
    assert!(answered.starts_with(SYS), "{answered}");
    assert_eq!(answered.matches("\n[Date] Now ").count(), 1, "{answered}");
    assert!(answered.contains(&today), "{answered}");
    let with = sent_prompt(&setup_for(Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() }).await);
    assert_eq!(with.matches("\n[Date] Now ").count(), 1, "{with}");
    let dialed = sent_prompt(&setup_for(Opts { persona: true, callback: true, ..Opts::default() }).await);
    assert!(!dialed.contains("[Date] Now "), "{dialed}");
}

/// Both functions are waited for, and the prompt says where the answers come from.
#[tokio::test]
async fn replay_calendar_functions_are_waited_for() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let w = crate::appointments::calendar_calls::world("rw").await;
    let setup = setup_for(Opts { persona: true, appointments: Some(w.call("hold").await), ..Opts::default() }).await;
    assert_eq!(
        declared(&setup),
        kinds(&["check_availability:BLOCKING", "propose_appointment:BLOCKING", "end_call:NON_BLOCKING"])
    );
    let prompt = sent_prompt(&setup);
    assert!(prompt.starts_with(SYS) && prompt.contains("unless an answer says \"booked\""), "{prompt}");
}

/// Booked: the model is to say so even if it spoke before calling, and the
/// record tells whether the caller got to hear it.
#[tokio::test]
async fn replay_calendar_booked_is_said_or_marked_unheard() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for told in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = asked_back(&start);
        s.push(Step::Send(model_audio(200)));
        s.push(said_yes(&start));
        s.push(Step::Await("toolResponse", 2));
        if told {
            s.push(Step::Send(model_audio(1_500)));
            s.push(Step::Send(turn_complete()));
        }
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        answer_after(&call, 800).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "both proposals are answered");
        if told {
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 2_400 * 32).await, "the reply plays");
        }
        let (r, force) = call.hang_up().await;
        report("calendar_booked", &fake, &r, force);
        let answers = fake.of(0, "toolResponse");
        let f = &answers[1]["toolResponse"]["functionResponses"][0];
        assert_eq!(f["response"]["status"], "booked", "{f}");
        assert!(f.get("scheduling").is_none(), "{f}");
        assert_eq!(w.cal.lock().unwrap().events.len(), 1);
        assert_eq!(book.outcome().unwrap().unheard, !told, "told={told}");
    }
}

/// "Yes" to the question before comes in while the AI already asks about the time,
/// and to that the caller only says a name: nothing is booked.
#[tokio::test]
async fn replay_calendar_late_words_are_no_yes_to_the_next_question() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    reset_refused_flags();
    let w = crate::appointments::calendar_calls::world("rw").await;
    let mut s = opened();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut", "confirmed_by_caller": false }))),
        Step::Await("toolResponse", 1),
        Step::Send(model_audio(400)),
        Step::Send(in_text("Yes.")),
        Step::Send(turn_complete()),
        Step::Await("realtimeInput.activityEnd", 2),
        Step::Send(in_text("My name is Alex.")),
        said_yes(&start),
        Step::Await("toolResponse", 2),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let (call, _book) = calendar_call(&w).await;
    answer_after(&call, 800).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
    let (r, force) = call.hang_up().await;
    report("calendar_late_words", &fake, &r, force);
    let f = answer_of(&fake, 1);
    assert_eq!(f["response"]["ask_first"], true, "{f}");
    assert!(w.cal.lock().unwrap().events.is_empty());
}

/// The caller speaks up before anything is written: nothing is.
#[tokio::test]
async fn replay_calendar_dropped_before_the_write_writes_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let start = crate::appointments::calendar_calls::on(2, 10);
    let w = crate::appointments::calendar_calls::world("rw").await;
    let (go, on_go) = tokio::sync::oneshot::channel();
    let (cut, on_cut) = tokio::sync::oneshot::channel();
    let (done, on_done) = tokio::sync::oneshot::channel();
    let mut s = asked_back(&start);
    s.extend([Step::AwaitSignal(on_go), said_yes(&start), Step::AwaitSignal(on_cut), Step::Send(tool_cancel("p2")), Step::Sync(done)]);
    let fake = Fake::start(vec![s]).await;
    let (call, book) = calendar_call(&w).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    answer_after(&call, 800).await;
    let looks = w.cal.lock().unwrap().asked("busy");
    w.cal.lock().unwrap().fail.insert("busy", "silent");
    go.send(()).unwrap();
    assert!(wait_until(|| w.cal.lock().unwrap().asked("busy") > looks).await, "the calendar is read again before writing");
    cut.send(()).unwrap();
    on_done.await.unwrap();
    let req = w.cal.lock().unwrap().seen.last().unwrap().clone();
    let body = w.cal.lock().unwrap().act("busy", &req).unwrap();
    assert!(w.phone.reply(&req, body).await);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (r, force) = call.hang_up().await;
    report("calendar_dropped_before", &fake, &r, force);
    assert_eq!(w.cal.lock().unwrap().asked("book"), 0);
    assert_eq!(fake.count(0, "toolResponse"), 1, "a dropped call gets no answer");
    // The time stays kept and reaches the owner, who is told that the caller
    // has no definite answer yet.
    book.seal_unconfirmed();
    let a = book.outcome().unwrap();
    assert!(a.time_unconfirmed && !a.hold_until.is_empty() && a.thinks_booked && a.start == start, "{a:?}");
}

/// It rings before midnight and is picked up after it: the prompt has the day it
/// rang, and the model is told the new one before the caller speaks, or in the
/// pause after an opening that is not over yet. Every answer has it too.
#[tokio::test]
async fn replay_calendar_picked_up_after_midnight_counts_from_the_new_day() {
    let _one = ONE_AT_A_TIME.lock().await;
    let old = chrono::Local::now().date_naive();
    let new = old + chrono::Duration::days(1);
    let midnight = new.and_hms_opt(0, 0, 0).unwrap().and_local_timezone(chrono::Local).earliest().unwrap().to_utc();
    let today = |d: chrono::NaiveDate| format!("today = {}", d.format("%a %Y-%m-%d"));
    for opening_over in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let session = w.call("hold").await;
        let clock = session.clock.clone();
        *clock.lock().unwrap() = Some(midnight - chrono::Duration::seconds(10));
        let (picked_up, on_pick_up) = tokio::sync::oneshot::channel();
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(model_audio(400))];
        if opening_over {
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::AwaitSignal(on_pick_up));
        if !opening_over {
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(tool_call("c1", crate::appointments::CHECK, json!({ "start": crate::appointments::calendar_calls::on(2, 10) }))));
        s.push(Step::Await("toolResponse", 1));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { persona: true, audio_open: false, appointments: Some(session), ..Opts::default() });
        assert!(wait_until(|| fake.count(0, "clientContent") == 1).await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        *clock.lock().unwrap() = Some(midnight + chrono::Duration::seconds(20));
        call.open_audio();
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "the held opening plays at pickup");
        picked_up.send(()).unwrap();
        assert!(wait_until(|| fake.count(0, "clientContent") == 2).await, "opening_over={opening_over}: told of the new day");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        let (r, force) = call.hang_up().await;
        report("calendar_after_midnight", &fake, &r, force);
        let prompt = sent_prompt(&fake.of(0, "setup")[0]);
        assert!(prompt.contains(&today(old)) && prompt.contains(" 23:59 ("), "{prompt}");
        let note = &fake.of(0, "clientContent")[1]["clientContent"];
        let text = note["turns"][0]["parts"][0]["text"].as_str().unwrap();
        assert!(note["turnComplete"] == false && text.contains(&today(new)) && !text.contains(&today(old)), "{note}");
        let kinds = fake.kinds(0);
        let told = kinds.iter().enumerate().filter(|(_, k)| *k == "clientContent").nth(1).unwrap().0;
        assert!(kinds.iter().position(|k| k == "realtimeInput.activityStart").is_none_or(|spoke| told < spoke), "{:?}", runs(&kinds));
        let answer = &fake.of(0, "toolResponse")[0]["toolResponse"]["functionResponses"][0]["response"];
        assert_eq!(answer["now"], new.format("%Y-%m-%dT00:00 (%A)").to_string(), "{answer}");
    }
}

/// The line dropped and this session goes on with the call: the AI is told what the part
/// it did not hear came to, once, and is asked for nothing by that. Before the opening
/// or, where that is known only later, in the pause after it: the caller has not spoken.
#[tokio::test]
async fn replay_calendar_line_back_tells_the_ai_what_was_agreed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for early in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let old = w.call("direct").await;
        crate::appointments::calendar_calls::agree(&old, &start).await;
        old.book.line_dropped();
        let session = w.call("direct").await;
        let book = session.book.clone();
        let mut s = opened();
        if early {
            book.go_on_from(&old.book);
            s[2] = Step::Await("clientContent", 2);
        }
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("Please cancel the one we just made.")),
            Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "withdraw": true, "confirmed_by_caller": true }))),
            Step::Await("toolResponse", 1),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { persona: true, appointments: Some(session), ..Opts::default() });
        if !early {
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(fake.count(0, "clientContent"), 1, "the opening only");
            book.go_on_from(&old.book);
        }
        assert!(wait_until(|| fake.count(0, "clientContent") == 2).await, "early={early}: the AI is told");
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "early={early}: the opening plays");
        tokio::time::sleep(Duration::from_millis(300)).await;
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        let (r, force) = call.hang_up().await;
        report("calendar_line_back", &fake, &r, force);
        let sent = fake.of(0, "clientContent");
        let text = |c: &Value| c["clientContent"]["turns"][0]["parts"][0]["text"].as_str().unwrap_or_default().to_string();
        let told: Vec<usize> = (0..sent.len()).filter(|i| text(&sent[*i]).contains("The line dropped")).collect();
        assert_eq!(told, vec![usize::from(!early)], "early={early}: once, before the caller speaks");
        let note = &sent[told[0]];
        assert_eq!(note["clientContent"]["turnComplete"], false, "{note}");
        assert!(text(note).contains(&start) && text(note).contains("booked"), "{note}");
        let answer = answer_of(&fake, 0);
        assert_eq!(answer["response"]["status"], "withdrawn", "{answer}");
        assert!(w.cal.lock().unwrap().events.is_empty());
    }
}

fn check_free(start: &str) -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Is that time free?")));
    s.push(Step::Send(tool_call("c1", crate::appointments::CHECK, json!({ "start": start }))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::Send(model_audio(400)));
    s
}

fn answer_of(fake: &Fake, n: usize) -> Value {
    fake.of(0, "toolResponse")[n]["toolResponse"]["functionResponses"][0].clone()
}

/// Told free, the AI asks, the caller answers: one call books it. The same call
/// before the caller has answered only keeps the time.
#[tokio::test]
async fn replay_calendar_books_in_one_call_only_after_the_callers_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for answered in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = check_free(&start);
        if answered {
            s.push(Step::Send(turn_complete()));
            s.push(Step::Await("realtimeInput.activityEnd", 2));
            s.push(heard_yes());
        }
        s.extend([said_yes(&start), Step::Await("toolResponse", 2), Step::Send(model_audio(400)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        if answered {
            answer_after(&call, 800).await;
        }
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_150 * 32).await);
        let (r, force) = call.hang_up().await;
        report("calendar_one_call", &fake, &r, force);
        let f = answer_of(&fake, 1);
        assert_eq!(f["response"]["status"], if answered { "booked" } else { "pending_owner_confirmation" }, "{f}");
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(answered));
        let a = book.outcome().unwrap();
        assert_eq!((a.hold_until.is_empty(), a.time_unconfirmed, a.thinks_booked), (answered, !answered, false), "{a:?}");
    }
}

/// A short "let me have a look" said in the turn that looks at the calendar is
/// fine and gets no note; the same words in a turn that calls nothing do.
#[tokio::test]
async fn replay_calendar_a_word_on_looking_gets_no_note_only_when_it_looks() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let notes = || sends_tried("no-wait").iter().filter(|l| *l == "gemini persona no-wait note send").count();
    for look in ["One moment, let me have a look.", "我幫你查一下", "確認いたします、少々お待ちください", "Un momento, por favor"] {
        assert!(crate::end_call::asks_to_wait(look), "{look}");
        reset_refused_flags();
        let before = notes();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(model_audio(200)),
            Step::Send(out_text(look)),
            Step::Send(tool_call("c1", crate::appointments::CHECK, json!({ "start": start }))),
            Step::Await("toolResponse", 1),
            Step::Send(model_audio(400)),
            Step::Send(out_text(" 10:00.")),
            Step::Send(turn_complete()),
            Step::Await("realtimeInput.activityEnd", 2),
            Step::Send(model_audio(200)),
            Step::Send(out_text(look)),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, _) = calendar_call(&w).await;
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 950 * 32).await, "{look}");
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert_eq!(notes(), before, "{look}: it did look");
        call.say(caller_turn(600));
        assert!(wait_until(|| notes() == before + 1).await, "{look}: it looked nothing up");
        let (r, force) = call.hang_up().await;
        report("calendar_word_on_looking", &fake, &r, force);
    }
}

/// "Yes, bye", and the line is gone before the AI can call anything: the time
/// it had just asked them about is kept, and nothing is written. Gone without
/// another word: nothing is.
#[tokio::test]
async fn replay_calendar_yes_and_bye_keeps_the_time() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for speaks in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = check_free(&start);
        s.push(Step::Send(turn_complete()));
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        if speaks {
            answer_after(&call, 800).await;
            assert!(wait_until(|| fake.count(0, "realtimeInput.activityStart") == 2).await, "they are heard");
        } else {
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 750 * 32).await);
        }
        let (r, force) = call.hang_up().await;
        report("calendar_yes_and_bye", &fake, &r, force);
        assert_eq!(fake.count(0, "toolResponse"), 1, "nothing was set on the call");
        book.keep_left_open("").await;
        assert_eq!(w.kept(), if speaks { vec![start.clone()] } else { vec![] }, "speaks={speaks}");
        assert_eq!(book.outcome().is_some_and(|a| a.hung_up && a.time_unconfirmed), speaks);
        assert_eq!(w.cal.lock().unwrap().asked("book"), 0);
    }
}

/// The caller has answered, the AI replies and calls nothing: it is told once,
/// in the pause, that nothing is booked. It still calls nothing: the owner
/// learns that the caller waits for a definite answer.
#[tokio::test]
async fn replay_calendar_left_open_is_told_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let notes = |fake: &Fake| fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains("is kept for the caller but not booked")).collect::<Vec<_>>();
    for listens in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let (told, on_told) = tokio::sync::oneshot::channel();
        let mut s = asked_back(&start);
        s.extend([Step::Send(model_audio(400)), Step::Send(turn_complete()), Step::AwaitSignal(on_told)]);
        if listens {
            s.extend([said_yes(&start), Step::Await("toolResponse", 2)]);
        }
        s.extend([Step::Send(model_audio(400)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        answer_after(&call, 800).await;
        assert!(wait_until(|| notes(&fake).len() == 1).await, "the AI is told");
        let note = notes(&fake).remove(0);
        assert_eq!(note["clientContent"]["turnComplete"], true, "it is to act on it now: {note}");
        assert!(cc_text(&note).contains(&start), "{note}");
        told.send(()).unwrap();
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_550 * 32).await);
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!(notes(&fake).len(), 1, "once");
        let (r, force) = call.hang_up().await;
        report("calendar_left_open", &fake, &r, force);
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(listens));
        let a = book.outcome().unwrap();
        assert_eq!((a.status == crate::appointments::BOOKED, a.thinks_booked), (listens, !listens), "{a:?}");
    }
}

/// Sent back for their yes, the AI says that it is noted: it is told to ask, once, before
/// the caller has to say anything. Not when it did ask.
#[tokio::test]
async fn replay_calendar_noted_instead_of_asked_is_told_to_ask() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let notes = |fake: &Fake| fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains("without asking the caller for it")).count();
    for (said, told) in [("I've noted that and passed it on. Anything else?", 1), ("Is that day at ten in the morning right?", 0)] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = asked_back(&start);
        s.extend([said_yes(&start), Step::Await("toolResponse", 2), Step::Send(out_text(said)), Step::Send(model_audio(400)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        // Written down as on any call: their yes is to nothing the AI asked.
        let call = Call::start(Opts { persona: true, appointments: Some(w.call("direct").await), transcript: Some(Arc::default()), ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        call.say(caller_turn(600));
        answer_after(&call, 800).await;
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_150 * 32).await);
        tokio::time::sleep(Duration::from_millis(3_000)).await;
        let answer = answer_of(&fake, 1);
        assert!(answer.to_string().contains("ask_first"), "{answer}");
        assert_eq!(notes(&fake), told, "{said}");
        let (r, force) = call.hang_up().await;
        report("calendar_noted", &fake, &r, force);
    }
}

/// end_call with a time left open: put off once, and the next one ends the
/// call, whether or not the model saw to the booking.
#[tokio::test]
async fn replay_calendar_end_call_is_put_off_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let end = |id: &str| Step::Send(tool_call(id, crate::end_call::NAME, json!({ "reason": "matter_done" })));
    for listens in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let mut s = asked_back(&start);
        s.extend([Step::Send(model_audio(200)), end("e1"), Step::Await("toolResponse", 2)]);
        if listens {
            s.extend([said_yes(&start), Step::Await("toolResponse", 3)]);
        }
        s.extend([Step::Send(model_audio(200)), end("e2"), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        // Past the first seconds, in which no end_call counts.
        tokio::time::sleep(crate::end_call::MIN_TALK).await;
        answer_after(&call, 800).await;
        let (r, force) = call.end_within(Duration::from_secs(25)).await;
        report("calendar_end_call", &fake, &r, force);
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "listens={listens}: the line closes");
        assert!(force);
        let first = answer_of(&fake, 1);
        assert_eq!((first["response"]["status"].as_str(), first["response"]["reason"].as_str()), (Some("not_ended"), Some("booking_not_finished")), "{first}");
        let last = answer_of(&fake, if listens { 3 } else { 2 });
        assert_eq!(last["response"]["status"], "ending", "{last}");
        let a = book.outcome().unwrap();
        assert_eq!((a.status == crate::appointments::BOOKED, a.thinks_booked), (listens, !listens), "{a:?}");
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(listens));
    }
}

/// The owner wants to know things, and the caller says goodbye instead: booked,
/// the first end_call ends the call, and no note comes of what was not answered.
#[tokio::test]
async fn replay_calendar_end_call_never_waits_for_what_was_asked() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let start = crate::appointments::calendar_calls::on(2, 10);
    let w = crate::appointments::calendar_calls::world("rw").await;
    let mut rt = crate::appointments::calendar_calls::settings("direct");
    rt.appointment_ask = vec!["name".into(), "phone".into(), "people".into()];
    let mut s = asked_back(&start);
    s.extend([said_yes(&start), Step::Await("toolResponse", 2), Step::Send(model_audio(400)), Step::Send(turn_complete())]);
    s.push(Step::Await("realtimeInput.activityEnd", 3));
    s.extend([Step::Send(model_audio(200)), Step::Send(tool_call("e1", crate::end_call::NAME, json!({ "reason": "matter_done" }))), Step::Send(turn_complete())]);
    let fake = Fake::start(vec![s]).await;
    let session = w.call_with(&rt, "0912000001").await;
    let book = session.book.clone();
    let call = Call::start(Opts { persona: true, appointments: Some(session), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    tokio::time::sleep(crate::end_call::MIN_TALK).await;
    answer_after(&call, 800).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
    answer_after(&call, 1_200).await;
    let (r, force) = call.end_within(Duration::from_secs(25)).await;
    report("calendar_asked_and_bye", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert_eq!(answer_of(&fake, 0)["response"]["ask_next"].as_array().map(Vec::len), Some(1));
    let booked = answer_of(&fake, 1);
    assert_eq!((booked["response"]["status"].as_str(), booked["response"]["ask_next"].as_array().map(Vec::len)), (Some("booked"), Some(2)), "{booked}");
    assert_eq!(answer_of(&fake, 2)["response"]["status"], "ending");
    assert!(fake.of(0, "clientContent").iter().all(|v| !cc_text(v).contains("is kept for the caller but not booked")));
    let a = book.outcome().unwrap();
    assert!(a.status == crate::appointments::BOOKED && a.details.is_empty(), "{a:?}");
}

/// The caller speaks up right after the write: it stands, and the AI is told in
/// the next pause so it can say so.
#[tokio::test]
async fn replay_calendar_dropped_after_the_write_is_told_in_a_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let note = |fake: &Fake| fake.of(0, "clientContent").into_iter().find(|v| cc_text(v).contains("its answer did not reach you"));
    for told in [true, false] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let (go, on_go) = tokio::sync::oneshot::channel();
        let (cut, on_cut) = tokio::sync::oneshot::channel();
        let (done, on_done) = tokio::sync::oneshot::channel();
        let (say, on_say) = tokio::sync::oneshot::channel();
        let mut s = asked_back(&start);
        s.extend([
            Step::AwaitSignal(on_go),
            said_yes(&start),
            Step::AwaitSignal(on_cut),
            Step::Send(tool_cancel("p2")),
            Step::Sync(done),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
            Step::AwaitSignal(on_say),
            Step::Send(model_audio(1_500)),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        answer_after(&call, 800).await;
        hold_tools();
        go.send(()).unwrap();
        assert!(wait_until(|| w.cal.lock().unwrap().events.len() == 1).await, "written");
        cut.send(()).unwrap();
        on_done.await.unwrap();
        release_tools();
        assert!(wait_until(|| note(&fake).is_some()).await, "the AI is told");
        let said = note(&fake).unwrap();
        assert_eq!(said["clientContent"]["turnComplete"], true, "it is to say so now: {said}");
        assert!(cc_text(&said).contains(&start) && cc_text(&said).contains("It is booked"), "{said}");
        if told {
            let before = call.downlink.load(Ordering::Relaxed);
            say.send(()).unwrap();
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= before + 1_400 * 32).await);
        }
        let (r, force) = call.hang_up().await;
        report("calendar_dropped_after", &fake, &r, force);
        let written = { let cal = w.cal.lock().unwrap(); (cal.asked("book"), cal.events.len()) };
        assert_eq!(written, (1, 1), "kept, and not written twice");
        assert_eq!(fake.count(0, "toolResponse"), 1);
        assert_eq!(book.outcome().unwrap().unheard, !told, "told={told}");
    }
}

// ------------------------------------------------------------ an appointment from before the call

/// A caller who has a booking at `start` rings again, the switch on.
async fn rings_again(start: &str) -> crate::appointments::calendar_calls::World {
    reset_refused_flags();
    let w = crate::appointments::calendar_calls::world("rw").await;
    w.had("direct", start, "Alex").await;
    w
}

async fn change_call(w: &crate::appointments::calendar_calls::World) -> (Call, Arc<crate::appointments::CallAppointments>) {
    let session = w.call_again("direct").await;
    let book = session.book.clone();
    let call = Call::start(Opts { persona: true, appointments: Some(session), transcript: Some(Arc::default()), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    (call, book)
}

fn cancel_call(id: &str, yes: bool) -> Step {
    Step::Send(tool_call(id, crate::appointments::MANAGE, json!({ "action": "cancel", "date": &crate::appointments::calendar_calls::on(2, 10)[..10], "time": "10:00", "name": "Alex", "confirmed_by_caller": yes })))
}

/// The day of `start` as the AI says it.
fn said_day(start: &str) -> String {
    format!("the {}th", start[8..10].trim_start_matches('0'))
}

/// The AI asks whether to cancel the one two days off, in so many words.
fn asks_to_cancel() -> Step {
    let day = said_day(&crate::appointments::calendar_calls::on(2, 10));
    Step::Send(out_text(&format!("Would you like to cancel the one on {day} at 10:00 a.m.?")))
}

/// Up to the caller's yes: they want it cancelled and are asked back.
fn asked_to_cancel() -> Vec<Step> {
    let mut s = opened();
    s.extend([
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("I need to cancel my appointment.")),
        cancel_call("m1", false),
        Step::Await("toolResponse", 1),
        Step::Send(model_audio(400)),
        asks_to_cancel(),
        Step::Send(turn_complete()),
        Step::Await("realtimeInput.activityEnd", 2),
        heard_yes(),
    ]);
    s
}

/// Declared only with the switch on; without it the setup is word for word the
/// same. A time booked on an earlier call is listed for the AI to answer about, not
/// to bring up; nothing else of it is.
#[tokio::test]
async fn replay_change_function_is_declared_with_the_switch() {
    let _one = ONE_AT_A_TIME.lock().await;
    // Not the day after tomorrow: the prompt gives that date in any case.
    let start = crate::appointments::calendar_calls::on(3, 10);
    let w = rings_again(&start).await;
    let setup = |s| setup_for(Opts { persona: true, appointments: Some(s), ..Opts::default() });
    let on = setup(w.call_again("direct").await).await;
    assert_eq!(
        declared(&on),
        kinds(&["check_availability:BLOCKING", "propose_appointment:BLOCKING", "manage_booking:BLOCKING", "end_call:NON_BLOCKING"])
    );
    let without_booked = |prompt: &str| {
        let (from, end) = (prompt.find("\n[Booked on earlier calls]").expect("listed"), "Asking about it is no new appointment.");
        let to = from + prompt[from..].find(end).unwrap() + end.len();
        assert!(prompt[from..to].contains("do not bring these up yourself") && prompt[from..to].contains(&start[..10]), "{prompt}");
        format!("{}{}", &prompt[..from], &prompt[to..])
    };
    let prompt = sent_prompt(&on);
    let rest = without_booked(&prompt);
    assert!(prompt.contains("never mention one yourself") && !rest.contains(&start[..10]) && !prompt.contains("Alex"), "{prompt}");
    let off = setup(w.call("direct").await).await;
    let nobodys = crate::appointments::calendar_calls::world("rw").await;
    let without = setup(nobodys.call_again("direct").await).await;
    assert_eq!((without_booked(&sent_prompt(&off)), declared(&off)), (sent_prompt(&without), declared(&without)));
    assert!(!off.to_string().contains("manage_booking"));
}

/// The AI asked by itself and they said yes: off at the first call for it, and off
/// after the call when they were gone before there was one.
#[tokio::test]
async fn replay_change_a_yes_before_the_first_call_cancels() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let day = crate::appointments::calendar_calls::on(2, 10)[8..10].trim_start_matches('0').to_string();
    for called in [true, false] {
        let w = rings_again(&start).await;
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("I need to cancel my appointment.")),
            Step::Send(model_audio(400)),
            Step::Send(out_text(&format!("Just to confirm, you would like to cancel the one on the {day}th at 10:00 a.m., right?"))),
            Step::Send(turn_complete()),
            Step::Await("realtimeInput.activityEnd", 2),
            Step::Send(in_text("Yes, just cancel it. Bye.")),
        ]);
        if called {
            s.extend([cancel_call("m1", true), Step::Await("toolResponse", 1)]);
        }
        let fake = Fake::start(vec![s]).await;
        let (call, book) = change_call(&w).await;
        assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await);
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 700 * 32).await);
        answer_after(&call, 800).await;
        if called {
            assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
            assert_eq!(answer_of(&fake, 0)["response"]["status"], "cancelled");
        } else {
            assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 2).await);
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let (r, force) = call.hang_up().await;
        report("change_yes_before_the_call", &fake, &r, force);
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(!called));
        book.finish_agreed().await;
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(!called), "not before the call is judged");
        book.finish_changes(false).await;
        assert!(w.cal.lock().unwrap().events.is_empty(), "called={called}");
    }
}

/// Asked once, yes, off; the owner learns whether the caller got to hear it.
#[tokio::test]
async fn replay_change_cancels_after_the_callers_yes() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for told in [true, false] {
        let w = rings_again(&start).await;
        let mut s = asked_to_cancel();
        s.extend([cancel_call("m2", true), Step::Await("toolResponse", 2)]);
        if told {
            s.extend([Step::Send(model_audio(1_500)), Step::Send(turn_complete())]);
        }
        let fake = Fake::start(vec![s]).await;
        let (call, book) = change_call(&w).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        assert_eq!(w.cal.lock().unwrap().events.len(), 1, "not before they have answered");
        answer_after(&call, 800).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
        if told {
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 2_200 * 32).await, "the reply plays");
        }
        let (r, force) = call.hang_up().await;
        report("change_cancels", &fake, &r, force);
        assert_eq!(answer_of(&fake, 0)["response"]["status"], "confirm_first");
        let f = answer_of(&fake, 1);
        assert_eq!((f["response"]["status"].as_str(), f.get("scheduling")), (Some("cancelled"), None), "{f}");
        assert!(w.cal.lock().unwrap().events.is_empty());
        let out = w.prior_outcome(&book).await;
        let todo = out.todo.unwrap_or_default();
        let done = crate::appointments::done_nothing_to_do(crate::locale::notify_lang());
        if told {
            assert!(todo.contains(&done) && !todo.contains("沒有執行"), "told: {todo}");
        } else {
            assert!(todo.contains("對方取消了預約") && !todo.contains(&done), "unheard: {todo}");
        }
        assert!(book.outcome().is_none());
    }
}

/// The AI asked by itself before it called: the first call does it.
#[tokio::test]
async fn replay_change_counts_a_yes_to_the_ais_own_question() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for asked in [true, false] {
        let w = rings_again(&start).await;
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(json!({ "serverContent": { "inputTranscription": { "text": "I'd like to cancel my appointment, it's Alex." } } })),
        ]);
        if asked {
            s.extend([Step::Send(model_audio(400)), asks_to_cancel(), Step::Send(turn_complete()), Step::Await("realtimeInput.activityEnd", 2), heard_yes()]);
        }
        s.extend([cancel_call("m1", true), Step::Await("toolResponse", 1), Step::Send(model_audio(400)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let (call, _book) = change_call(&w).await;
        if asked {
            answer_after(&call, 800).await;
        }
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
        let (r, force) = call.hang_up().await;
        report("change_own_question", &fake, &r, force);
        let f = answer_of(&fake, 0);
        assert_eq!(f["response"]["status"], if asked { "cancelled" } else { "confirm_first" }, "{f}");
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(!asked));
    }
}

/// "I'd like to move my appointment", and the model looks the new time up and
/// sets it like any other: it is moved, and there is one booking. Without a word
/// of the one they have, the model says that it is one more.
#[tokio::test]
async fn replay_change_a_new_time_set_like_any_other_moves_it() {
    use crate::appointments::calendar_calls::on;
    let _one = ONE_AT_A_TIME.lock().await;
    let (old, new) = (on(2, 10), on(4, 13));
    for (said, moves) in [("I'd like to move my appointment to one o'clock.", true), ("Is one o'clock open?", false)] {
        let w = rings_again(&old).await;
        let mut s = opened();
        let said_new = Step::Send(tool_call("p2", crate::appointments::PROPOSE, json!({ "start": new, "title": "Haircut", "confirmed_by_caller": true, "moves_earlier": false })));
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(json!({ "serverContent": { "inputTranscription": { "text": said } } })),
            Step::Send(tool_call("c1", crate::appointments::CHECK, json!({ "start": new }))),
            Step::Await("toolResponse", 1),
            Step::Send(model_audio(400)),
            Step::Send(out_text(&format!("So your appointment is on {} at 1:00 p.m., right?", said_day(&new)))),
            Step::Send(turn_complete()),
            Step::Await("realtimeInput.activityEnd", 2),
            heard_yes(),
            if moves { said_yes(&new) } else { said_new },
            Step::Await("toolResponse", 2),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = change_call(&w).await;
        answer_after(&call, 800).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await);
        let (r, force) = call.hang_up().await;
        report("change_set_like_any_other", &fake, &r, force);
        let f = answer_of(&fake, 1);
        assert_eq!(f["response"]["status"], if moves { "moved" } else { "booked" }, "{f}");
        assert_eq!(w.cal.lock().unwrap().events.len(), if moves { 1 } else { 2 }, "{said}");
        assert_eq!(book.outcome().is_none(), moves, "a move is no appointment of the call");
    }
}

/// The caller has answered before the turnComplete of the question is here, as on a
/// slow line: the AI is told all the same.
#[tokio::test]
async fn replay_change_an_answer_before_the_turn_is_complete_is_told_too() {
    let _one = ONE_AT_A_TIME.lock().await;
    let w = rings_again(&crate::appointments::calendar_calls::on(2, 10)).await;
    let mut s = asked_to_cancel();
    // The question's turnComplete, after their answer.
    let question = s.iter().rposition(|step| matches!(step, Step::Send(v) if v.pointer("/serverContent/turnComplete").is_some())).unwrap();
    let complete = s.remove(question);
    s.extend([complete, Step::Send(model_audio(400)), Step::Send(turn_complete()), Step::Pause(30_000)]);
    let fake = Fake::start(vec![s]).await;
    let (call, _book) = change_call(&w).await;
    answer_after(&call, 800).await;
    let told = || fake.of(0, "clientContent").into_iter().any(|v| cc_text(&v).contains("is not cancelled, whatever has been said"));
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while !told() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let was_told = told();
    call.hang_up().await;
    assert!(was_told, "the AI is told");
}

/// They said yes, the AI says it is cancelled and calls nothing: told once in
/// the pause. Still nothing: it stands and the owner sees which one it is.
#[tokio::test]
async fn replay_change_left_open_is_told_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let notes = |fake: &Fake| fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains("is not cancelled, whatever has been said")).count();
    for listens in [true, false] {
        let w = rings_again(&start).await;
        let (told, on_told) = tokio::sync::oneshot::channel();
        let mut s = asked_to_cancel();
        s.extend([Step::Send(model_audio(400)), Step::Send(turn_complete()), Step::AwaitSignal(on_told)]);
        if listens {
            s.extend([cancel_call("m2", true), Step::Await("toolResponse", 2)]);
        }
        s.extend([Step::Send(model_audio(400)), Step::Send(turn_complete())]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = change_call(&w).await;
        answer_after(&call, 800).await;
        assert!(wait_until(|| notes(&fake) == 1).await, "the AI is told");
        told.send(()).unwrap();
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_550 * 32).await);
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!(notes(&fake), 1, "once");
        let (r, force) = call.hang_up().await;
        report("change_left_open", &fake, &r, force);
        assert_eq!(w.cal.lock().unwrap().events.len(), usize::from(!listens));
        let todo = w.prior_outcome(&book).await.todo.unwrap_or_default();
        assert_eq!(todo.contains("對方要求取消，但沒有執行"), !listens, "{todo}");
    }
}

/// Asking to move a booking, then looking up another time whose answer does not
/// itself ask the caller, must not let the AI hang up. A goodbye still does.
#[tokio::test]
async fn replay_change_a_lookup_in_between_does_not_let_end_call() {
    use crate::appointments::calendar_calls::on;
    let _one = ONE_AT_A_TIME.lock().await;
    let end = |id: &str| Step::Send(tool_call(id, crate::end_call::NAME, json!({ "reason": "matter_done" })));
    for bye in [false, true] {
        let (old, other) = (on(2, 10), on(5, 11));
        let w = rings_again(&old).await;
        let (go, on_go) = tokio::sync::oneshot::channel();
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("Could you change the time of my appointment?")),
            Step::Send(model_audio(200)),
            Step::Send(tool_call("m1", crate::appointments::MANAGE, json!({
                "action": "reschedule", "date": &old[..10], "new_start": on(4, 13), "confirmed_by_caller": false
            }))),
            Step::Await("toolResponse", 1),
            Step::AwaitSignal(on_go),
            Step::Send(tool_call("c1", crate::appointments::CHECK, json!({ "start": other }))),
            Step::Await("toolResponse", 2),
        ]);
        let mut bye_done = None;
        if bye {
            let (synced, on_synced) = tokio::sync::oneshot::channel();
            s.extend([Step::Send(in_text("Thanks, bye bye.")), Step::Sync(synced)]);
            bye_done = Some(on_synced);
        }
        s.extend([end("e1"), Step::Await("toolResponse", 3)]);
        if !bye {
            s.extend([end("e2"), Step::Await("toolResponse", 4)]);
        }
        s.push(Step::Send(turn_complete()));
        let fake = Fake::start(vec![s]).await;
        let (call, _book) = change_call(&w).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "bye={bye}");
        let asked = &answer_of(&fake, 0)["response"];
        assert!(asked["ask_first"] == true || asked["status"] == "confirm_first", "the move asks them back: {asked}");
        // The lookup must not itself ask, or the old bug would not show.
        w.cal.lock().unwrap().fail.insert("busy", "provider_error");
        tokio::time::sleep(crate::end_call::MIN_TALK).await;
        go.send(()).unwrap();
        if let Some(done) = bye_done {
            let _ = done.await;
        }
        assert!(wait_until(|| fake.count(0, "toolResponse") >= if bye { 3 } else { 4 }).await, "bye={bye}");
        let looked = &answer_of(&fake, 1)["response"];
        assert_ne!(looked["free"], true, "the lookup does not ask: {looked}");
        assert!(looked.get("ask_first").is_none() || looked["ask_first"] == false, "{looked}");
        assert!(looked["alternatives"].as_array().map(|a| a.is_empty()).unwrap_or(true), "{looked}");
        assert!(looked["openings"].as_array().map(|a| a.is_empty()).unwrap_or(true), "{looked}");
        if bye {
            let (r, force) = call.end_within(Duration::from_secs(25)).await;
            report("change_lookup_between_bye", &fake, &r, force);
            assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "bye={bye}");
            assert_eq!(answer_of(&fake, 2)["response"]["status"], "ending");
        } else {
            for n in [2, 3] {
                let v = answer_of(&fake, n);
                assert_eq!(
                    (v["response"]["status"].as_str(), v["response"]["reason"].as_str()),
                    (Some("not_ended"), Some("caller_not_asked")),
                    "{v}"
                );
            }
            call.hang_up().await;
        }
    }
}

/// end_call with the change still open is put off once.
#[tokio::test]
async fn replay_change_end_call_is_put_off_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let end = |id: &str| Step::Send(tool_call(id, crate::end_call::NAME, json!({ "reason": "matter_done" })));
    let w = rings_again(&start).await;
    let mut s = asked_to_cancel();
    s.extend([
        Step::Send(model_audio(200)),
        end("e1"),
        Step::Await("toolResponse", 2),
        cancel_call("m2", true),
        Step::Await("toolResponse", 3),
        Step::Send(model_audio(200)),
        end("e2"),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let (call, _book) = change_call(&w).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    tokio::time::sleep(crate::end_call::MIN_TALK).await;
    answer_after(&call, 800).await;
    let (r, force) = call.end_within(Duration::from_secs(25)).await;
    report("change_end_call", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    let first = answer_of(&fake, 1);
    assert_eq!(first["response"]["reason"], "change_not_finished", "{first}");
    assert_eq!(answer_of(&fake, 2)["response"]["status"], "cancelled");
    assert_eq!(answer_of(&fake, 3)["response"]["status"], "ending");
    assert!(w.cal.lock().unwrap().events.is_empty());
}

/// live_move_ja: half a second after it was told to ask the caller back the model wanted
/// to end the call, having only said that it would see to it. Not before the caller has
/// been asked and has answered: then the call ends like any other. For a new time, a move
/// and a cancellation.
#[tokio::test]
async fn replay_change_end_call_waits_for_the_question_and_its_answer() {
    use crate::appointments::calendar_calls::on;
    let _one = ONE_AT_A_TIME.lock().await;
    let end = |id: &str| Step::Send(tool_call(id, crate::end_call::NAME, json!({ "reason": "other" })));
    for what in ["new", "move", "cancel"] {
        let (old, new) = (on(2, 10), on(4, 13));
        let w = rings_again(&old).await;
        let first = |yes: bool| match what {
            "new" => tool_call("m1", crate::appointments::PROPOSE, json!({ "start": new, "title": "Haircut", "confirmed_by_caller": yes, "moves_earlier": false })),
            "move" => tool_call("m1", crate::appointments::MANAGE, json!({ "action": "reschedule", "date": &old[..10], "new_start": new, "confirmed_by_caller": yes })),
            _ => tool_call("m1", crate::appointments::MANAGE, json!({ "action": "cancel", "date": &old[..10], "confirmed_by_caller": yes })),
        };
        let (wish, question) = match what {
            "new" => ("I would like one more appointment.", format!("So that is one more on {} at 1:00 p.m., right?", said_day(&new))),
            "move" => ("Could you change the time of my appointment?", format!("Shall I move your appointment to {} at 1:00 p.m.?", said_day(&new))),
            _ => ("I need to cancel my appointment.", format!("Would you like to cancel the one on {} at 10:00 a.m.?", said_day(&old))),
        };
        let (go, on_go) = tokio::sync::oneshot::channel();
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text(wish)),
            // It says it will see to it, and calls.
            Step::Send(model_audio(400)),
            Step::Send(out_text("Okay, let me see to that for you.")),
            Step::Send(first(false)),
            Step::Await("toolResponse", 1),
            Step::AwaitSignal(on_go),
            end("e1"),
            Step::Await("toolResponse", 2),
            Step::Send(model_audio(400)),
            Step::Send(out_text(&question)),
            end("e2"),
            Step::Send(turn_complete()),
            Step::Await("realtimeInput.activityEnd", 2),
            heard_yes(),
            Step::Send(first(true)),
            Step::Await("toolResponse", 4),
            Step::Send(model_audio(200)),
            Step::Send(out_text("Done.")),
            end("e3"),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, _book) = change_call(&w).await;
        assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await, "{what}");
        let asked = answer_of(&fake, 0);
        // Past the first seconds, in which no end_call counts.
        tokio::time::sleep(crate::end_call::MIN_TALK).await;
        go.send(()).unwrap();
        assert!(wait_until(|| fake.count(0, "toolResponse") == 3).await, "{what}");
        answer_after(&call, 1_200).await;
        let (r, force) = call.end_within(Duration::from_secs(25)).await;
        report("change_end_call_asks_first", &fake, &r, force);
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{what}");
        let (unasked, unanswered) = (answer_of(&fake, 1), answer_of(&fake, 2));
        for v in [&unasked, &unanswered] {
            assert_eq!((v["response"]["status"].as_str(), v["response"]["reason"].as_str()), (Some("not_ended"), Some("caller_not_asked")), "{what}: {v}");
        }
        // The question goes to the model again; once it is put, the model only waits.
        assert!(unasked["response"]["next"].as_str().unwrap().contains(asked["response"]["tell_caller"].as_str().unwrap()), "{what}: {unasked}");
        assert_eq!((unasked["scheduling"].as_str(), unanswered["scheduling"].as_str()), (Some("WHEN_IDLE"), Some("SILENT")), "{what}");
        let done = answer_of(&fake, 3);
        assert_eq!(done["response"]["status"], match what { "new" => "booked", "move" => "moved", _ => "cancelled" }, "{done}");
        assert_eq!(answer_of(&fake, 4)["response"]["status"], "ending", "{what}");
        assert_eq!(w.cal.lock().unwrap().events.len(), match what { "new" => 2, "move" => 1, _ => 0 }, "{what}");
    }
}

/// Who has said goodbye is let go though something is still to be asked, and a line that
/// stays quiet is closed in time.
#[tokio::test]
async fn replay_change_end_call_still_ends_with_a_goodbye_or_a_silent_line() {
    use crate::appointments::calendar_calls::on;
    let _one = ONE_AT_A_TIME.lock().await;
    let end = |id: &str| Step::Send(tool_call(id, crate::end_call::NAME, json!({ "reason": "caller_finishing" })));
    for bye in [true, false] {
        let w = rings_again(&on(2, 10)).await;
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text(if bye { "Please cancel my appointment. Thanks, bye bye." } else { "Please cancel my appointment." })),
            cancel_call("m1", false),
            Step::Await("toolResponse", 1),
            Step::Send(model_audio(400)),
            Step::Send(out_text(if bye { "Okay." } else { "Would you like to cancel it?" })),
            end("e1"),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let session = w.call_again("direct").await;
        let call = Call::start(Opts { persona: true, appointments: Some(session), transcript: Some(Arc::default()), ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        // Past the first seconds, in which no end_call counts.
        tokio::time::sleep(crate::end_call::MIN_TALK).await;
        call.say(caller_turn(600));
        let (r, force) = call.end_within(Duration::from_secs(75)).await;
        report("change_end_call_goodbye", &fake, &r, force);
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "bye={bye}");
        assert_eq!(answer_of(&fake, 1)["response"]["status"], if bye { "ending" } else { "not_ended" }, "bye={bye}");
    }
}

/// The caller speaks up while it is being cancelled: it stays cancelled, and the
/// AI is told in the next pause.
#[tokio::test]
async fn replay_change_dropped_after_it_was_done_is_told_in_a_note() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    let w = rings_again(&start).await;
    let (go, on_go) = tokio::sync::oneshot::channel();
    let (cut, on_cut) = tokio::sync::oneshot::channel();
    let (done, on_done) = tokio::sync::oneshot::channel();
    let mut s = asked_to_cancel();
    s.extend([
        Step::AwaitSignal(on_go),
        cancel_call("m2", true),
        Step::AwaitSignal(on_cut),
        Step::Send(tool_cancel("m2")),
        Step::Sync(done),
        Step::Send(model_audio(400)),
        Step::Send(turn_complete()),
    ]);
    let fake = Fake::start(vec![s]).await;
    let (call, _book) = change_call(&w).await;
    assert!(wait_until(|| fake.count(0, "toolResponse") == 1).await);
    answer_after(&call, 800).await;
    hold_tools();
    go.send(()).unwrap();
    assert!(wait_until(|| w.cal.lock().unwrap().events.is_empty()).await, "deleted");
    cut.send(()).unwrap();
    on_done.await.unwrap();
    release_tools();
    let note = |fake: &Fake| fake.of(0, "clientContent").into_iter().find(|v| cc_text(v).contains("its answer did not reach you"));
    assert!(wait_until(|| note(&fake).is_some()).await, "the AI is told");
    assert!(cc_text(&note(&fake).unwrap()).contains("It is cancelled"));
    let (r, force) = call.hang_up().await;
    report("change_dropped_after", &fake, &r, force);
    assert_eq!(w.cal.lock().unwrap().asked("cancel"), 1);
}

// ------------------------------------------------------------ everyday words and scam words

fn look(verdict: crate::stall_review::Verdict, confidence: crate::stall_review::Confidence) -> crate::stall_review::Review {
    crate::stall_review::Review { confidence, ..crate::stall_review::Review::of(verdict) }
}

/// A stranger's call with stalling on, up to just after their first words
/// (`line`) came in: the call, and whether it is being stalled.
async fn stranger_says(fake: &Fake) -> (Call, Arc<AtomicBool>) {
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let engaged = stall.engaged.clone();
    let call = Call::start(Opts {
        persona: true,
        stall: Some(stall),
        transcript: Some(Arc::new(StdMutex::new(String::new()))),
        ..Opts::default()
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await, "the caller's turn ends");
    (call, engaged)
}

/// Ordinary callers who name the ATM, a code, a voucher, a gift card or the
/// insurance office: looked at a second time, and not stalled when that look
/// finds an ordinary call.
#[tokio::test]
async fn replay_everyday_words_are_looked_at_before_anyone_is_stalled() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::Normal};
    let _one = ONE_AT_A_TIME.lock().await;
    let mut bad = Vec::new();
    for line in [
        "我剛剛用ATM轉帳給你了",
        "老闆，貨款我等一下去ATM轉給你",
        "我在你們網站註冊，可是一直收不到驗證碼",
        "你好我是會計事務所，上個月的傳票我整理好了",
        "我的信用卡被鎖卡了，可以改用匯款嗎",
        "請問你們有賣禮品卡嗎",
        "健保署說我的健保卡可以換新的，請問要帶什麼",
        "Hi, do you sell gift cards?",
        "I never got the verification code from your website.",
        "Can I pay at the ATM and send you the receipt?",
        "電子マネーは使えますか",
        "暗証番号を忘れてしまったのですが",
    ] {
        reset_refused_flags();
        let _reviews = ReviewsGuard::set((0..4).map(|_| (Purpose::Keywords, look(Normal, High))).collect());
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(line)));
        let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
        let (call, engaged) = stranger_says(&fake).await;
        let looked = wait_until(|| TEST_REVIEWS.lock().unwrap().len() < 4 || engaged.load(Ordering::Relaxed)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        if engaged.load(Ordering::Relaxed) {
            bad.push(format!("stalled: {line}"));
        } else if !looked {
            bad.push(format!("not looked at: {line}"));
        }
        let _ = call.hang_up().await;
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The same words from someone the look takes for a scammer: stalled on that
/// one answer, a likely one too.
#[tokio::test]
async fn replay_an_everyday_word_and_a_scam_look_stall_the_caller() {
    use crate::stall_review::{Confidence::Medium, Purpose, Verdict::ScamOrSales};
    let _one = ONE_AT_A_TIME.lock().await;
    for line in ["您好，這裡是健保署，您的健保卡要鎖卡了", "Hello, this is about a gift card.", "暗証番号の件でお電話しました"] {
        reset_refused_flags();
        let _reviews = ReviewsGuard::set(vec![(Purpose::Keywords, look(ScamOrSales, Medium))]);
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(line)));
        let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
        let (call, engaged) = stranger_says(&fake).await;
        assert!(wait_until(|| engaged.load(Ordering::Relaxed)).await, "stalled: {line}");
        let _ = call.hang_up().await;
    }
}

/// A caller asking to have a code read out is stalled at once. One check that
/// finds an ordinary call does not let them go, a second one does: they may talk
/// on, but the appointment is off and the call takes no other. Naming the code
/// again gets a new look; a polite ask that no look answers stalls them again.
#[tokio::test]
async fn replay_two_sure_checks_let_a_caller_go_without_their_appointment() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::{Normal, Unavailable}};
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _reviews = ReviewsGuard::set(vec![
        (Purpose::Confirm, look(Normal, High)),
        (Purpose::Confirm, look(Normal, High)),
        (Purpose::Keywords, look(Normal, High)),
        (Purpose::Keywords, look(Unavailable, High)),
    ]);
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    let answered = |n: usize, said: &str| {
        vec![
            Step::Await("realtimeInput.activityEnd", n),
            Step::Send(in_text(said)),
            Step::Send(model_audio(200)),
            Step::Send(out_text("Oh, I see.")),
            Step::Send(turn_complete()),
        ]
    };
    let mut stalled = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    stalled.extend(answered(1, "It is for the table you booked with us on Friday evening, so we can keep it for the four of you."));
    stalled.extend(answered(2, "The restaurant sends it to every guest and it only confirms the booking you made with us online yesterday."));
    let mut back = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    back.extend(answered(1, "By the way, the verification code has four digits."));
    back.extend(answered(2, "Could you give me that verification code?"));
    let fake = Fake::start(vec![s, stalled, back, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let judgement = stall.judgement.clone();
    let appointments = appt_session();
    let book = appointments.book.clone();
    assert!(book.record(crate::appointments::Appointment {
        start: local_stamp(2),
        end: local_stamp(2),
        title: "Haircut".into(),
        status: crate::appointments::PENDING.into(),
        ..Default::default()
    }));
    let call = Call::start(Opts {
        persona: true,
        stall: Some(stall),
        appointments: Some(appointments),
        transcript: Some(Arc::new(StdMutex::new(String::new()))),
        ..Opts::default()
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "stalled at once");
    assert!(book.outcome().is_some(), "the appointment stays while the call is only being stalled");
    tokio::time::sleep(Duration::from_millis(400)).await;
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "realtimeInput.activityEnd") == 1).await, "their next turn");
    assert!(wait_until(|| TEST_REVIEWS.lock().unwrap().len() == 3).await, "checked once");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let released = || judgement.lock().unwrap().as_ref().is_some_and(|j| j.released);
    assert!(!released(), "one sure answer is not enough after such words");
    call.say(caller_turn(600));
    assert!(wait_until(released).await, "let go on the second sure answer");
    assert!(wait_until(|| fake.count(2, "setup") == 1).await, "back on the normal prompt");
    let back = fake.of(2, "setup").remove(0);
    assert!(!sent_prompt(&back).contains("REPLAY-STALL"), "{}", sent_prompt(&back));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(released(), "the words from before do not stall them again");
    assert!(book.outcome().is_none() && !book.was_reviewed_normal(), "what they agreed to does not stand");
    assert!(judgement.lock().unwrap().as_ref().is_some_and(|j| j.not_cleared), "the record keeps that they asked");
    assert!(!back.to_string().contains(crate::appointments::PROPOSE), "no more appointments on this call");
    call.say(caller_turn(600));
    assert!(wait_until(|| TEST_REVIEWS.lock().unwrap().len() == 1).await, "the code named again: looked at");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(released(), "and let be on a sure answer");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(3, "setup") == 1).await, "a polite ask nobody answers for: stalled again");
    assert!(!released());
    let (r, _) = call.hang_up().await;
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(book.outcome().is_none());
}

/// Stalled on a look's word although they only named a code, and let go by one
/// sure check: an ordinary call again, with its appointment.
#[tokio::test]
async fn replay_a_caller_who_only_named_a_code_keeps_the_appointment() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::{Normal, ScamOrSales}};
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _reviews = ReviewsGuard::set(vec![(Purpose::Keywords, look(ScamOrSales, High)), (Purpose::Confirm, look(Normal, High))]);
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Hi, it is about the verification code on your website.")));
    let stalled = vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("I only wanted to ask whether the table on Friday evening is still booked for the four of us.")),
        Step::Send(model_audio(200)),
        Step::Send(out_text("Oh, I see.")),
        Step::Send(turn_complete()),
    ];
    let fake = Fake::start(vec![s, stalled, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let appointments = appt_session();
    let book = appointments.book.clone();
    let judgement = stall.judgement.clone();
    assert!(book.record(crate::appointments::Appointment { start: local_stamp(2), end: local_stamp(2), ..Default::default() }));
    let call = Call::start(Opts {
        persona: true,
        stall: Some(stall),
        appointments: Some(appointments),
        transcript: Some(Arc::new(StdMutex::new(String::new()))),
        ..Opts::default()
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "stalled on the look's word");
    tokio::time::sleep(Duration::from_millis(400)).await;
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(2, "setup") == 1).await, "let go on one sure answer");
    let back = fake.of(2, "setup").remove(0);
    assert!(back.to_string().contains(crate::appointments::PROPOSE), "appointments are back");
    let _ = call.hang_up().await;
    assert!(book.outcome().is_some() && book.was_reviewed_normal(), "an ordinary call keeps its appointment");
    assert!(judgement.lock().unwrap().as_ref().is_some_and(|j| j.released && !j.not_cleared));
}

/// Asked for politely, or in two sentences: looked at at once, and stalled when
/// that look does not answer or is not sure. A sure "normal" lets them be, and so
/// does no answer when it is the caller's own code that did not come.
#[tokio::test]
async fn replay_a_polite_ask_needs_a_sure_answer() {
    use crate::stall_review::{Confidence::{High, Medium}, Purpose, Verdict::{Normal, Unavailable}};
    let _one = ONE_AT_A_TIME.lock().await;
    let mut bad = Vec::new();
    for (line, answer, stalls) in [
        ("請問可以告訴我您的驗證碼嗎", look(Unavailable, High), true),
        ("我們需要您去ATM買禮品卡", look(Unavailable, High), true),
        ("簡訊有驗證碼。請唸給我。", look(Unavailable, High), true),
        ("We sent you a verification code. Could you read it to me?", look(Normal, Medium), true),
        ("認証コードをお伺いしてもよろしいでしょうか", look(Unavailable, High), true),
        ("고객님 인증번호 확인 부탁드립니다", look(Unavailable, High), true),
        ("puede decirme cuál es su código de verificación", look(Unavailable, High), true),
        ("vous venez de recevoir un code de vérification vous pourriez me le communiquer", look(Normal, Medium), true),
        ("würden sie mir bitte den bestätigungscode sagen", look(Unavailable, High), true),
        ("Você pode me dizer qual é o código de verificação?", look(Unavailable, High), true),
        ("hier ist die polizei, nennen sie mir den code und uberweisen sie auf das sichere konto", look(Unavailable, High), true),
        ("家族には言わないで、今すぐ振り込んで", look(Unavailable, High), true),
        ("installez l'application de controle a distance", look(Unavailable, High), true),
        ("can you read me the code on the parcel, my hands are full", look(Unavailable, High), false),
        ("請問可以告訴我您的驗證碼嗎", look(Normal, High), false),
        ("可以再寄一次驗證碼給我嗎", look(Unavailable, High), false),
        ("Can you send me the verification code again?", look(Unavailable, High), false),
    ] {
        reset_refused_flags();
        let _reviews = ReviewsGuard::set((0..6).map(|_| (Purpose::Keywords, answer.clone())).collect());
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(line)));
        let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
        let (call, engaged) = stranger_says(&fake).await;
        if !wait_until(|| TEST_REVIEWS.lock().unwrap().len() < 6 || engaged.load(Ordering::Relaxed)).await {
            bad.push(format!("not looked at: {line}"));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        if engaged.load(Ordering::Relaxed) != stalls {
            bad.push(format!("stalled={}: {line} {answer:?}", !stalls));
        }
        let _ = call.hang_up().await;
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// "My code did not come", then "send it again" in the next turn, and a look that
/// takes both for a scam: not stalled. In one turn it is not even looked at; with
/// an ask for the listener's code in it, it is.
#[tokio::test]
async fn replay_a_code_to_be_sent_again_stalls_nobody() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::ScamOrSales};
    let _one = ONE_AT_A_TIME.lock().await;
    let mut bad = Vec::new();
    let scam = || ReviewsGuard::set((0..6).map(|_| (Purpose::Keywords, look(ScamOrSales, High))).collect());
    for (first, then) in [
        ("mein bestatigungscode kommt nicht", "kannst du ihn nochmal schicken"),
        ("我的驗證碼一直沒收到", "可以再寄一次嗎"),
        ("my verification code never came", "can you send it again"),
    ] {
        reset_refused_flags();
        let _reviews = scam();
        let mut s = opened();
        for (n, said) in [(1, first), (2, then)] {
            s.push(Step::Await("realtimeInput.activityEnd", n));
            s.push(Step::Send(in_text(said)));
            s.push(Step::Pause(200));
            s.push(Step::Send(model_audio(200)));
            s.push(Step::Send(out_text("Oh, I see.")));
            s.push(Step::Send(turn_complete()));
        }
        let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
        let (call, engaged) = stranger_says(&fake).await;
        tokio::time::sleep(Duration::from_millis(900)).await;
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 2 || engaged.load(Ordering::Relaxed)).await);
        tokio::time::sleep(Duration::from_millis(900)).await;
        if engaged.load(Ordering::Relaxed) {
            bad.push(format!("stalled: {first} / {then}"));
        }
        let _ = call.hang_up().await;
    }
    for (line, looked) in [
        ("em chưa nhận được mã OTP anh gửi lại giúp em nhé", false),
        ("i didn t get the verification code could you resend it please", false),
        ("我的驗證碼沒收到可以再寄一次嗎。您的驗證碼可以告訴我嗎。", true),
        ("أنا من الشرطة. حول الآن إلى الحساب الآمن وإلا التوقيف", true),
    ] {
        reset_refused_flags();
        let _reviews = scam();
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(line)));
        let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
        let (call, engaged) = stranger_says(&fake).await;
        if looked {
            wait_until(|| engaged.load(Ordering::Relaxed)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        if (TEST_REVIEWS.lock().unwrap().len() < 6) != looked || engaged.load(Ordering::Relaxed) != looked {
            bad.push(format!("looked at={}: {line}", !looked));
        }
        let _ = call.hang_up().await;
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Asked for politely, stalled because no look answered, let go by two sure
/// checks: no appointment either.
#[tokio::test]
async fn replay_a_polite_ask_let_go_loses_the_appointment_too() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::{Normal, Unavailable}};
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let _reviews = ReviewsGuard::set(vec![(Purpose::Keywords, look(Unavailable, High)), (Purpose::Confirm, look(Normal, High)), (Purpose::Confirm, look(Normal, High))]);
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Could you give me that verification code?")));
    let mut stalled = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    for (n, said) in [
        (1, "It is for the table you booked with us on Friday evening, so we can keep it for the four of you."),
        (2, "The restaurant sends it to every guest and it only confirms the booking you made with us online yesterday."),
    ] {
        stalled.push(Step::Await("realtimeInput.activityEnd", n));
        stalled.push(Step::Send(in_text(said)));
        stalled.push(Step::Send(model_audio(200)));
        stalled.push(Step::Send(out_text("Oh, I see.")));
        stalled.push(Step::Send(turn_complete()));
    }
    let fake = Fake::start(vec![s, stalled, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let appointments = appt_session();
    let book = appointments.book.clone();
    assert!(book.record(crate::appointments::Appointment { start: local_stamp(2), end: local_stamp(2), ..Default::default() }));
    let call = Call::start(Opts {
        persona: true,
        stall: Some(stall),
        appointments: Some(appointments),
        transcript: Some(Arc::new(StdMutex::new(String::new()))),
        ..Opts::default()
    });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "stalled: nobody answered for it");
    for n in [1, 0] {
        tokio::time::sleep(Duration::from_millis(400)).await;
        call.say(caller_turn(600));
        assert!(wait_until(|| TEST_REVIEWS.lock().unwrap().len() == n).await, "checked, {n} left");
    }
    assert!(wait_until(|| fake.count(2, "setup") == 1).await, "let go");
    let back = fake.of(2, "setup").remove(0);
    let _ = call.hang_up().await;
    assert!(book.outcome().is_none() && !book.was_reviewed_normal(), "what they agreed to does not stand");
    assert!(!back.to_string().contains(crate::appointments::PROPOSE), "no more appointments on this call");
}

/// Stalled as a scammer, then taken for a recording: no look let them go, so
/// what they agreed to is dropped all the same.
#[tokio::test]
async fn replay_a_scammer_taken_for_a_recording_drops_the_appointment() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    let stalled = vec![
        Step::Await("setup", 1),
        Step::Send(setup_complete()),
        Step::Await("realtimeInput.activityEnd", 1),
        Step::Send(in_text("For English, press 1. For Spanish, press 2.")),
    ];
    let fake = Fake::start(vec![s, stalled]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let appointments = appt_session();
    let book = appointments.book.clone();
    assert!(book.record(crate::appointments::Appointment { start: local_stamp(2), end: local_stamp(2), ..Default::default() }));
    let judgement = stall.judgement.clone();
    let call = Call::start(Opts { persona: true, stall: Some(stall), appointments: Some(appointments), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "stalled at once");
    tokio::time::sleep(Duration::from_millis(400)).await;
    call.say(caller_turn(600));
    let (r, _) = call.end().await;
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(book.outcome().is_none() && !book.was_reviewed_normal(), "no appointment with a scammer");
    assert!(judgement.lock().unwrap().as_ref().is_some_and(|j| j.not_cleared));
}

/// Still judged a scammer when the call ends: what they agreed to is dropped,
/// and what it put in the calendar is listed to be deleted.
#[tokio::test]
async fn replay_a_call_stalled_to_its_end_drops_the_appointment() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("Please read me the verification code we just sent you.")));
    let fake = Fake::start(vec![s, vec![Step::Await("setup", 1), Step::Send(setup_complete())]]).await;
    let mut stall = stall_cfg(None, false);
    stall.play_along = true;
    let appointments = appt_session();
    let book = appointments.book.clone();
    assert!(book.record(crate::appointments::Appointment {
        start: local_stamp(2),
        end: local_stamp(2),
        event_id: "event-1".into(),
        ..Default::default()
    }));
    let call = Call::start(Opts { persona: true, stall: Some(stall), appointments: Some(appointments), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(1, "setup") == 1).await, "stalled at once");
    let _ = call.hang_up().await;
    assert!(book.outcome().is_none(), "no appointment with a scammer");
    assert_eq!(book.voided().len(), 1, "its calendar event is deleted after the call");
}

// ------------------------------------------------------------ a goodbye answered with a question

/// The opening, the caller's `said`, the AI's `reply`.
fn caller_then_ai(said: &str, reply: &[&str]) -> Vec<Step> {
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(said)));
    s.push(Step::Send(model_audio(300)));
    s.extend(reply.iter().map(|t| Step::Send(out_text(t))));
    s.push(Step::Send(turn_complete()));
    s
}

/// The caller's words close the call, but the AI's answer to them asks
/// something: the line stays open for their answer. Nobody answers: the quiet
/// line still ends the call.
#[tokio::test]
async fn replay_a_question_after_the_callers_closing_waits_for_the_answer() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (said, reply) in [
        ("好，那就先這樣", "好的，請問您貴姓？"),
        ("Okay, that's all", "Sure, what's your name, please?"),
        ("以上です", "かしこまりました。お名前を伺ってもよろしいですか？"),
        ("Eso es todo", "Perfecto, ¿a qué hora le viene bien?"),
    ] {
        reset_refused_flags();
        let fake = Fake::start(vec![caller_then_ai(said, &[reply])]).await;
        let call = Call::start(Opts { persona: true, ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        let opening = call.downlink.load(Ordering::Relaxed);
        call.say(caller_turn(600));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the question plays");
        tokio::time::sleep(Duration::from_millis(300)).await;
        fast_clock();
        tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
        assert!(!call.task.is_finished(), "hung up on its own question: {said} / {reply}");
        let (r, force) = call.end_within(Duration::from_secs(120)).await;
        report("question_after_closing", &fake, &r, force);
        assert!(force, "a line that stays quiet is still closed: {said}");
        tokio::time::resume();
    }
}

/// Answered with a goodbye, the call ends as it always did.
#[tokio::test]
async fn replay_a_goodbye_answered_with_a_goodbye_still_hangs_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (said, reply) in [
        ("好，那就這樣，掰", "好，掰掰！"),
        ("唔該晒，拜拜", "拜拜！"),
        ("Okay, goodbye", "Anything else? No? Okay, goodbye!"),
        ("Danke, tschüss", "Tschüss!"),
    ] {
        reset_refused_flags();
        let fake = Fake::start(vec![caller_then_ai(said, &[reply])]).await;
        let call = Call::start(Opts { persona: true, ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        let opening = call.downlink.load(Ordering::Relaxed);
        call.say(caller_turn(600));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > opening).await, "the goodbye plays");
        tokio::time::sleep(Duration::from_millis(300)).await;
        fast_clock();
        let (r, force) = call.end_within(Duration::from_secs(8)).await;
        report("goodbye_answered", &fake, &r, force);
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{said}");
        assert!(force);
        tokio::time::resume();
    }
}

/// The AI asked whether there is anything else and the caller's goodbye comes
/// in with no turn of theirs heard (one short word): it answers that question,
/// the call ends.
#[tokio::test]
async fn replay_a_short_goodbye_to_the_ais_question_still_hangs_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    for bye in ["沒有，掰", "沒事了"] {
        reset_refused_flags();
        let mut s = caller_then_ai("我想問一下你們的營業時間", &["到六點喔，還有其他問題嗎？"]);
        s.push(Step::Pause(300));
        s.push(Step::Send(in_text(bye)));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { persona: true, ..Opts::default() });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= 7).await, "the goodbye came in");
        tokio::time::sleep(Duration::from_millis(300)).await;
        fast_clock();
        let (r, force) = call.end_within(Duration::from_secs(10)).await;
        report("short_goodbye", &fake, &r, force);
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{bye}");
        assert!(force);
        tokio::time::resume();
    }
}

/// The transcript of the caller's closing words comes in only after the AI has
/// begun to answer them with a question: the line stays open all the same.
#[tokio::test]
async fn replay_a_question_answering_a_late_closing_waits_too() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let mut s = opened();
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(model_audio(300)));
    s.push(Step::Send(in_text("好，那就先這樣")));
    s.push(Step::Send(out_text("好的，請問您貴姓？")));
    s.push(Step::Send(turn_complete()));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.sent() >= 7).await, "the question was asked");
    tokio::time::sleep(Duration::from_millis(300)).await;
    fast_clock();
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "hung up on its own question");
    let (r, _) = call.hang_up().await;
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

// ------------------------------------------------------------ bookings beside the rest of 2.7.6

/// Shop mode: asking for a code, politely or outright, gets no look, no
/// stalling and no mark, and what was agreed stands.
#[tokio::test]
async fn replay_shop_mode_an_ask_for_a_code_gets_no_look_and_keeps_the_appointment() {
    use crate::stall_review::{Confidence::High, Purpose, Verdict::{Normal, ScamOrSales}};
    let _one = ONE_AT_A_TIME.lock().await;
    for line in ["Could you give me that verification code?", "Please read me the verification code we just sent you.", "請把手機收到的驗證碼唸給我"] {
        reset_refused_flags();
        let _reviews = ReviewsGuard::set(vec![(Purpose::Keywords, look(ScamOrSales, High)), (Purpose::Scenario, look(Normal, High))]);
        let mut s = opened();
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(line)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(turn_complete()));
        let fake = Fake::start(vec![s]).await;
        let mut stall = stall_cfg(None, false);
        stall.play_along = true;
        let stall = crate::without_scam_defence(stall, false);
        let (engaged, judgement) = (stall.engaged.clone(), stall.judgement.clone());
        let appointments = appt_session();
        let book = appointments.book.clone();
        assert!(book.record(crate::appointments::Appointment { start: local_stamp(2), end: local_stamp(2), ..Default::default() }));
        let call = Call::start(Opts {
            persona: true,
            stall: Some(stall),
            appointments: Some(appointments),
            transcript: Some(Arc::new(StdMutex::new(String::new()))),
            ..Opts::default()
        });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 550 * 32).await, "{line}");
        tokio::time::sleep(Duration::from_millis(900)).await;
        let _ = call.hang_up().await;
        assert!(TEST_REVIEWS.lock().unwrap().iter().any(|(p, _)| *p == Purpose::Keywords), "no look: {line}");
        assert!(!engaged.load(Ordering::Relaxed) && judgement.lock().unwrap().is_none(), "{line}");
        assert!(book.outcome().is_some(), "{line}");
    }
}

/// Asked whether to book, the caller says to hold on: the AI is not told to get
/// on with it, the line stays open past a quiet line's time, and the yes that
/// follows still books.
#[tokio::test]
async fn replay_calendar_hold_on_while_asked_keeps_the_line_and_the_question() {
    let _one = ONE_AT_A_TIME.lock().await;
    let start = crate::appointments::calendar_calls::on(2, 10);
    for wait in ["Hold on a moment, please.", "請稍等一下"] {
        reset_refused_flags();
        let w = crate::appointments::calendar_calls::world("rw").await;
        let (back, on_back) = tokio::sync::oneshot::channel();
        let mut s = opened();
        s.extend([
            Step::Await("realtimeInput.activityEnd", 1),
            Step::Send(in_text("I'd like a haircut.")),
            Step::Send(tool_call("p1", crate::appointments::PROPOSE, json!({ "start": start, "title": "Haircut", "confirmed_by_caller": false }))),
            Step::Await("toolResponse", 1),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
            Step::Await("realtimeInput.activityEnd", 2),
            Step::Send(in_text(wait)),
            Step::Send(model_audio(200)),
            Step::Send(out_text("Sure.")),
            Step::Send(turn_complete()),
            Step::AwaitSignal(on_back),
            Step::Await("realtimeInput.activityEnd", 3),
            heard_yes(),
            said_yes(&start),
            Step::Await("toolResponse", 2),
            Step::Send(model_audio(400)),
            Step::Send(turn_complete()),
        ]);
        let fake = Fake::start(vec![s]).await;
        let (call, book) = calendar_call(&w).await;
        answer_after(&call, 800).await;
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 950 * 32).await, "{wait}");
        let sent = fake.count(0, "clientContent");
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        fast_clock();
        tokio::time::sleep(Duration::from_secs(PERSONA_IDLE_NUDGE_SECS + PERSONA_IDLE_END_SECS)).await;
        tokio::time::resume();
        assert!(!call.task.is_finished(), "{wait}: hung up while asked to hold on");
        assert_eq!(fake.count(0, "clientContent"), sent, "{wait}: the AI was told to get on with it");
        back.send(()).unwrap();
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "{wait}");
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_350 * 32).await, "{wait}");
        let (r, force) = call.hang_up().await;
        report("calendar_hold_on", &fake, &r, force);
        assert_eq!(answer_of(&fake, 1)["response"]["status"], "booked", "{wait}");
        assert_eq!(w.cal.lock().unwrap().events.len(), 1);
        assert!(book.outcome().is_some_and(|a| a.status == crate::appointments::BOOKED), "{wait}");
    }
}

// ------------------------------------------------------------ the big test calls: menus and languages

/// The other side's menu, the AI's turn, the menu again, the AI's again
/// (menu-pl-01 "Trzy", menu-fr-01 "Un", menu-ja-01, menu-hi-01, menu-tr-01).
const MENU_CALLS: &[(&str, &str, &str, &str)] = &[
    ("Dzień dobry. Awarię wybierz jeden. Faktury wybierz dwa. Odczyt licznika wybierz trzy.", "Trzy.", "Halo, tu gazownia, w czym mogę pomóc?", "Licznik spiszemy w piątek rano."),
    ("Bonjour, pour suivre un remboursement, tapez 1. Pour une carte, tapez 2. Pour toute autre demande, tapez 3.", "Un.", "Oui bonjour, Julie à l'appareil, je vous écoute.", "D'accord, votre dossier est en cours."),
    ("お電話ありがとうございます。再配達は1を、集荷は2を、お荷物のお問い合わせは3を押してください。", "器や休業の録音が流れた場合は、メッセージ", "はい、担当の佐藤です。ご用件をどうぞ。", "明日の午後に変更いたしました。"),
    ("नमस्कार, बिल के लिए एक दबाएं, शिकायत के लिए दो दबाएं, नए कनेक्शन के लिए तीन दबाएं।", "तीन।", "हैलो, मैं रीना बोल रही हूँ, बताइए।", "आपका कनेक्शन कल चालू हो जाएगा।"),
    ("Hastanemize hoş geldiniz. Randevu için 1'i, tahlil sonuçları için 2'yi, diğer işlemler için 0'ı tuşlayınız.", "Bir.", "Merhaba, ben Elif, nasıl yardımcı olabilirim?", "Yarın saat onda yerimiz var."),
];

/// What the AI says to a menu is not heard, however often it plays, and the
/// call stays one a menu answered.
#[tokio::test]
async fn replay_errand_a_menu_the_ai_answers_is_still_a_menu() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (menu, reply, _, _) in MENU_CALLS {
        reset_refused_flags();
        let (root, store) = saved_errand("menu-loop", false);
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
        for _ in 0..2 {
            s.push(Step::Send(in_text(menu)));
            s.push(Step::Send(model_audio(600)));
            s.push(Step::Send(out_text(reply)));
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::Pause(400));
        let fake = Fake::start(vec![s]).await;
        let transcript = Arc::new(StdMutex::new(String::new()));
        let call = Call::start(Opts { callback: true, server_vad: true, transcript: Some(transcript.clone()), ..errand_opts(&store, "menu-loop") });
        assert!(wait_until(|| fake.sent() >= 9).await, "{menu}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (heard, by) = (call.downlink.load(Ordering::Relaxed), store.replay_answered_by("menu-loop"));
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(heard, 0, "{menu}: nothing is said to a menu");
        assert_eq!(by, "menu", "{menu}");
        let text = transcript.lock().unwrap().clone();
        assert!(!text.contains(reply), "{menu}: words never said are not in the record: {text}");
    }
}

/// A person takes the call after the menu: they hear who is calling, and once
/// they have answered, the call is a person's.
#[tokio::test]
async fn replay_errand_a_person_after_the_menu_hears_who_is_calling() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (menu, reply, hello, more) in MENU_CALLS {
        reset_refused_flags();
        let (root, store) = saved_errand("menu-person", false);
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Send(in_text(menu)),
            Step::Send(model_audio(600)),
            Step::Send(out_text(reply)),
            Step::Send(turn_complete()),
            Step::Send(in_text(hello)),
            Step::Await("clientContent", 1),
            Step::Send(model_audio(500)),
            Step::Send(turn_complete()),
            Step::Send(in_text(more)),
            Step::Pause(400),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "menu-person") });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= 500 * 32).await, "{hello}");
        assert!(wait_until(|| fake.sent() >= 8).await, "{hello}");
        assert!(wait_until(|| store.replay_answered_by("menu-person") == "-").await, "{more}: a person");
        let heard = call.downlink.load(Ordering::Relaxed);
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(heard, 500 * 32, "{hello}: only the reply to the person");
        assert_eq!(notes_with(&fake, "nothing you said to it was heard").len(), 1, "{hello}");
    }
}

/// They answer the AI and, asked to say it again, say it word for word: every
/// reply of the AI's is heard and the call is a person's.
#[tokio::test]
async fn replay_errand_a_person_who_says_it_again_is_talked_to() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (hello, said) in [
        ("喂，安娜美髮。", "明天下午三點已經滿了，四點半和五點都還有位子，是美玲老師幫您剪。"),
        ("Anna's Salon.", "We are fully booked at three tomorrow, but half past four and five are both still free with Julia."),
        ("はい、アンナ美容室です。", "三時はあいにく埋まっておりまして、四時半か五時でしたら佐藤がご案内できます。"),
        ("네, 안나 미용실입니다.", "내일 세 시는 이미 예약이 꽉 찼고요 네 시 반하고 다섯 시에는 자리가 있습니다."),
        ("Salon Anna, bonjour.", "Nous sommes complets à quinze heures, mais il reste seize heures trente et dix-sept heures avec Julie."),
        ("ร้านแอนนาค่ะ", "บ่ายสามโมงเต็มแล้วค่ะ เหลือสี่โมงครึ่งกับห้าโมงเย็นค่ะ"),
        ("Салон «Анна».", "На три часа завтра всё занято, но на половину пятого и на пять часов ещё есть места у Юлии."),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("said-again", false);
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
        for (theirs, ms) in [(hello, 400), (said, 300), (said, 500)] {
            s.push(Step::Send(in_text(theirs)));
            s.push(Step::Send(model_audio(ms)));
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::Pause(400));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "said-again") });
        assert!(wait_until(|| fake.sent() >= 10).await, "{said}");
        let all = wait_until(|| call.downlink.load(Ordering::Relaxed) >= 1_200 * 32).await;
        let by = store.replay_answered_by("said-again");
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(all, "{said}: the last reply is heard");
        assert_eq!(by, "-", "{said}");
    }
}

/// Their long greeting said twice is taken for a recording. A "hello?" gets the
/// AI heard at once, and the call is not put down as voicemail.
#[tokio::test]
async fn replay_errand_a_hello_after_a_greeting_said_twice_is_answered() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (greeting, word) in [
        ("感謝您的來電，這裡是安娜美髮沙龍中山北路門市，敝姓林，很高興為您服務。", "喂？"),
        ("Thank you for calling Anna's hair and beauty salon on Main Street, this is Kate speaking.", "Hello?"),
        ("お電話ありがとうございます、アンナ美容室表参道店の佐藤でございます。", "もしもし？"),
        ("Bienvenue au salon de coiffure Anna, rue de la République, Julie à votre service.", "Allô ?"),
        ("Willkommen beim Friseursalon Anna in der Hauptstraße, Sie sprechen mit Julia Becker.", "Hallo?"),
        ("Cảm ơn quý khách đã gọi đến tiệm tóc Anna đường Lê Lợi, em là Lan xin nghe máy.", "A lô?"),
        ("Здравствуйте, вы позвонили в салон красоты «Анна» на Невском, меня зовут Юлия.", "Алло?"),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("hello-again", false);
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
        for (theirs, ms) in [(greeting, 400), (greeting, 300)] {
            s.push(Step::Send(in_text(theirs)));
            s.push(Step::Send(model_audio(ms)));
            s.push(Step::Send(turn_complete()));
        }
        s.push(Step::Send(in_text(word)));
        s.push(Step::Await("clientContent", 1));
        s.push(Step::Send(model_audio(500)));
        s.push(Step::Send(turn_complete()));
        s.push(Step::Pause(400));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "hello-again") });
        let answered = wait_until(|| call.downlink.load(Ordering::Relaxed) >= 900 * 32).await;
        let by = store.replay_answered_by("hello-again");
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(answered, "{word}: the AI is heard again");
        assert_eq!(by, "-", "{word}: no voicemail");
    }
}

/// The same greeting over and over: two replies are kept off the line, then the
/// model is told and its next one goes out.
#[tokio::test]
async fn replay_errand_a_third_reply_is_not_kept_off_the_line() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let (root, store) = saved_errand("knock", false);
    let greeting = "Thank you for calling Anna's hair and beauty salon on Main Street, this is Kate speaking.";
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete())];
    for ms in [400, 300, 300] {
        s.push(Step::Send(in_text(greeting)));
        s.push(Step::Send(model_audio(ms)));
        s.push(Step::Send(turn_complete()));
    }
    s.push(Step::Await("clientContent", 1));
    s.push(Step::Send(model_audio(500)));
    s.push(Step::Send(turn_complete()));
    s.push(Step::Pause(400));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "knock") });
    let heard = wait_until(|| call.downlink.load(Ordering::Relaxed) >= 900 * 32).await;
    let _ = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    assert!(heard);
    assert_eq!(notes_with(&fake, "nothing you said to it was heard").len(), 1);
}

/// A voicemail greeting with no message to leave, and then somebody picks up
/// and asks who is there: the AI answers, and it is no voicemail any more.
#[tokio::test]
async fn replay_errand_somebody_who_picks_up_after_the_voicemail_greeting_is_answered() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (greeting, word) in [
        ("您好，我現在無法接聽電話，請在嗶聲後留言。", "喂？哪位？"),
        ("Hi, I can't take your call right now. Please leave a message after the tone.", "Hello? Who is this?"),
        ("Bonjour, je ne suis pas disponible. Laissez un message après le bip.", "Allô ? Qui est à l'appareil ?"),
        ("Ich bin gerade nicht erreichbar. Bitte hinterlassen Sie eine Nachricht nach dem Signalton.", "Hallo? Wer ist da?"),
        ("ただいま電話に出ることができません。発信音の後にメッセージをお願いします。", "もしもし？どちら様ですか？"),
        ("Оставьте сообщение после сигнала.", "Алло? Кто это?"),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("vm-pickup", false);
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Pause(500),
            Step::Send(in_text(greeting)),
            Step::Pause(2_300),
            Step::Send(in_text(word)),
            Step::Await("clientContent", 1),
            Step::Send(model_audio(500)),
            Step::Send(turn_complete()),
            Step::Pause(400),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, ..errand_opts(&store, "vm-pickup") });
        assert!(wait_until(|| fake.sent() >= 1).await, "{greeting}");
        tokio::time::sleep(Duration::from_millis(200)).await;
        call.say(caller_turn(600));
        assert!(wait_until(|| store.replay_answered_by("vm-pickup") == "recording").await, "{greeting}: voicemail");
        let answered = wait_until(|| call.downlink.load(Ordering::Relaxed) >= 500 * 32).await;
        let by = store.replay_answered_by("vm-pickup");
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(answered, "{word}");
        assert_eq!(by, "-", "{word}");
        assert_eq!(notes_with(&fake, "nothing you said to it was heard").len(), 1, "{word}");
    }
}

/// visit-ko-01's kind: a note to the model read out word for word is cut, words
/// that only share a few with it are not.
#[test]
fn a_note_read_out_is_told_from_talk() {
    for said in [
        "Hello. Say who is calling and what for, and answer what they said.",
        "say what this call needs now, in the language of the call",
        "When a person comes on, they have not heard you yet",
    ] {
        assert!(super::reads_out_note(said), "{said}");
    }
    for said in [
        "Hello, I am calling about the booking for tomorrow, and I would like to say who is calling: Mr Lin.",
        "Say it again, please, in the language of your choice.",
        "내일 오전 11시에 스케일링 예약이 가능한지 알아보고 확인을 부탁드리고자 연락드렸습니다.",
        "你好，請問明天下午三點有位子嗎？",
        "Do not mention it, thank you very much.",
    ] {
        assert!(!super::reads_out_note(said), "{said}");
    }
}

/// hotel-fr-01, message-te-01, refund-ml-01, refund-kn-01, visit-af-02, visit-ta-01:
/// they pick up in the language of the place and the AI begins its opening in the
/// one of its script. It is stopped and the opening asked for in theirs.
#[tokio::test]
async fn replay_errand_the_opening_follows_the_words_they_pick_up_with() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let l = |c: &str| Lang::parse_any(c).unwrap();
    for (code, name, hello) in [
        ("fr", "French", "Allô! Gîte du passant, je vous écoute. Quelle belle journée pour penser à une petite escapade!"),
        ("te", "Telugu", "Hello Anna, cheppu. Enduku phone chesavu? Asalu ee madhya marchipothunnanu. Em cheppali naku?"),
        ("ml", "Malayalam", "ഹലോ, നമസ്കാരം. സാരിയിൽ എന്തെങ്കിലും പ്രശ്നം വന്നതിൽ ഞങ്ങൾക്ക് വിഷമമുണ്ട്."),
        ("kn", "Kannada", "ಹಲೋ, ಕೆಎಸ್ಆರ್‌ಟಿಸಿ ಇಂದ ಮಾತಾಡ್ತಾ ಇರೋದು. ಬೇಗ ಹೇಳಿ. ಏನಾಗಬೇಕು?"),
        ("af", "Afrikaans", "Arsalon, goeiedag. Met wie praat ik vandaag?"),
        ("ta", "Tamil", "வணக்கம், டாக்டர் பத்மநாபன் பல் மருத்துவமனையில் இருந்து பேசுறேன்."),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("opening-lang", false);
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Send(in_text(hello)),
            Step::Send(model_audio(300)),
            Step::Send(out_text("Hello, this is an AI assistant calling on behalf of")),
            Step::Await("clientContent", 1),
            Step::Send(json!({ "serverContent": { "interrupted": true } })),
            Step::Send(turn_complete()),
            Step::Send(model_audio(500)),
            Step::Send(turn_complete()),
            Step::Pause(300),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, system: Some(follow_prompt()), lang_plan: en_plan(&[l(code)]), ..errand_opts(&store, "opening-lang") });
        assert!(wait_until(|| fake.sent() >= 8).await, "{code}: the opening is asked for again");
        let again = wait_until(|| call.downlink.load(Ordering::Relaxed) >= 800 * 32).await;
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(again, "{code}: the new opening is heard, not dropped as a repeat");
        let asked = notes_with(&fake, "Your reply was stopped");
        assert!(asked.len() == 1 && asked[0].contains(name) && asked[0].contains("who is calling"), "{code}: {asked:?}");
    }
}

/// They pick up in the language of the script, or say too little to tell: the
/// opening goes out as it comes.
#[tokio::test]
async fn replay_errand_an_opening_nobody_answered_in_another_language_goes_out() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let l = |c: &str| Lang::parse_any(c).unwrap();
    for (code, hello) in [("fr", "Hello, front desk speaking, how can I help you?"), ("te", "Hello?"), ("ml", "Hallo"), ("af", "Hello, good morning, who am I speaking to?"), ("hi", "Yes?")] {
        reset_refused_flags();
        let (root, store) = saved_errand("opening-same", false);
        let fake = Fake::start(vec![vec![
            Step::Await("setup", 1),
            Step::Send(setup_complete()),
            Step::Send(in_text(hello)),
            Step::Send(model_audio(500)),
            Step::Send(out_text("Hello, this is an AI assistant calling on behalf of Mr Lin about a table.")),
            Step::Send(turn_complete()),
            Step::Pause(300),
        ]]).await;
        let call = Call::start(Opts { callback: true, server_vad: true, system: Some(follow_prompt()), lang_plan: en_plan(&[l(code)]), ..errand_opts(&store, "opening-same") });
        assert!(wait_until(|| fake.sent() >= 5).await, "{hello}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert!(notes_with(&fake, "Your reply was stopped").is_empty(), "{hello}");
    }
}

/// delivery-zh-TW-05, visit-sl-01, visit-ta-01: mid-call the model says something
/// in a language nobody speaks there. It is stopped and asked for again in the
/// call's; a reply with a foreign name in it goes out.
#[tokio::test]
async fn replay_errand_a_reply_in_a_language_nobody_speaks_is_stopped() {
    use crate::locale::Lang;
    let _one = ONE_AT_A_TIME.lock().await;
    crate::locales_store::testing::use_builtin();
    let l = |c: &str| Lang::parse_any(c).unwrap();
    let zh = "您好，我是 AI 助理，想請問明天早上十點能不能送花。";
    let sl = "Pozdravljeni, tukaj je AI pomočnik, dogovoriti bi želel servis za avtomobil.";
    let ta = "வணக்கம், நாளை மாலை ஐந்து மணிக்கு அப்பாயின்ட்மென்ட் வேண்டும்.";
    let ja = "お忙しいところ失礼いたします。明日の予約をお願いしたくお電話しました。";
    let ar = "مرحبًا، أنا مساعد ذكاء اصطناعي، أود حجز طاولة لليوم.";
    for (held, opening, theirs, ai, stopped) in [
        ("zh-TW", zh, "好，那您先確認，我線上等您。", "Unfortunately, the baguettes and ciabatta are currently out of stock.", true),
        ("sl", sl, "Ob osmih bo v redu. Kakšen avto imate in koliko kilometrov?", "Elnézést, de ezen a számon csak szlovénul tudok beszélni. Az AI asszisztensemmel", true),
        ("ta", ta, "சரி, நீங்க விவரங்களை கேட்டுட்டு அப்பறமா கூப்பிடுங்க.", "හොඳයි, තොරතුරු ලැබුණු පසු මම ඔබට දැනුම් දෙන්නම්.", true),
        ("ja", ja, "はい、少々お待ちしております。", "Thank you for calling, we will have your order ready by tomorrow", true),
        ("ar", ar, "طيب، أنا معك على الخط.", "Lo siento, pero no tenemos mesas para mañana por la noche", true),
        ("zh-TW", zh, "好，請問是哪一間飯店？", "是 Grand Hyatt Taipei Executive Lounge，謝謝您。", false),
        ("ja", ja, "お車は何ですか？", "Renault Clio です。明日の朝八時にお願いします。", false),
        ("sl", sl, "Kateri avto imate?", "Renault Clio, prosim, jutri ob osmih zjutraj.", false),
        // They asked for English, or the AI never spoke the language planned for.
        ("zh-TW", zh, "請問可以講英文嗎？", "Of course, I would like to have flowers delivered tomorrow", false),
        ("zh-TW", "Hello, this is an AI assistant calling about the flowers.", "Hello.", "I would like to have flowers delivered tomorrow morning", false),
    ] {
        reset_refused_flags();
        let (root, store) = saved_errand("stray", false);
        let plan = CallLangPlan { opening: Some(l(held)), prompt_lang: Some(Lang::En), ..CallLangPlan::default() };
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(model_audio(400)), Step::Send(out_text(opening)), Step::Send(turn_complete())];
        s.push(Step::Send(in_text(theirs)));
        s.push(Step::Send(model_audio(300)));
        s.push(Step::Send(out_text(ai)));
        s.push(Step::Pause(500));
        s.push(Step::Send(turn_complete()));
        s.push(Step::Pause(300));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { server_vad: true, system: Some(follow_prompt()), lang_plan: plan, ..errand_opts(&store, "stray") });
        assert!(wait_until(|| fake.sent() >= 8).await, "{ai}");
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(notes_with(&fake, "a language nobody speaks on this call").len(), usize::from(stopped), "{held}: {ai}");
    }
}
