// The errand card before dialing, driven in the real page (run_card_tests.py).
// Checklist cases are gone. These cover the summary card both pages still show.
// Numbers and names are made up.
(async () => {
  const out = [];
  const errors = [];
  window.addEventListener("error", (e) => errors.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => errors.push("rejection " + String((e.reason && (e.reason.stack || e.reason.message)) || e.reason)));
  let passed = 0;
  let failed = 0;
  const check = (name, cond, detail) => {
    if (cond) { passed++; out.push("ok   " + name); } else { failed++; out.push("FAIL " + name + " :: " + JSON.stringify(detail === undefined ? null : detail)); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const defer = () => { let resolve; const promise = new Promise((r) => { resolve = r; }); return { promise, resolve }; };
  const posts = () => T.calls.filter((c) => c[0] === "errands").map((c) => c[1]);
  const input = (id, v) => { const el = typeof id === "string" ? $(id) : id; el.value = v; el.dispatchEvent(new Event("input", { bubbles: true })); };
  const ok = (data) => ({ status: 200, data });
  const T = window.__T;
  async function reset() {
    if (typeof setLang === "function" && lang !== "en") setLang("en");
    if (typeof erPreHide === "function") erPreHide(false);
    if (typeof erResetForm === "function") erResetForm();
    if (typeof erFormErr === "function") erFormErr("");
    else if ($("erErr")) { $("erErr").textContent = ""; $("erErr").hidden = true; }
    T.pre = null;
    T.post = null;
    await sleep(800);
    T.calls.length = 0;
  }
  async function start(number, task, pre) {
    T.pre = typeof pre === "function" ? pre : () => ok(pre);
    input("erTo", number);
    input("erTask", task);
    $("erForm").requestSubmit();
    await sleep(30);
  }
  async function run(name, fn) {
    try { await fn(); } catch (e) { check(name + " threw", false, String((e && e.stack) || e)); }
  }

  await sleep(300);
  if (typeof showView === "function") showView("errands");
  await sleep(100);

  await run("model unreachable", async () => {
    await reset();
    T.pre = () => ({ status: 503, data: { ok: false, error: "model_unreachable", code: "model_unreachable" } });
    input("erTo", "000001");
    input("erTask", "Ask the shop");
    $("erForm").requestSubmit();
    await sleep(40);
    check("model down: says so, nothing sent", $("erErr").textContent === t("er_err_model_unreachable") && posts().length === 0 && !$("erGo").disabled, $("erErr").textContent);
    const brief = { public_task: "Ask if they are open", allowed_actions: [], unresolved: [] };
    T.pre = () => ok({ ok: true, missing: [], optional: [], brief });
    $("erForm").requestSubmit();
    await sleep(40);
    check("model down: a later try shows the brief", !$("erBrief").hidden && $("erErr").textContent === "", $("erErr").textContent);
  });

  await run("universal brief", async () => {
    await reset();
    const brief = {
      public_task: "Ask if it can be fixed today",
      allowed_actions: ["Fix it today under 2000"],
      unresolved: ["A new price"],
    };
    await start("000009", "Ask the shop", { ok: true, missing: [], optional: [], brief, ai_may_decide: true, checklist: { spec: "shop.ask" } });
    check("brief: no kind menu, brief shows", !$("erPreKind") && !$("erBrief").hidden && $("erBriefTask").value === brief.public_task, {
      kind: !!$("erPreKind"), brief: $("erBrief").hidden, task: $("erBriefTask").value,
    });
    check("brief: a leftover checklist is ignored", erPre && erPre.brief && !erPre.checklist, erPre && erPre.checklist);
    check("brief: ask-only hidden while a decision is listed", $("erBriefOnly").hidden);
    $("erBriefMay").value = "";
    $("erBriefMay").dispatchEvent(new Event("input", { bubbles: true }));
    check("brief: ask-only shows when nothing may be decided", !$("erBriefOnly").hidden && $("erBriefOnly").textContent === t("er_brief_ask_only"));
    $("erBriefMay").value = "Fix it today under 2000\nOnly if free";
    const held = defer();
    T.post = () => held.promise;
    const before = posts().length;
    $("erPreOk").click();
    await sleep(20);
    const sent = posts()[posts().length - 1];
    check("brief: one post carries the brief and a key", posts().length === before + 1 && sent && sent.brief && sent.brief.public_task === brief.public_task && sent.brief.allowed_actions.join("|") === "Fix it today under 2000|Only if free" && !("spec" in sent) && !("legacy" in sent) && typeof sent.idempotency_key === "string" && sent.idempotency_key.length > 8, sent);
    $("erPreOk").click();
    await sleep(20);
    check("brief: a second click does not dial again", posts().length === before + 1, posts().length);
    held.resolve(ok({ ok: true, errand: { id: "synth-brief", status: "queued", number: "000009", name: "", task: "Ask the shop" } }));
    await sleep(30);
  });

  await run("the AI asks first", async () => {
    for (const [asks_first, key] of [[true, "er_brief_asks_first"], [false, "er_brief_ask_only"]]) {
      await reset();
      const brief = { public_task: "Order two boxes", asks_first, unresolved: [] };
      await start("000011", "Order two boxes, you decide", { ok: true, missing: [], optional: [], brief, ai_may_decide: false });
      check("asks first: no box to let it decide", $("erBriefMayRow").hidden && !$("erBrief").hidden);
      check("asks first: the card says so " + asks_first, !$("erBriefOnly").hidden && $("erBriefOnly").textContent === t(key), $("erBriefOnly").textContent);
      $("erBriefMay").value = "Order at any price";
      T.post = () => ok({ ok: true, errand: { id: "synth-first-" + asks_first, status: "queued", number: "000011", name: "", task: "Order two boxes" } });
      $("erPreOk").click();
      await sleep(30);
      const sent = posts()[posts().length - 1];
      check("asks first: nothing typed there is sent", sent && sent.brief && !("allowed_actions" in sent.brief), sent);
    }
  });

  await run("universal brief with a gap", async () => {
    await reset();
    const PHONE = { key: "phone", item: "phone", type: "phone", question: "Callback number?" };
    const brief = { public_task: "Ask if they deliver on Sunday", allowed_actions: [], unresolved: [] };
    await start("000010", "Ask the shop about Sunday", { ok: true, missing: [PHONE], optional: [], note: "One detail first", brief });
    check("brief gap: the brief shows", !$("erBrief").hidden && $("erBriefTask").value === brief.public_task, {
      brief: $("erBrief").hidden, task: $("erBriefTask").value,
    });
    const asked = Array.from($("erPreList").querySelectorAll("input"));
    const labels = Array.from($("erPreList").querySelectorAll("label")).map((l) => l.textContent);
    check("brief gap: the missing number is asked once", asked.length === 1 && asked[0].id === "erPre_phone" && labels.filter((l) => l === "Callback number?").length === 1, { ids: asked.map((i) => i.id), labels });
    check("brief gap: the note shows", !$("erPreNote").hidden && $("erPreNoteT").textContent === "One detail first", $("erPreNoteT").textContent);
    check("brief gap: no private popup", !$("erPrePop"));
    input("erPre_phone", "+1 555 0100");
    T.post = () => ok({ ok: true, errand: { id: "synth-gap", status: "queued", number: "000010", name: "", task: "Ask the shop about Sunday" } });
    const before = posts().length;
    $("erPreOk").click();
    await sleep(30);
    const sent = posts()[posts().length - 1];
    check("brief gap: one post carries the brief and the answer", posts().length === before + 1 && sent && sent.brief && sent.brief.public_task === brief.public_task && sent.answers && sent.answers.phone === "+1 555 0100" && !("spec" in sent), sent);
  });

  await run("stale", async () => {
    await reset();
    const brief = { public_task: "Book a table", allowed_actions: [], unresolved: [] };
    await start("000001", "Book a table", { ok: true, missing: [], optional: [], brief });
    check("stale: card is up", !$("erPre").hidden);
    input("erTask", "Book a table for three");
    check("stale: card gone at once", !erPre && $("erPre").hidden);
  });

  try { await reset(); } catch (e) { check("final reset", false, String((e && e.stack) || e)); }
  check("no page errors", errors.length === 0, errors);
  out.push("DONE " + passed + " passed, " + failed + " failed");
  const pre = document.createElement("pre");
  pre.id = "cardTestOut";
  pre.textContent = out.join("\n");
  document.body.append(pre);
})().catch((e) => {
  const pre = document.createElement("pre");
  pre.id = "cardTestOut";
  pre.textContent = "FAIL suite :: " + String((e && e.stack) || e) + "\nDONE 0 passed, 1 failed";
  document.body.append(pre);
});
