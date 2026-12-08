//! Event replay for [`run_session`]: a fake Live server on 127.0.0.1 answers
//! from a fixed script, keeps every message the session sends, and the tests
//! lock what goes out, in what order, how the session ends and whether it asks
//! for the hangup. No key, no network. The expected values are what `main`
//! does today.
//!
//! The clock is the real one (tokio's `test-util` is not enabled for this
//! crate): each script waits for the session's messages before it answers, so
//! only the session's own timeouts take time.

use super::*;
use std::sync::Mutex as StdMutex;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// Where [`ws_url`] connects in tests; `None` = the real endpoint.
pub(super) static TEST_WS_BASE: StdMutex<Option<String>> = StdMutex::new(None);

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
        let (g, a) = (got.clone(), accepted.clone());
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
                a.fetch_add(1, Ordering::Relaxed);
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
            }
        });
        Fake { got, accepted, server }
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
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.server.abort();
        *TEST_WS_BASE.lock().unwrap() = None;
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
}

impl Default for Opts {
    fn default() -> Self {
        Opts { persona: false, audio_open: true, callback: false, opened_ago: None, appointments: None, errand: None }
    }
}

struct Call {
    cancel: Arc<AtomicBool>,
    audio_open: Arc<AtomicBool>,
    audio_opened_at: Arc<StdMutex<Option<tokio::time::Instant>>>,
    setup_ready: Arc<AtomicBool>,
    force_hangup: Arc<AtomicBool>,
    downlink: Arc<AtomicU64>,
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
        let task = {
            let (cancel, audio_open, audio_opened_at, setup_ready, force_hangup) =
                (cancel.clone(), audio_open.clone(), audio_opened_at.clone(), setup_ready.clone(), force_hangup.clone());
            let (delivered_cb, downlink_cb) = (delivered.clone(), downlink.clone());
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
                    DownlinkPlayHead::new(),
                    o.persona,
                    300,
                    None,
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
        Call { cancel, audio_open, audio_opened_at, setup_ready, force_hangup, downlink, uplink: Some(up_tx), task }
    }

    fn open_audio(&self) {
        *self.audio_opened_at.lock().unwrap() = Some(tokio::time::Instant::now());
        self.audio_open.store(true, Ordering::Relaxed);
    }

    async fn end(self) -> (Result<SessionEndReason>, bool) {
        let force = self.force_hangup.clone();
        let _keep_uplink = self.uplink;
        let r = tokio::time::timeout(Duration::from_secs(30), self.task)
            .await
            .expect("the session ends")
            .expect("the session task does not panic");
        (r, force.load(Ordering::Relaxed))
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

fn report(name: &str, fake: &Fake, r: &Result<SessionEndReason>, force: bool) {
    eprintln!(
        "REPLAY {name} conns={} kinds={:?} end={} force_hangup={force}",
        fake.connections(),
        (0..fake.connections() as usize).map(|c| fake.kinds(c)).collect::<Vec<_>>(),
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
