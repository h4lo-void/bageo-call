// The errand card before dialing, driven in the real page (run_card_tests.py).
// Each case is a reported failure replayed, with the normal path beside it.
// Numbers, names and the id are made up.
// Both pages run these cases (--page selects calls.html or standalone.html).
// The phone page has no scheduled call and no computer phone list; those are not cases here.
// A case that needs a control this page does not have is skipped with the reason.
(async () => {
  const T = window.__T;
  const out = [];
  const errors = [];
  window.addEventListener("error", (e) => errors.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => errors.push("rejection " + String((e.reason && (e.reason.stack || e.reason.message)) || e.reason)));
  let passed = 0;
  let failed = 0;
  const check = (name, cond, detail) => {
    if (cond) { passed++; out.push("ok   " + name); } else { failed++; out.push("FAIL " + name + " :: " + JSON.stringify(detail === undefined ? null : detail)); }
  };
  // A case this page cannot run. Printed, not failed. The phone page runs every case below:
  // it has the same card, and these cases do not use a scheduled call or a computer phone list.
  const skip = (name, why) => { out.push("SKIP " + name + " :: " + why); };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const defer = () => { let resolve; const promise = new Promise((r) => { resolve = r; }); return { promise, resolve }; };
  // A dialog's close event waits for the next frame, which comes in real time, not in the
  // virtual time sleep() uses. Keep the page busy with messages (no timers) until it comes.
  const nextEvent = (target, type) => new Promise((resolve) => {
    let done = false;
    target.addEventListener(type, () => { done = true; }, { once: true });
    const ch = new MessageChannel();
    let n = 0;
    ch.port1.onmessage = () => {
      if (done || ++n > 2000000) { ch.port1.close(); resolve(done); return; }
      ch.port2.postMessage(0);
    };
    ch.port2.postMessage(0);
  });
  const posts = () => T.calls.filter((c) => c[0] === "errands").map((c) => c[1]);
  const pres = () => T.calls.filter((c) => c[0] === "preflight").map((c) => c[1]);
  const input = (id, v) => { const el = typeof id === "string" ? $(id) : id; el.value = v; el.dispatchEvent(new Event("input", { bubbles: true })); };
  const ok = (data) => ({ status: 200, data });
  const refuse = (code, extra) => ({ status: 400, data: Object.assign({ ok: false, error: code, code }, extra || {}) });
  const LABELS = {
    en: { "clinic.book": "Clinic · Book", "clinic.ask": "Clinic · Ask", "clinic.cancel": "Clinic · Cancel", "restaurant.book": "Restaurant · Book", "restaurant.cancel": "Restaurant · Cancel" },
    "zh-TW": { "clinic.book": "診所・預約", "clinic.ask": "診所・詢問", "clinic.cancel": "診所・取消", "restaurant.book": "餐廳・訂位", "restaurant.cancel": "餐廳・取消" },
  };
  const label = (spec) => (LABELS[lang] || LABELS.en)[spec] || spec;
  const card = (spec, o) => {
    o = o || {};
    const choices = (o.choices || ["clinic.book", "clinic.ask", "restaurant.book", "restaurant.cancel"]).map((s) => ({ spec: s, label: label(s) }));
    return {
      ok: true, kind: "booking", type: spec.split(".")[0], note: "", remind: false,
      missing: o.missing || [], optional: o.optional || [],
      checklist: {
        spec, sure: o.sure !== false, label: label(spec), choices,
        popup: (o.popup || []).map((item) => ({ item, label: item })),
        warn: o.warn || [], time_choices: o.times || [],
      },
    };
  };
  const NAME = { key: "name", item: "name", type: "text", question: "Name?" };
  const ANSWER = { key: "answer_1", item: "answer_1", type: "text", question: "What to ask?" };
  const REF = { key: "reference_no", item: "reference_no", type: "ref", question: "Booking number?" };
  const TIMES = [{ item: "time", candidates: ["07:00", "19:00"] }];
  const kindText = () => $("erPreKind").textContent;
  const kindOption = (text) => Array.from($("erPreKindList").querySelectorAll("button")).find((b) => b.textContent === text);
  const timeButton = (v) => Array.from($("erPreTime").querySelectorAll("button")).find((b) => b.textContent === v);
  const pickKind = async (text) => { $("erPreKind").click(); const b = kindOption(text); if (b) b.click(); await sleep(30); return !!b; };
  const popupFill = (item, v) => { input("erPrePop_" + item, v); $("erPrePopOk").click(); };
  async function reset() {
    // Wait for each close event here, so none lands in the next case.
    for (const d of document.querySelectorAll("dialog[open]")) {
      const closed = nextEvent(d, "close");
      d.close();
      await closed;
    }
    if (lang !== "en") setLang("en");
    if (typeof erPreHide === "function") erPreHide(false);
    if (typeof erResetForm === "function") erResetForm();
    if (typeof erFormErr === "function") erFormErr("");
    else if ($("erErr")) { $("erErr").textContent = ""; $("erErr").hidden = true; }
    T.pre = null;
    T.post = null;
    T.tr = null;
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
  if (typeof showView !== "function") skip("showView", "this page has no showView; cases still run against the card it does have");
  else showView("errands");
  await sleep(100);

  // P0: the number changes while the create request is out; the refusal for another country comes back.
  await run("abroad", async () => {
    await reset();
    await start("+12025550123", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    check("abroad: popup opens", $("erPrePop").open);
    popupFill("id_number", "SYNTH-ID");
    const p = defer();
    T.post = () => p.promise;
    $("erPreGo").click();
    await sleep(10);
    check("abroad: card held while sending", $("erPreGo").disabled && $("erPreKind").disabled);
    input("erTo", "+12025550124");
    p.resolve(refuse("sim_other_country", { sim_country: "TW", number_country: "US" }));
    await sleep(50);
    check("abroad after a new number: no confirmation", !$("dlg").open);
    check("abroad after a new number: nothing sent again", posts().length === 1, posts());
    check("abroad after a new number: says it changed", $("erErr").textContent === t("er_err_stale"), $("erErr").textContent);
    check("abroad after a new number: the id is gone", !erPre || !Object.keys(erPre.popupAnswers || {}).length);
  });
  await run("abroad control", async () => {
    await reset();
    await start("+12025550123", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    popupFill("id_number", "SYNTH-ID");
    let n = 0;
    T.post = () => (n++ === 0 ? refuse("sim_other_country", { sim_country: "TW", number_country: "US" }) : ok({ ok: true }));
    $("erPreGo").click();
    await sleep(50);
    check("abroad control: asks to confirm", $("dlg").open);
    $("dlgOk").click();
    await sleep(50);
    const b = posts();
    check("abroad control: sent twice", b.length === 2, b);
    check("abroad control: same number, id, kind, confirmed", b[1] && b[1].number === "+12025550123" && b[1].abroad_ok === true && b[1].spec === "clinic.book" && b[1].answers && b[1].answers.id_number === "SYNTH-ID", b[1]);
  });

  // P1: the language changes and the kind is read again; a private value stays only with its kind.
  await run("relang same kind", async () => {
    await reset();
    await start("000001", "Book a clinic visit", (req) => ok(card(req.spec || "clinic.book", { sure: !!req.spec, popup: ["id_number"] })));
    popupFill("id_number", "SYNTH-ID");
    setLang("zh-TW");
    await sleep(50);
    const last = pres()[pres().length - 1];
    check("relang: asks for the kind shown, in the new language", last && last.spec === "clinic.book" && last.lang === "zh-TW", last);
    check("relang: kind in the new language", kindText() === "診所・預約", kindText());
    check("relang: no popup again", !$("erPrePop").open);
    $("erPreGo").click();
    await sleep(50);
    const b = posts()[0];
    check("relang: id kept with its kind, unsure kind not sent", b && b.answers && b.answers.id_number === "SYNTH-ID" && !("spec" in b), b);
  });
  await run("relang other kind", async () => {
    await reset();
    await start("000001", "Book a clinic visit", (req) => ok(req.lang === "zh-TW" ? card("clinic.ask", { sure: false, missing: [ANSWER] }) : card("clinic.book", { sure: false, popup: ["id_number"] })));
    popupFill("id_number", "SYNTH-ID");
    setLang("zh-TW");
    await sleep(50);
    check("relang to ask: the card is ask", erPre && erPre.spec === "clinic.ask" && !!$("erPre_answer_1"), erPre && erPre.spec);
    check("relang to ask: id cleared", erPre && !Object.keys(erPre.popupAnswers).length);
    $("erPreGo").click();
    await sleep(50);
    const b = posts()[0];
    check("relang to ask: no id sent", b && !(b.answers && "id_number" in b.answers), b);
  });
  await run("relang other kind with popup", async () => {
    await reset();
    await start("000001", "Book a clinic visit", (req) => ok(req.lang === "zh-TW" ? card("clinic.cancel", { sure: false, missing: [REF], popup: ["id_number"] }) : card("clinic.book", { sure: false, popup: ["id_number"] })));
    popupFill("id_number", "SYNTH-ID");
    setLang("zh-TW");
    await sleep(50);
    check("relang to cancel: popup asks again, empty", $("erPrePop").open && $("erPrePop_id_number").value === "", $("erPrePop").open);
    $("erPrePopSkip").click();
    input("erPre_reference_no", "R1");
    $("erPreOk").click();
    await sleep(50);
    const b = posts()[0];
    check("relang to cancel: id not sent", b && !(b.answers && "id_number" in b.answers) && b.answers.reference_no === "R1", b);
  });
  await run("relang picked", async () => {
    await reset();
    await start("000001", "Ask the clinic", (req) => ok(card(req.spec || "clinic.ask", { sure: true, missing: req.spec === "clinic.book" ? [NAME] : [ANSWER] })));
    await pickKind("Clinic · Book");
    check("pick: clinic.book shown", erPre && erPre.spec === "clinic.book" && erPre.picked, erPre && erPre.spec);
    input("erPre_name", "Lee");
    $("erPreKind").click();
    $("erPreOpt").open = true;
    setLang("zh-TW");
    await sleep(50);
    check("relang picked: label in the new language", kindText() === "診所・預約", kindText());
    check("relang picked: kinds stay open", !$("erPreKindList").hidden && $("erPreKind").getAttribute("aria-expanded") === "true");
    check("relang picked: answer kept", $("erPre_name") && $("erPre_name").value === "Lee");
    $("erPreOk").click();
    await sleep(50);
    const b = posts()[0];
    check("relang picked: picked kind sent", b && b.spec === "clinic.book" && b.answers.name === "Lee", b);
  });

  // P1: a late check from typing does not overwrite "Other" or a kind the owner picked.
  await run("late auto", async () => {
    await reset();
    const first = defer();
    let n = 0;
    T.pre = () => (n++ === 0 ? first.promise : ok(card("restaurant.book", { sure: false, missing: [NAME] })));
    input("erTo", "000001");
    input("erTask", "Please book a table");
    await sleep(750);
    check("late auto: the typing check is out", n === 1, n);
    $("erForm").requestSubmit();
    await sleep(30);
    await pickKind(t("er_pre_other"));
    first.resolve(ok(card("restaurant.book", { sure: true, missing: [NAME] })));
    await sleep(50);
    check("late auto: still Other", erPre && erPre.legacy && kindText() === t("er_pre_other"), kindText());
    $("erPreGo").click();
    await sleep(50);
    const b = posts()[0];
    check("late auto: original errand sent", b && b.legacy === true && !("spec" in b) && !("answers" in b), b);
  });
  await run("other control", async () => {
    await reset();
    await start("000001", "Please book a table", card("restaurant.book", { sure: false, missing: [NAME] }));
    await pickKind(t("er_pre_other"));
    $("erPreGo").click();
    await sleep(50);
    const b = posts()[0];
    check("other control: legacy only", b && b.legacy === true && !("spec" in b), b);
  });

  // P1: the language changes while a time and an answer are open; nothing can change until it is back.
  await run("relang hold", async () => {
    await reset();
    const later = defer();
    await start("000001", "Book a table", (req) => (req.lang === "zh-TW" ? later.promise : ok(card("restaurant.book", { missing: [NAME], times: TIMES }))));
    timeButton("19:00").click();
    input("erPre_name", "Lee");
    setLang("zh-TW");
    await sleep(10);
    const b07 = timeButton("07:00");
    check("relang hold: time, answer and buttons held", b07.disabled && $("erPre_name").disabled && $("erPreGo").disabled && $("erPreKind").disabled);
    b07.click();
    later.resolve(ok(card("restaurant.book", { missing: [NAME], times: TIMES })));
    await sleep(50);
    check("relang hold: kept 19:00 and Lee", erPre && erPre.times.time === "19:00" && $("erPre_name").value === "Lee" && !$("erPre_name").disabled, erPre && erPre.times);
    timeButton("07:00").click();
    input("erPre_name", "NEW");
    $("erPreOk").click();
    await sleep(50);
    const b = posts()[0];
    check("relang hold: sends what was picked after", b && b.answers.time === "07:00" && b.answers.name === "NEW", b);
  });

  // P1: changing the kind fails or times out: the card checked before stays.
  for (const mode of ["bad_spec", "timeout"]) {
    await run("kind fails " + mode, async () => {
      await reset();
      const held = defer();
      await start("000001", "Ask the clinic", (req) => (!req.spec ? ok(card("clinic.ask", { sure: true, missing: [ANSWER] })) : held.promise));
      input("erPre_answer_1", "Q1");
      $("erPreKind").click();
      kindOption("Clinic · Book").click();
      await sleep(10);
      check("kind " + mode + ": answers held while asking", $("erPre_answer_1").disabled && $("erPreOk").disabled);
      if (mode === "bad_spec") held.resolve(refuse("bad_spec"));
      await sleep(mode === "timeout" ? 3600 : 50);
      check("kind " + mode + ": card stays ask with its answer", erPre && erPre.spec === "clinic.ask" && $("erPre_answer_1").value === "Q1", erPre && erPre.spec);
      check("kind " + mode + ": says so, kinds open, focus on kind", $("erErr").textContent === t("er_err_bad_spec") && !$("erPreKindList").hidden && document.activeElement === $("erPreKind") && !$("erPreKind").disabled);
      $("erPreOk").click();
      await sleep(50);
      const b = posts()[0];
      check("kind " + mode + ": only the checked kind is sent", b && b.spec === "clinic.ask", b);
    });
  }
  await run("kind control", async () => {
    await reset();
    await start("000001", "Ask the clinic", (req) => ok(req.spec ? card(req.spec, { popup: ["id_number"], missing: [NAME] }) : card("clinic.ask", { sure: true, missing: [ANSWER] })));
    await pickKind("Clinic · Book");
    check("kind control: new card and an empty popup", erPre && erPre.spec === "clinic.book" && $("erPrePop").open && $("erPrePop_id_number").value === "");
    popupFill("id_number", "SYNTH-ID");
    input("erPre_name", "Lee");
    $("erPreOk").click();
    await sleep(50);
    const b = posts()[0];
    check("kind control: picked kind and its id sent", b && b.spec === "clinic.book" && b.answers.id_number === "SYNTH-ID" && b.answers.name === "Lee", b);
  });

  // P2: after a refusal of the kind, the kind button works again.
  for (const code of ["bad_spec", "spec_mismatch", "need_reference"]) {
    await run("refused " + code, async () => {
      await reset();
      await start("000001", "Book a table", card("restaurant.book", { missing: [NAME] }));
      T.post = () => refuse(code);
      input("erPre_name", "Lee");
      $("erPreOk").click();
      await sleep(50);
      const focus = code === "need_reference" ? "erPre_reference_no" : "erPreKind";
      check("refused " + code + ": kind enabled, focus " + focus, !$("erPreKind").disabled && document.activeElement && document.activeElement.id === focus, document.activeElement && document.activeElement.id);
      check("refused " + code + ": answer kept", $("erPre_name").value === "Lee");
      document.body.click();
      check("refused " + code + ": kinds close outside", $("erPreKindList").hidden);
      $("erPreKind").click();
      check("refused " + code + ": kinds open again", !$("erPreKindList").hidden);
    });
  }

  // P2: the card without a known kind is the card it always was.
  await run("old card", async () => {
    await reset();
    await start("000001", "Please help", { ok: true, type: "restaurant", missing: [{ key: "name", question: "Name?" }], optional: [{ key: "note", question: "Note?" }], note: "", remind: false });
    check("old card: layout as before", $("erPreOpt").tagName === "DIV" && $("erPre_name").getAttribute("maxlength") === "80" && !$("erPre").querySelector(".er-pre-len") && $("erPreKindBox").hidden);
    check("old card: focus on the first question", document.activeElement && document.activeElement.id === "erPre_name", document.activeElement && document.activeElement.id);
    input("erPre_name", "Lee");
    $("erPreOk").click();
    await sleep(50);
    const b = posts()[0];
    const want = { number: "000001", name: "", task: "Please help", identity: "assistant", redial: false, serial: "", place_type: "restaurant", answers: { name: "Lee" } };
    check("old card: same request as before", JSON.stringify(b) === JSON.stringify(want), b);
  });
  await run("old reminder", async () => {
    await reset();
    await start("000001", "Please help", { ok: true, type: "clinic", missing: [], optional: [{ key: "note", question: "Note?" }], note: "Bring a card", remind: true });
    check("old reminder: focus on the first field", document.activeElement && document.activeElement.id === "erPre_note", document.activeElement && document.activeElement.id);
    setLang("zh-TW");
    await sleep(30);
    check("old reminder: a new language asks again on the next start", $("erPre").hidden && !erPre);
  });
  await run("old abroad", async () => {
    await reset();
    await start("000001", "Please help", { ok: true, type: "restaurant", missing: [{ key: "name", question: "Name?" }], optional: [], note: "", remind: false });
    let n = 0;
    T.post = () => (n++ === 0 ? refuse("sim_other_country", { sim_country: "TW", number_country: "US" }) : ok({ ok: true }));
    input("erPre_name", "Lee");
    $("erPreOk").click();
    await sleep(50);
    $("dlgOk").click();
    await sleep(50);
    const b = posts()[1];
    check("old abroad: place and answers sent again", b && b.place_type === "restaurant" && b.answers.name === "Lee" && b.abroad_ok === true, b);
  });

  // P2: another number of the same contact drops the card at once.
  await run("contact number", async () => {
    await reset();
    T.pre = () => ok(card("clinic.book", { popup: ["id_number"] }));
    erChoose({ id: "c1", name: "Lee", phones: ["000001", "000002"] }, "000001");
    input("erTask", "Book a clinic visit");
    $("erForm").requestSubmit();
    await sleep(30);
    popupFill("id_number", "SYNTH-ID");
    const sel = $("erPick").querySelector("select");
    sel.value = "000002";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    check("contact number: card and id gone", !erPre && $("erPre").hidden);
  });

  // P2: a private value too long for the server is caught here, and can be fixed where it is.
  await run("long private", async () => {
    await reset();
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    const pop = $("erPrePop_id_number");
    input(pop, "a" + "\u0301".repeat(1280));
    check("long private: 1,281 characters in one letter is too long", $("erPrePopOk").disabled);
    input(pop, "e\u0301".repeat(80));
    check("long private: 80 letters with marks fit", !$("erPrePopOk").disabled);
    input(pop, "e\u0301".repeat(81));
    check("long private: 81 letters do not", $("erPrePopOk").disabled);
    popupFill("id_number", "SYNTH-ID-LONG");
    let n = 0;
    T.post = () => (n++ === 0 ? refuse("answer_too_long") : ok({ ok: true }));
    $("erPreGo").click();
    await sleep(50);
    check("long private: refused, popup again with the value", $("erPrePop").open && $("erPrePop_id_number").value === "SYNTH-ID-LONG");
    popupFill("id_number", "SYNTH-ID");
    $("erPreGo").click();
    await sleep(50);
    const b = posts()[1];
    check("long private: fixed value sent", b && b.answers.id_number === "SYNTH-ID", b);
  });
  await run("long answer", async () => {
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME] }));
    input("erPre_name", "a" + "\u0301".repeat(1280));
    $("erPreOk").click();
    await sleep(30);
    check("long answer: not sent", posts().length === 0 && $("erErr").textContent === t("er_err_answer_too_long"));
  });

  // The kind cannot be read: the error stays on the form, nothing is sent, and the button tries again.
  await run("model unreachable", async () => {
    await reset();
    const down = () => ({ status: 503, data: { ok: false, error: "model_unreachable", code: "model_unreachable" } });
    T.pre = down;
    input("erTo", "000001");
    input("erTask", "Book a table");
    $("erForm").requestSubmit();
    await sleep(40);
    check("model down: says so, nothing sent", $("erErr").textContent === t("er_err_model_unreachable") && posts().length === 0 && !$("erGo").disabled, $("erErr").textContent);
    T.pre = () => ok(card("restaurant.book", { missing: [NAME] }));
    $("erForm").requestSubmit();
    await sleep(40);
    check("model down: a later try shows the card", erPre && erPre.spec === "restaurant.book" && $("erErr").textContent === "", erPre && erPre.spec);
  });

  // rv392: typing again after the model was down must clear that error (erPreAuto).
  await run("rv392 auto clears", async () => {
    await reset();
    const down = () => ({ status: 503, data: { ok: false, error: "model_unreachable", code: "model_unreachable" } });
    T.pre = down;
    input("erTo", "000001");
    input("erTask", "Book a table");
    await sleep(900);
    check("rv392 auto shows error", $("erErr").textContent === t("er_err_model_unreachable") && !$("erGo").disabled && !posts().length, $("erErr").textContent);
    T.pre = () => ok(card("restaurant.book", { missing: [NAME] }));
    input("erTask", "Book a table for two");
    await sleep(900);
    check("rv392 auto success clears error", !!erPre && erPre.spec === "restaurant.book" && $("erErr").textContent === "", [erPre && erPre.spec, $("erErr").textContent]);
  });
  // rv392: a normal preflight with no card also clears the leftover model error.
  await run("rv392 plain clears", async () => {
    await reset();
    T.pre = () => ({ status: 503, data: { ok: false, error: "model_unreachable", code: "model_unreachable" } });
    input("erTo", "000001");
    input("erTask", "Book a table");
    await sleep(900);
    check("rv392 plain shows error", $("erErr").textContent === t("er_err_model_unreachable"), $("erErr").textContent);
    T.pre = () => ok({ ok: true, kind: "booking", type: "restaurant", note: "", remind: false, missing: [], optional: [] });
    input("erTask", "Ask the restaurant what time they open");
    await sleep(900);
    check("rv392 plain success clears error", $("erErr").textContent === "" && !erPre, [$("erErr").textContent, !!erPre]);
  });

  // Computer page. The same holes the phone page found, on this page's line list and card.
  // A page without that line list skips these; it is not a failure.
  const NOTE = { key: "note", item: "note", type: "text", question: "Note?" };
  const CONTACT = { key: "contact", item: "contact", type: "phone", question: "Number?" };
  const callsLine = () => !!$("erPhone") && typeof erRenderPhones === "function";
  const setConsoleLines = (list) => {
    const phones = [];
    const connected = [];
    const sims = {};
    for (const p of list) {
      if (!phones.some((x) => x.serial === p.serial)) {
        phones.push({ serial: p.serial, mode: p.mode || "ai", connected: true, model: "Synth" });
        connected.push(p.serial);
      }
      (sims[p.serial] = sims[p.serial] || []).push({
        sub_id: p.sub, effective_number: p.num, number: p.num, country: "US", carrier: "Test",
      });
    }
    devices = { phones, connected, sims, labels: {} };
    erPhonesSig = "";
    erRenderPhones();
  };

  // Confirming the private window while a language refetch is out must not lock the card.
  await run("relang popup unlocks", async () => {
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    check("relang popup: window open", $("erPrePop").open);
    setLang("zh-TW");
    await sleep(30);
    check("relang popup: refetch waiting, popup buttons held", !!(erPre && erPre.waiting) && $("erPrePopOk").disabled && $("erPrePopSkip").disabled, {
      waiting: erPre && erPre.waiting, okDis: $("erPrePopOk").disabled, skipDis: $("erPrePopSkip").disabled,
    });
    input("erPrePop_id_number", "SYNTH-ID");
    check("relang popup: a short value does not unlock confirm while waiting", $("erPrePopOk").disabled);
    const gen = erGen;
    erPrePopClose(true, false);
    check("relang popup: confirm during wait does not move the card", erGen === gen && $("erPrePop").open, { gen, after: erGen, open: $("erPrePop").open });
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const stuck = !!(erPre && erPre.waiting) || $("erPreOk").disabled || $("erPreGo").disabled || $("erPreNo").disabled || $("erPreKind").disabled || $("erPre").getAttribute("aria-busy") === "true";
    check("relang popup: not stuck, language applied", !stuck && kindText() === "診所・預約", {
      waiting: erPre && erPre.waiting, okDis: $("erPreOk").disabled, goDis: $("erPreGo").disabled,
      noDis: $("erPreNo").disabled, kindDis: $("erPreKind").disabled, ariaBusy: $("erPre").getAttribute("aria-busy"), kind: kindText(),
    });
  });
  // A generation change other than the popup must also drop that wait and unlock.
  await run("relang bump unlocks", async () => {
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    $("erPrePopSkip").click();
    setLang("zh-TW");
    await sleep(30);
    check("relang bump: waiting", !!(erPre && erPre.waiting));
    erBump();
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const stuck = !!(erPre && erPre.waiting) || $("erPreGo").disabled || $("erPreNo").disabled || $("erPre").getAttribute("aria-busy") === "true";
    check("relang bump: wait cleared and unlocked", !stuck, {
      waiting: erPre && erPre.waiting, goDis: $("erPreGo").disabled, noDis: $("erPreNo").disabled, ariaBusy: $("erPre").getAttribute("aria-busy"),
    });
  });
  // Unlocking must not make an overlong private value confirmable.
  await run("relang overlong stays blocked", async () => {
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    input("erPrePop_id_number", "x".repeat(85));
    const before = $("erPrePop_id_number").closest(".bfld").querySelector(".er-pre-len");
    check("relang overlong: blocked before", $("erPrePopOk").disabled && before && before.hidden === false);
    setLang("zh-TW");
    await sleep(30);
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const note = $("erPrePop_id_number") && $("erPrePop_id_number").closest(".bfld") && $("erPrePop_id_number").closest(".bfld").querySelector(".er-pre-len");
    check("relang overlong: still blocked after unlock", $("erPrePop").open && $("erPrePop_id_number").value.length === 85 && $("erPrePopOk").disabled && note && note.hidden === false, {
      open: $("erPrePop").open, len: $("erPrePop_id_number") && $("erPrePop_id_number").value.length, dis: $("erPrePopOk") && $("erPrePopOk").disabled, note: note && note.hidden,
    });
  });

  // The picked line disappearing, or no longer being a line, drops the card and the private value now.
  await run("gone line drops card", async () => {
    if (!callsLine()) {
      if (typeof skip === "function") skip("gone line drops card", "computer line list only");
      return;
    }
    await reset();
    setConsoleLines([{ serial: "synth-line", sub: 1, num: "+15555550101" }]);
    $("erPhone").value = "synth-line:1";
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    input("erPrePop_id_number", "SYNTH-ID");
    check("gone line: card and private open", !!erPre && $("erPrePop").open && $("erPrePop_id_number").value === "SYNTH-ID" && $("erPhone").value === "synth-line:1");
    setConsoleLines([]);
    check("gone line: card gone and private cleared now", !erPre && $("erPre").hidden && !$("erPrePop").open && !($("erPrePop_id_number") && $("erPrePop_id_number").value), {
      pre: !!erPre, hidden: $("erPre").hidden, pop: $("erPrePop").open, val: $("erPrePop_id_number") && $("erPrePop_id_number").value, phone: $("erPhone").value,
    });
  });
  await run("changed line drops card", async () => {
    if (!callsLine()) {
      if (typeof skip === "function") skip("changed line drops card", "computer line list only");
      return;
    }
    await reset();
    setConsoleLines([{ serial: "synth-line", sub: 1, num: "+15555550101" }]);
    $("erPhone").value = "synth-line:1";
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    input("erPrePop_id_number", "SYNTH-ID");
    setConsoleLines([{ serial: "synth-line", sub: 3, num: "+15555550103" }]);
    check("changed line: another line is not the one that was checked", !erPre && $("erPre").hidden && !$("erPrePop").open && $("erPhone").value !== "synth-line:1", {
      pre: !!erPre, hidden: $("erPre").hidden, pop: $("erPrePop").open, phone: $("erPhone").value,
    });
    setConsoleLines([{ serial: "synth-line", sub: 1, num: "+15555550101" }]);
    $("erPhone").value = "synth-line:1";
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    input("erPrePop_id_number", "SYNTH-ID");
    setConsoleLines([{ serial: "synth-line", sub: 1, num: "+15555550101", mode: "normal" }]);
    check("changed line: a normal line drops the card now", !erPre && $("erPre").hidden && !$("erPrePop").open && $("erPhone").value === "", {
      pre: !!erPre, hidden: $("erPre").hidden, pop: $("erPrePop").open, phone: $("erPhone").value,
    });
  });

  // An overlong answer inside the closed fold must open it, or the field cannot be seen.
  await run("overlong more opens", async () => {
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME], optional: [NOTE] }));
    const opt = $("erPreOpt");
    input("erPre_note", "x".repeat(85));
    opt.open = false;
    if (erPre) erPre.optOpen = false;
    $("erPreOk").click();
    await sleep(30);
    check("overlong more: fold opened and field focused, nothing sent", opt.open === true && document.activeElement && document.activeElement.id === "erPre_note" && posts().length === 0, {
      open: opt.open, active: document.activeElement && document.activeElement.id, posts: posts().length,
    });
  });
  // "Use this line's number" counts as an edit, and a redraw keeps the too-long mark.
  await run("line button length", async () => {
    if (!callsLine()) {
      if (typeof skip === "function") skip("line button length", "computer line list only");
      return;
    }
    await reset();
    setConsoleLines([{ serial: "synth-line", sub: 1, num: "+15555550101" }]);
    $("erPhone").value = "synth-line:1";
    await start("000001", "Book a table", card("restaurant.book", { missing: [CONTACT] }));
    const field = $("erPre_contact");
    const btn = field && field.parentElement && field.parentElement.querySelector("button");
    check("line button: present", !!btn && !!field);
    if (!btn) return;
    input(field, "x".repeat(75));
    const genBefore = erGen;
    btn.click();
    const note = field.closest(".bfld").querySelector(".er-pre-len");
    check("line button: bumps and marks too long", erGen === genBefore + 1 && note && note.hidden === false && field.value.length > 80, {
      genBefore, genAfter: erGen, hidden: note && note.hidden, len: field.value.length,
    });
  });
  await run("redraw keeps length", async () => {
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME], times: TIMES }));
    input("erPre_name", "x".repeat(85));
    const before = $("erPre_name").closest(".bfld").querySelector(".er-pre-len");
    check("redraw: mark shown before", before && before.hidden === false);
    timeButton("19:00").click();
    await sleep(20);
    const after = $("erPre_name").closest(".bfld").querySelector(".er-pre-len");
    check("redraw: mark kept after a time pick", after && after.hidden === false && $("erPre_name").value.length === 85, {
      hidden: after && after.hidden, len: $("erPre_name") && $("erPre_name").value.length,
    });
  });

  // close() may deliver its event after the window has been opened again (a fast
  // "too long" refusal does that). That late event must not wipe the new value.
  await run("pop close race", async () => {
    await reset();
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    input("erPrePop_id_number", "SYNTH-ID-LONG");
    $("erPrePopOk").click();
    erPrePopOpen(true);
    $("erPrePop").dispatchEvent(new Event("close"));
    await sleep(50);
    check("pop close race: reopened value kept", $("erPrePop").open && $("erPrePop_id_number") && $("erPrePop_id_number").value === "SYNTH-ID-LONG" && erPre && erPre.popupAnswers && erPre.popupAnswers.id_number === "SYNTH-ID-LONG", {
      open: $("erPrePop").open, val: $("erPrePop_id_number") && $("erPrePop_id_number").value, asked: erPre && erPre.popAsked, answers: erPre && erPre.popupAnswers,
    });
  });

  // The check while typing never places the call; pressing the button does.
  await run("typing never dials", async () => {
    await reset();
    T.pre = () => ok(card("restaurant.book", { sure: true }));
    input("erTo", "000001");
    input("erTask", "Book a table for two at 7pm");
    await sleep(900);
    check("typing never dials: checked, nothing sent, no card", pres().length === 1 && posts().length === 0 && $("erPre").hidden, T.calls);
    $("erForm").requestSubmit();
    await sleep(50);
    const b = posts()[0];
    check("typing never dials: the button sends, with the sure kind", b && b.spec === "restaurant.book", b);
  });

  // Which kind goes out: a sure read is sent, a guess is not, a cancel only when picked.
  await run("kind sent", async () => {
    await reset();
    await start("000001", "Cancel my table", card("restaurant.cancel", { sure: true, missing: [REF] }));
    input("erPre_reference_no", "R1");
    $("erPreOk").click();
    await sleep(50);
    check("kind sent: cancel not picked is not sent", posts()[0] && !("spec" in posts()[0]), posts()[0]);
    await reset();
    await start("000001", "Cancel my table", card("restaurant.cancel", { sure: true, missing: [REF] }));
    await pickKind("Restaurant · Cancel");
    input("erPre_reference_no", "R1");
    $("erPreOk").click();
    await sleep(50);
    check("kind sent: cancel picked is sent", posts()[0] && posts()[0].spec === "restaurant.cancel", posts()[0]);
  });

  // Phone page only. The computer page has no SIM list and no system back, and these
  // counters must not fail it: that page is not changed here.
  const phone = typeof window.__onBageoNativeState === "function" && typeof window.__bageoHandleBack === "function";
  const simCard = (id, num) => ({ sub_id: id, effective_number: num, number: num, country: "US", carrier: "Test" });
  const setSims = (list) => { window.__onBageoNativeState({ sims: list, serial: "synth-phone" }); };

  // P1: confirming the private popup while a language refetch is out must not lock the card.
  await run("phone: relang popup unlocks", async () => {
    if (!phone) { skip("phone: relang popup unlocks", "phone page only"); return; }
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    check("relang popup: window open", $("erPrePop").open);
    setLang("zh-TW");
    await sleep(30);
    check("relang popup: refetch waiting", !!(erPre && erPre.waiting));
    input("erPrePop_id_number", "SYNTH-ID");
    $("erPrePopOk").click();
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const stuck = !!(erPre && erPre.waiting) || $("erPreOk").disabled || $("erPreGo").disabled || $("erPreNo").disabled || $("erPreKind").disabled || $("erPre").getAttribute("aria-busy") === "true";
    check("relang popup: not stuck, language applied", !stuck && kindText() === "診所・預約", {
      waiting: erPre && erPre.waiting, okDis: $("erPreOk").disabled, goDis: $("erPreGo").disabled,
      noDis: $("erPreNo").disabled, kindDis: $("erPreKind").disabled, ariaBusy: $("erPre").getAttribute("aria-busy"), kind: kindText(),
    });
    hold.resolve(ok(card("clinic.book", { popup: ["id_number"] })));
  });
  // A generation change other than the popup must also drop that wait and unlock.
  await run("phone: relang bump unlocks", async () => {
    if (!phone) { skip("phone: relang bump unlocks", "phone page only"); return; }
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    $("erPrePopSkip").click();
    setLang("zh-TW");
    await sleep(30);
    check("relang bump: waiting", !!(erPre && erPre.waiting));
    erBump();
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const stuck = !!(erPre && erPre.waiting) || $("erPreGo").disabled || $("erPreNo").disabled || $("erPre").getAttribute("aria-busy") === "true";
    check("relang bump: wait cleared and unlocked", !stuck, {
      waiting: erPre && erPre.waiting, goDis: $("erPreGo").disabled, noDis: $("erPreNo").disabled, ariaBusy: $("erPre").getAttribute("aria-busy"),
    });
  });

  // P1: a SIM that is no longer in the phone must not be sent, and the card must go.
  await run("removed sim", async () => {
    if (!phone) { skip("removed sim", "phone page only"); return; }
    await reset();
    setSims([simCard(1, "+15555550101"), simCard(2, "+15555550102")]);
    $("erSimSel").value = "2";
    $("erSimSel").dispatchEvent(new Event("change", { bubbles: true }));
    await sleep(800);
    await start("000001", "Book a clinic visit", card("clinic.book", { missing: [NAME] }));
    check("removed sim: card opened on sim 2", !!(erPre && erPre.body && erPre.body.sub_id === 2), erPre && erPre.body);
    setSims([simCard(1, "+15555550101")]);
    check("removed sim: value cleared, field hidden, card gone", $("erSimSel").value === "" && $("erSimField").hidden && !erPre && $("erPre").hidden, {
      val: $("erSimSel").value, hidden: $("erSimField").hidden, pre: !!erPre,
    });
    $("erPreGo").click();
    await sleep(40);
    const sent = posts().filter((b) => b && b.sub_id === 2);
    const fresh = erCallBody(false);
    check("removed sim: sub_id 2 not sent, next body clean", sent.length === 0 && !(fresh && fresh.sub_id === 2), { sent, fresh });
  });
  await run("missing sim at send", async () => {
    if (!phone) { skip("missing sim at send", "phone page only"); return; }
    await reset();
    setSims([simCard(1, "+15555550101"), simCard(2, "+15555550102")]);
    $("erSimSel").value = "2";
    $("erSimSel").dispatchEvent(new Event("change", { bubbles: true }));
    await sleep(800);
    await start("000001", "Book a clinic visit", card("clinic.book", { missing: [NAME] }));
    native.sims = [simCard(1, "+15555550101")];
    $("erPreGo").click();
    await sleep(40);
    check("missing sim at send: not sent, card dropped", posts().every((b) => !b || b.sub_id !== 2) && !erPre, { posts: posts(), pre: !!erPre, err: $("erErr").textContent });
  });
  await run("swapped sim drops card", async () => {
    if (!phone) { skip("swapped sim drops card", "phone page only"); return; }
    await reset();
    setSims([simCard(1, "+15555550101"), simCard(2, "+15555550102")]);
    $("erSimSel").value = "2";
    $("erSimSel").dispatchEvent(new Event("change", { bubbles: true }));
    await sleep(800);
    await start("000001", "Book a clinic visit", card("clinic.book", { missing: [NAME] }));
    setSims([simCard(1, "+15555550101"), simCard(3, "+15555550103")]);
    check("swapped sim: card gone now, old line not kept", !erPre && $("erPre").hidden && $("erSimSel").value !== "2", {
      pre: !!erPre, hidden: $("erPre").hidden, val: $("erSimSel").value,
    });
  });

  // P2: the folded "more" row needs the same arrow as every other fold.
  await run("more options arrow", async () => {
    if (!phone) { skip("more options arrow", "phone page only"); return; }
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME], optional: [NOTE] }));
    const opt = $("erPreOpt");
    const icon = opt && opt.querySelector("summary svg.ic");
    check("more options: arrow on the summary", opt && opt.tagName === "DETAILS" && !!icon && icon.getAttribute("viewBox") === "0 0 24 24" && !!icon.querySelector("path"), {
      tag: opt && opt.tagName, has: !!icon,
    });
    if (typeof erPreHide === "function") erPreHide(false);
    const plain = $("erPreOpt");
    check("more options: arrow not left on the plain row", plain && plain.tagName !== "DETAILS" && !plain.querySelector("svg"), { tag: plain && plain.tagName });
  });
  // P2: an overlong answer inside the closed fold must open it, or the field cannot be seen.
  await run("phone: overlong more opens", async () => {
    if (!phone) { skip("phone: overlong more opens", "phone page only"); return; }
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME], optional: [NOTE] }));
    const opt = $("erPreOpt");
    input("erPre_note", "x".repeat(85));
    opt.open = false;
    if (erPre) erPre.optOpen = false;
    $("erPreOk").click();
    await sleep(30);
    check("overlong more: fold opened and field focused, nothing sent", opt.open === true && document.activeElement && document.activeElement.id === "erPre_note" && posts().length === 0, {
      open: opt.open, active: document.activeElement && document.activeElement.id, posts: posts().length,
    });
  });
  // P2: "use this SIM's number" counts as an edit, and a redraw keeps the too-long mark.
  await run("sim button length", async () => {
    if (!phone) { skip("sim button length", "phone page only"); return; }
    await reset();
    setSims([simCard(1, "+15555550101")]);
    await start("000001", "Book a table", card("restaurant.book", { missing: [CONTACT] }));
    const field = $("erPre_contact");
    const btn = field && field.parentElement && field.parentElement.querySelector("button");
    input(field, "x".repeat(75));
    const genBefore = erGen;
    btn.click();
    const note = field.closest(".bfld").querySelector(".er-pre-len");
    check("sim button: bumps and marks too long", erGen === genBefore + 1 && note && note.hidden === false && field.value.length > 80, {
      genBefore, genAfter: erGen, hidden: note && note.hidden, len: field.value.length,
    });
  });
  await run("phone: redraw keeps length", async () => {
    if (!phone) { skip("phone: redraw keeps length", "phone page only"); return; }
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME], times: TIMES }));
    input("erPre_name", "x".repeat(85));
    const before = $("erPre_name").closest(".bfld").querySelector(".er-pre-len");
    check("redraw: mark shown before", before && before.hidden === false);
    timeButton("19:00").click();
    await sleep(20);
    const after = $("erPre_name").closest(".bfld").querySelector(".er-pre-len");
    check("redraw: mark kept after a time pick", after && after.hidden === false && $("erPre_name").value.length === 85, {
      hidden: after && after.hidden, len: $("erPre_name") && $("erPre_name").value.length,
    });
  });

  // P3: system back closes the open kind list before leaving the errand tab.
  await run("back closes kinds", async () => {
    if (!phone) { skip("back closes kinds", "phone page only"); return; }
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME] }));
    if (typeof showView === "function") showView("errands");
    $("erPreKind").click();
    await sleep(20);
    $("dlg").showModal();
    const first = window.__bageoHandleBack();
    check("back: dialog closes first, kinds stay", first === true && !$("dlg").open && !$("erPreKindList").hidden && view === "errands", {
      first, dlg: $("dlg").open, kindHidden: $("erPreKindList").hidden, view,
    });
    const second = window.__bageoHandleBack();
    await sleep(40);
    check("back: kinds close next, still on errands", second === true && $("erPreKindList").hidden && view === "errands" && !$("erPre").hidden, {
      second, kindHidden: $("erPreKindList").hidden, view, preHidden: $("erPre").hidden,
    });
  });

  // P2: the private window's close event comes after close(). A refusal that opens the window
  // again first must keep its value; a close by the person after that still clears it.
  await run("fast refusal keeps private", async () => {
    if (!phone) { skip("fast refusal keeps private", "phone page only"); return; }
    await reset();
    await start("000001", "Book a clinic visit", card("clinic.book", { popup: ["id_number"] }));
    const pop = $("erPrePop");
    const realApi = erApi;
    erApi = async (path, opts) => {
      T.calls.push(["errands", opts && opts.body ? JSON.parse(opts.body) : null]);
      throw new ApiError("too long", 400, "answer_too_long", { ok: false, error: "answer_too_long", code: "answer_too_long" });
    };
    let closed;
    try {
      input("erPrePop_id_number", "SYNTH-ID-LONG");
      $("erPrePopOk").click();
      $("erPreGo").click();
      closed = nextEvent(pop, "close");
    } finally {
      erApi = realApi;
    }
    const fired = await closed;
    check("fast refusal: window open again with the value", fired && pop.open && $("erPrePop_id_number").value === "SYNTH-ID-LONG" && erPre && erPre.popupAnswers.id_number === "SYNTH-ID-LONG" && !erPre.popAsked && posts().length === 1, {
      fired, open: pop.open, val: $("erPrePop_id_number") && $("erPrePop_id_number").value, asked: erPre && erPre.popAsked, answers: erPre && erPre.popupAnswers, posts: posts().length,
    });
    const back = nextEvent(pop, "close");
    window.__bageoHandleBack();
    const backFired = await back;
    check("fast refusal: back after that still clears", backFired && !pop.open && erPre && erPre.popAsked && !erPre.popupAnswers.id_number && $("erPrePop_id_number").value === "", {
      backFired, open: pop.open, asked: erPre && erPre.popAsked, answers: erPre && erPre.popupAnswers, val: $("erPrePop_id_number") && $("erPrePop_id_number").value,
    });
  });
  // P3: a too-long private value keeps its OK button off when a language refetch unlocks the card.
  await run("relang keeps long private off", async () => {
    if (!phone) { skip("relang keeps long private off", "phone page only"); return; }
    await reset();
    const hold = defer();
    let n = 0;
    await start("000001", "Book a clinic visit", () => {
      n++;
      if (n === 1) return ok(card("clinic.book", { popup: ["id_number"] }));
      return hold.promise;
    });
    input("erPrePop_id_number", "x".repeat(85));
    check("relang long private: OK off before", $("erPrePop").open && $("erPrePopOk").disabled);
    setLang("zh-TW");
    await sleep(30);
    hold.resolve(ok(card("clinic.book", { sure: true, popup: ["id_number"] })));
    await sleep(80);
    const note = $("erPrePop_id_number").parentElement.querySelector(".er-pre-len");
    check("relang long private: OK still off after the unlock", !(erPre && erPre.waiting) && $("erPrePop").open && $("erPrePop_id_number").value.length === 85 && $("erPrePopOk").disabled && note && !note.hidden, {
      waiting: erPre && erPre.waiting, open: $("erPrePop").open, len: $("erPrePop_id_number").value.length, okDis: $("erPrePopOk").disabled, noteHidden: note && note.hidden,
    });
  });

  // A model error is remembered by code, so a language change still clears it when the check succeeds.
  await run("lang switch clears model error", async () => {
    await reset();
    T.pre = () => ({ status: 503, data: { ok: false, error: "model_unreachable", code: "model_unreachable" } });
    input("erTo", "000001");
    input("erTask", "Book a table");
    await sleep(900);
    check("lang switch: code recorded", $("erErr").dataset.code === "model_unreachable" && $("erErr").textContent === t("er_err_model_unreachable"), $("erErr").dataset.code);
    const before = $("erErr").textContent;
    setLang("zh-TW");
    await sleep(40);
    check("lang switch: code stays, words follow the language", $("erErr").dataset.code === "model_unreachable" && $("erErr").textContent === t("er_err_model_unreachable") && $("erErr").textContent !== before, $("erErr").textContent);
    T.pre = () => ok({ ok: true, kind: "booking", type: "restaurant", note: "", remind: false, missing: [], optional: [] });
    input("erTask", "Ask what time they open");
    await sleep(900);
    check("lang switch: a later check clears the code", $("erErr").textContent === "" && !$("erErr").dataset.code, $("erErr").dataset.code);
  });

  // The computer page sends the picked phone and SIM with the check, including when the language changes.
  await run("preflight sends line", async () => {
    if (!callsLine()) { skip("preflight sends line", "computer line list only"); return; }
    await reset();
    setConsoleLines([{ serial: "synth-line", sub: 7, num: "+15555550107" }]);
    $("erPhone").value = "synth-line:7";
    T.pre = () => ok({ ok: true, kind: "ask", type: "", missing: [], optional: [], remind: false });
    input("erTo", "000001");
    input("erTask", "Ask the hours");
    await sleep(900);
    const typed = pres()[pres().length - 1];
    check("preflight line: typing sends serial and sub_id", typed && typed.serial === "synth-line" && typed.sub_id === 7 && !("answers" in typed), typed);
    const n = pres().length;
    $("erForm").requestSubmit();
    await sleep(40);
    const sent = pres()[pres().length - 1];
    check("preflight line: the button sends them too", pres().length === n + 1 && sent && sent.serial === "synth-line" && sent.sub_id === 7, sent);
    await reset();
    setConsoleLines([{ serial: "synth-line", sub: 7, num: "+15555550107" }]);
    $("erPhone").value = "synth-line:7";
    await start("000001", "Book a table", (req) => ok(card(req.spec || "restaurant.book", { sure: !!req.spec, missing: [NAME] })));
    setLang("zh-TW");
    await sleep(50);
    const again = pres()[pres().length - 1];
    check("preflight line: a language change keeps them", again && again.serial === "synth-line" && again.sub_id === 7 && again.lang === "zh-TW" && again.spec === "restaurant.book", again);
    await reset();
    setConsoleLines([{ serial: "synth-bare", sub: -1, num: "" }]);
    $("erPhone").value = "synth-bare";
    T.pre = () => ok({ ok: true, kind: "ask", type: "", missing: [], optional: [], remind: false });
    input("erTo", "000001");
    input("erTask", "Ask the hours");
    await sleep(900);
    const bare = pres()[pres().length - 1];
    check("preflight line: a phone without a SIM sends serial only", bare && bare.serial === "synth-bare" && !("sub_id" in bare), bare);
    $("erPhone").value = "";
    input("erTask", "Ask the hours again");
    await sleep(900);
    const auto = pres()[pres().length - 1];
    check("preflight line: auto sends neither", auto && !("serial" in auto) && !("sub_id" in auto), auto);
  });

  // An errand call is not translated by the service (409). Say so once, and do not keep asking.
  await run("errand translation stops", async () => {
    if (typeof liveTranslate !== "function" || typeof translateRest !== "function") {
      skip("errand translation stops", "phone page translation only");
      return;
    }
    await reset();
    if ($("toast")) $("toast").textContent = "";
    const gone = { status: 409, data: { ok: false, code: "errand_no_service", error: "an errand call is not sent to the translation service; translate it on the device" } };
    T.tr = () => gone;
    const trPosts = () => T.calls.filter((c) => c[0] === "translate" && c[1] === "POST");
    showTr = true;
    detail.id = "synth-live";
    detail.call = { id: "synth-live", status: "active", caller_id: "000001", started_at: "2026-01-01T00:00:00Z" };
    Object.assign(liveTx, { id: "synth-live", dialogue: "對方：Hello.", lang: "en", tr: new Map(), asked: new Set(), need: [], busy: false, noSvc: false, lastSvc: 0 });
    await liveTranslate();
    const first = trPosts().length;
    liveTx.dialogue = "對方：Hello.\n對方：Again.";
    await liveTranslate();
    check("errand live: one cloud request, then stop", first === 1 && trPosts().length === 1 && liveTx.noSvc === true, trPosts());
    check("errand live: says to read it, not that translation failed", !$("dTrPack").hidden && $("dTrPackT").textContent === t("d_tr_nosvc") && $("toast").textContent !== t("d_tr_fail"), $("dTrPackT").textContent);
    T.calls.length = 0;
    detail.id = "synth-done";
    detail.call = { id: "synth-done", status: "ended", caller_id: "000001", started_at: "2026-01-01T00:00:00Z" };
    detail.notes = { dialogue: "對方：Hello.", dialogue_translations: [] };
    detail.trAsk = { id: "synth-done", lines: [{ i: 0, text: "Hello." }], lang: "en" };
    detail.trNoSvc = "";
    showTr = false;
    await translateRest("synth-done");
    const after = trPosts().length;
    detail.trAsk = { id: "synth-done", lines: [{ i: 0, text: "Hello." }], lang: "en" };
    await translateRest("synth-done");
    check("errand done: one cloud request, then stop", after === 1 && trPosts().length === 1 && detail.trNoSvc === "synth-done", trPosts());
    check("errand done: no retry message", $("toast").textContent !== t("d_tr_fail") && $("dTrPackT").textContent === t("d_tr_nosvc"), [$("toast").textContent, $("dTrPackT").textContent]);
    clearTimeout(liveTx.timer);
    liveTx.busy = false;
    liveTx.noSvc = false;
    liveTx.id = "";
    detail.trNoSvc = "";
    detail.id = null;
    detail.call = null;
    detail.notes = undefined;
    detail.trAsk = null;
    showTr = false;
    if ($("dTrPack")) $("dTrPack").hidden = true;
  });

  // The form changed after the card came up: the card goes, the next press checks again.
  await run("stale", async () => {
    await reset();
    await start("000001", "Book a table", card("restaurant.book", { missing: [NAME] }));
    input("erTask", "Book a table for three");
    check("stale: card gone at once", !erPre && $("erPre").hidden);
    check("stale: allowed keys only", (() => {
      erPre = { checklist: true, legacy: false, popup: [], body: {} };
      const kept = erPreAllowed({ id_number: "X", name: "Lee" });
      erPre = null;
      return !("id_number" in kept) && kept.name === "Lee";
    })());
  });

  await run("universal brief", async () => {
    await reset();
    const brief = {
      public_task: "Ask if it can be fixed today",
      allowed_actions: ["Fix it today under 2000"],
      unresolved: ["A new price"],
    };
    await start("000009", "Ask the shop", { ok: true, missing: [], optional: [], brief });
    check("brief: kind menu hidden", $("erPreKindBox").hidden && !$("erBrief").hidden && $("erBriefTask").value === brief.public_task, {
      kind: $("erPreKindBox").hidden, brief: $("erBrief").hidden, task: $("erBriefTask").value,
    });
    check("brief: ask-only hidden while a decision is listed", $("erBriefOnly").hidden);
    $("erBriefMay").value = "";
    $("erBriefMay").dispatchEvent(new Event("input", { bubbles: true }));
    $("erBriefMay").value = "Fix it today under 2000\nOnly if free";
    const held = defer();
    T.post = () => held.promise;
    const before = posts().length;
    $("erPreOk").click();
    await sleep(20);
    const sent = posts()[posts().length - 1];
    check("brief: one post carries the brief and a key", posts().length === before + 1 && sent && sent.brief && sent.brief.public_task === brief.public_task && sent.brief.allowed_actions.join("|") === "Fix it today under 2000|Only if free" && typeof sent.idempotency_key === "string" && sent.idempotency_key.length > 8, sent);
    $("erPreOk").click();
    await sleep(20);
    check("brief: a second click does not dial again", posts().length === before + 1, posts().length);
    held.resolve(ok({ ok: true, errand: { id: "synth-brief", status: "queued", number: "000009", name: "", task: "Ask the shop" } }));
    await sleep(30);
  });

  // A brief with a detail still missing (no callback number set): the card keeps the brief
  // and asks that one question once; the answer goes with the brief.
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
    input("erPre_phone", "+1 555 0100");
    T.post = () => ok({ ok: true, errand: { id: "synth-gap", status: "queued", number: "000010", name: "", task: "Ask the shop about Sunday" } });
    const before = posts().length;
    $("erPreOk").click();
    await sleep(30);
    const sent = posts()[posts().length - 1];
    check("brief gap: one post carries the brief and the answer", posts().length === before + 1 && sent && sent.brief && sent.brief.public_task === brief.public_task && sent.answers && sent.answers.phone === "+1 555 0100", sent);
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
