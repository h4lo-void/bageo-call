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

use super::*;
use std::cell::{Cell, RefCell};
use std::sync::Mutex as StdMutex;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// Where [`ws_url`] connects in tests; `None` = the real endpoint.
pub(super) static TEST_WS_BASE: StdMutex<Option<String>> = StdMutex::new(None);

type SendPlan = Vec<(&'static str, u32)>;
type SendLog = Vec<(String, bool)>;

thread_local! {
    /// Sends to fail, by label, and every label tried with whether it was let
    /// through. Per thread: a replay's session runs on its test's thread.
    static SENDS: RefCell<(SendPlan, SendLog)> = const { RefCell::new((Vec::new(), Vec::new())) };
    /// The owner cancelled an errand. The live flag has no public setter.
    static ERRAND_CANCEL: Cell<bool> = const { Cell::new(false) };
}

/// [`run_session`] asks on an errand: true = the owner cancelled it.
pub(super) fn errand_cancel_forced() -> bool {
    ERRAND_CANCEL.with(|c| c.get())
}

fn force_errand_cancel(on: bool) {
    ERRAND_CANCEL.with(|c| c.set(on));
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

/// One replay at a time: [`TEST_WS_BASE`] and the refused-declaration flags
/// are process-wide.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const SYS: &str = "REPLAY-SYS";
const WAIT: Duration = Duration::from_secs(15);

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
    Pause(u64),
    /// A close frame.
    Close,
    /// The socket goes away without a close frame.
    Drop,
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
    conns: Arc<StdMutex<Vec<JoinHandle<()>>>>,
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
        let conns: Arc<StdMutex<Vec<JoinHandle<()>>>> = Arc::default();
        let (g, a, at, cs) = (got.clone(), accepted.clone(), accepted_at.clone(), conns.clone());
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
                let Ok(ws) = tokio_tungstenite::accept_async(sock).await else { return };
                at.lock().unwrap().push(tokio::time::Instant::now());
                a.fetch_add(1, Ordering::Relaxed);
                let g = g.clone();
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
                                let _ = tx.send(WsMessage::Text(v.to_string().into())).await;
                            }
                            Step::Await(kind, n) => {
                                wait_until(|| count(&g, conn, kind) >= n).await;
                            }
                            Step::Pause(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
                            Step::Close => {
                                let _ = tx.send(WsMessage::Close(None)).await;
                            }
                            Step::Drop => {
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
        Fake { got, accepted, accepted_at, conns, server }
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
        force_errand_cancel(false);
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
}

impl Default for Opts {
    fn default() -> Self {
        Opts { persona: false, audio_open: true, callback: false, opened_ago: None, appointments: None, errand: None, stall: None }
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
        let task = {
            let (cancel, audio_open, audio_opened_at, setup_ready, force_hangup) =
                (cancel.clone(), audio_open.clone(), audio_opened_at.clone(), setup_ready.clone(), force_hangup.clone());
            let (delivered_cb, downlink_cb) = (delivered.clone(), downlink.clone());
            let play_head = play_head.clone();
            tokio::spawn(async move {
                run_session(
                    "replay-key",
                    "",
                    SYS,
                    16_000,
                    up_rx,
                    // The media side: every byte handed over counts as delivered.
                    move |pcm: Vec<u8>| {
                        delivered_cb.fetch_add(pcm.len() as u64, Ordering::Relaxed);
                        downlink_cb.fetch_add(pcm.len() as u64, Ordering::Relaxed);
                    },
                    cancel,
                    "replay-serial",
                    None,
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
                    false,
                    Arc::new(AtomicBool::new(false)),
                    "",
                    Box::new(|| false),
                    o.appointments,
                    CallLangPlan::default(),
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
fn declared(setup: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for tool in setup.pointer("/setup/tools").and_then(Value::as_array).into_iter().flatten() {
        for f in tool.get("functionDeclarations").and_then(Value::as_array).into_iter().flatten() {
            let name = f.get("name").and_then(Value::as_str).unwrap_or("?");
            match f.get("behavior").and_then(Value::as_str) {
                Some(b) => out.push(format!("{name}:{b}")),
                None => out.push(name.to_string()),
            }
        }
    }
    out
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
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    report("e05", &fake, &r, force);
    let ccs = fake.of(0, "clientContent");
    assert_eq!(fake.kinds(0), kinds(&["setup", "clientContent", "clientContent"]));
    assert_eq!(ccs[0], ccs[1], "the retry is the same opening");
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.starts_with("gemini first delivered audio timeout after retry"), "{e}");
    assert!(took >= FIRST_DELIVERY_TIMEOUT, "fails at the window's end: {took:?}");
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

fn appt_session() -> crate::appointments::ApptSession {
    let mut rt = crate::settings_store::RuntimeSettings::from_base(&crate::config::Settings::from_env());
    rt.appointment_mode = "confirm".into();
    crate::appointments::ApptSession::for_call(&rt, "0912345678").unwrap()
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
    let fam = live_family(DEFAULT_MODEL);
    assert_eq!(errand.pointer("/setup/tools").unwrap(), &crate::errands::tool_declarations(fam.explicit_blocking(), false));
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
        json!({ "start": "2030-01-15T10:00:00", "minutes": 30, "title": "Haircut", "caller_name": "Alex" }),
        Opts { persona: true, appointments: Some(appt_session()), ..Opts::default() },
    )
    .await;
    // A time years ahead: refused (start_too_far); after the answer goes a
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

/// Doubt (9809–9824 with 8547–8553): a goAway would be ignored once a stall
/// switch is already due (`rotate_due` is set only while it is still empty).
/// What `main` does first: force-start stalling switches at the first pause,
/// before that goAway can arrive. Locked as that, not as the ignore branch.
#[tokio::test]
async fn replay_q2_go_away_after_a_stall_switch_is_due_is_ignored() {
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
    // Talking from the first moment: no quiet pause to switch at, so only the
    // 8 s already scheduled can switch. A goAway of 3 s would be sooner if taken.
    call.say(caller_turn(12_000));
    assert!(wait_until(|| fake.connections() == 2).await, "the switch happens");
    let gap = fake.connected_after(1);
    let (r, force) = call.hang_up().await;
    report("q2_go_away", &fake, &r, force);
    eprintln!("REPLAY q2_go_away switch_after={gap:?}");
    assert!(gap < Duration::from_secs(2), "switched at the first pause, not after the goAway: {gap:?}");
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

fn errand_opts(store: &Arc<crate::errands::ErrandStore>, id: &str) -> Opts {
    // Not a call-back here: a call-back sends no opening, and these exits do not
    // read that flag. Production errands are call-backs; the branches under test are the same.
    Opts { persona: true, errand: Some(store.attach_call(id, "")), ..Opts::default() }
}

/// Setup is in, no model audio yet (a carrier line only counts before the AI spoke).
fn errand_heard(text: &str) -> Vec<Step> {
    vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1), Step::Send(in_text(text))]
}

/// E11 (8394): the owner cancels an errand under way. Goodbye, hangup asked,
/// playout not waited (the break does not call `let_the_phone_finish`).
#[tokio::test]
async fn replay_e11_errand_cancelled_by_owner_is_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let root = std::env::temp_dir().join(format!("bageo-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory());
    let fake = Fake::start(vec![opened()]).await;
    let call = Call::start(errand_opts(&store, "replay-errand"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    let t0 = tokio::time::Instant::now();
    force_errand_cancel(true);
    let (r, force) = call.end().await;
    let took = t0.elapsed();
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_cancel", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Goodbye);
    assert!(force);
    assert!(took < Duration::from_secs(2), "no playout wait: {took:?}");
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
    let (r, force) = call.end().await;
    let _ = std::fs::remove_dir_all(&root);
    report("e11_errand_carrier", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::IvrHangup);
    assert!(force);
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
    let t0 = tokio::time::Instant::now();
    let (r, force) = call.end_within(Duration::from_secs(LIVE_MAX_SECS) + Duration::from_secs(10)).await;
    let took = t0.elapsed();
    report("e11_max_duration", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::MaxDuration);
    assert!(force);
    let cap = Duration::from_secs(LIVE_MAX_SECS);
    assert!(took + Duration::from_secs(2) >= cap + hold && took < cap + HANGUP_PLAYOUT_MAX + Duration::from_secs(2), "{took:?}");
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
    s.push(Step::Pause(400));
    s.push(Step::Send(in_text("What time do you open tomorrow?")));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await);
    call.say(caller_turn(600));
    assert!(wait_until(|| fake.count(0, "realtimeInput.activityEnd") == 1).await);
    tokio::time::sleep(PERSONA_BYE_SILENCE + Duration::from_secs(2)).await;
    assert!(!call.task.is_finished(), "the goodbye was taken back");
    let (r, force) = call.hang_up().await;
    report("e12_withdraw_bye", &fake, &r, force);
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}

// ------------------------------------------------------------ E10 the rest

/// E10: propose_appointment kept, and the model had already spoken. SILENT.
#[tokio::test]
async fn replay_e10_propose_appointment_kept_is_silent() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let start = "2026-12-15T10:00:00";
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
    let first = &answers[0]["toolResponse"]["functionResponses"][0];
    let second = &answers[1]["toolResponse"]["functionResponses"][0];
    eprintln!("REPLAY e10_propose_silent first={first} second={second}");
    assert_eq!(first["response"]["error"], "confirm_first", "{first}");
    assert_eq!(first["scheduling"], "WHEN_IDLE");
    assert_eq!(second["response"]["status"], "pending_owner_confirmation", "{second}");
    assert_eq!(second["scheduling"], "SILENT", "{second}");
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
    let f = &resp["toolResponse"]["functionResponses"][0];
    assert!(asked.contains("7 pm"), "{asked}");
    assert_eq!(f["response"]["sent"], true, "{f}");
    assert!(f.get("scheduling").is_none(), "{f}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    assert!(!force);
}
