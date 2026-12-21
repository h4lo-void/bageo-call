// Progress line and result table on the errand card (calls.html).
// Loaded by run_result_tests.py in place of cases.js. Numbers and names are made up.
(async () => {
  const out = [];
  const errors = [];
  window.addEventListener("error", (e) => errors.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => errors.push("rejection " + String((e.reason && (e.reason.stack || e.reason.message)) || e.reason)));
  let passed = 0;
  let failed = 0;
  const check = (name, cond, detail) => {
    if (cond) { passed++; out.push("ok   " + name); }
    else { failed++; out.push("FAIL " + name + " :: " + JSON.stringify(detail === undefined ? null : detail)); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const SECRET = "SYNTH-SECRET-9";
  const UNREVIEWED = "This result wasn't double-checked by the model";
  const list = [];
  const liveQ = {};
  const orig = window.fetch;
  window.fetch = async function (url, init) {
    const u = String((url && url.url) || url);
    const method = String((init && init.method) || "GET").toUpperCase();
    if (method === "GET" && /\/api\/errands\/?(?:\?|$)/.test(u)) {
      return new Response(JSON.stringify({ ok: true, errands: list }), { status: 200, headers: { "Content-Type": "application/json" } });
    }
    const lv = method === "GET" && u.match(/\/api\/errands\/([^/?]+)\/live/);
    if (lv) {
      const id = decodeURIComponent(lv[1]);
      return new Response(JSON.stringify({ ok: true, lines: [], question: liveQ[id] || null }), { status: 200, headers: { "Content-Type": "application/json" } });
    }
    return orig.apply(this, arguments);
  };
  const cardOf = (name) => Array.from(document.querySelectorAll(".er-card")).find((el) => {
    const who = el.querySelector(".who");
    return who && who.textContent === name;
  });
  const base = (id, name, status, extra) => Object.assign({
    id, status, name, number: "00000" + id, task: "Book a table", identity: "assistant",
    created_at: "2026-12-20T10:00:00+08:00",
  }, extra || {});
  const item = (id, role, need, state, extra) => Object.assign({ id, role, need, state }, extra || {});

  list.push(base("live", "Live Cafe", "on_call", {
    checklist: {
      done: { accept: [["time"], ["party"]], heard: [] },
      items: [
        item("time", "request", "before_dial", "confirmed"),
        item("party", "request", "before_dial", "confirmed"),
        item("accepted", "get", "required", "open"),
        item("name", "give", "before_dial", "open"),
        { id: "id_number", role: "give", need: "if_asked", share: "each_time", state: "open", owner: { text: SECRET } },
      ],
    },
    answers: { id_number: SECRET },
  }));
  list.push(base("plain", "Plain Cafe", "on_call"));
  list.push(base("old", "Old Cafe", "done", {
    result: {
      outcome: "done", summary: "They are open", details: "Open until 9",
      unconfirmed: ["4:30"], follow_up: "None",
    },
  }));
  list.push(base("res", "Result Cafe", "done", {
    answers: { id_number: SECRET },
    checklist: { items: [{ id: "id_number", role: "give", need: "if_asked", share: "each_time", state: "confirmed", owner: { text: SECRET }, quote: SECRET }] },
    result: {
      outcome: "need_owner",
      summary: "They offered 20:30",
      details: UNREVIEWED,
      options: ["20:30"],
      warnings: ["ai_number:phone", "ai_answered:deposit", "not_a_code:time", "ai_number:phone"],
      checklist_lines: [
        { item: "time", label: "Time", value: "19:00", status: "confirmed", state: "confirmed" },
        { item: "alt_offer", label: "Their offer", value: "20:30", status: "decide", state: "heard" },
        { item: "id_number", label: "ID number", value: SECRET, status: "missing", state: "asked", quote: SECRET },
        { item: "address", label: "Address", value: SECRET, status: "heard", state: "heard" },
        { item: "deposit", label: "Their deposit", value: "later", status: "decide", state: "heard" },
      ],
    },
  }));
  list.push(base("focus", "Focus Cafe", "on_call", {
    checklist: {
      items: [
        item("time", "request", "before_dial", "confirmed"),
        item("party", "request", "before_dial", "open"),
        item("accepted", "get", "required", "open"),
      ],
    },
  }));
  // The backend moves updated_at on every checklist step of a live call.
  list.push(base("type", "Type Cafe", "on_call", {
    updated_at: "2026-12-20T10:01:00+08:00",
    checklist: {
      items: [
        item("time", "request", "before_dial", "confirmed"),
        item("party", "request", "before_dial", "open"),
        item("accepted", "get", "required", "open"),
      ],
    },
  }));
  liveQ.type = { id: "q-type", text: "Is a deposit OK?", options: [], expires_at: "2099-01-01T00:00:00Z" };
  // An ended errand still follows updated_at: a checklist read later changes its table.
  list.push(base("later", "Later Cafe", "done", {
    updated_at: "2026-12-20T10:05:00+08:00",
    checklist: { items: [item("nickname", "give", "if_asked", "heard")] },
    result: { outcome: "done", summary: "Booked", checklist_lines: [{ item: "nickname", label: "Nickname", value: "SYNTH-LATE", status: "heard" }] },
  }));
  const own = (text) => ({ owner: { text } });
  const kinds = {
    ask: { done: { accept: [], heard: ["answer_1", "answer_2", "answer_3"] }, items: [item("answer_1", "get", "required", "heard"), item("answer_2", "get", "required", "open"), item("answer_3", "get", "required", "open")], want: "1,1" },
    track: { done: { accept: [], heard: ["next_step"] }, items: [item("next_step", "get", "required", "heard")], want: "1,1" },
    track_live: { done: { accept: [], heard: ["next_step"] }, items: [item("next_step", "get", "required", "open")], want: "0,1" },
    ask_live: { done: { accept: [], heard: ["answer_1"] }, items: [item("answer_1", "get", "required", "open")], want: "0,1" },
    ask_given_live: { done: { accept: [], heard: ["answer_1", "answer_2"] }, items: [item("answer_1", "get", "required", "open", own("Vegan dishes?")), item("answer_2", "get", "required", "open", own("Parking?"))], want: "0,2" },
    ask_given_one: { done: { accept: [], heard: ["answer_1", "answer_2"] }, items: [item("answer_1", "get", "required", "heard", own("Vegan dishes?")), item("answer_2", "get", "required", "open", own("Parking?"))], want: "1,2" },
    ask_given_done: { done: { accept: [], heard: ["answer_1", "answer_2"] }, items: [item("answer_1", "get", "required", "heard", own("Vegan dishes?")), item("answer_2", "get", "required", "confirmed", own("Parking?"))], want: "2,2" },
    ask_done: { done: { accept: [], heard: ["answer_1"] }, items: [item("answer_1", "get", "required", "heard")], want: "1,1" },
    no_slot: { done: { accept: [], heard: ["answer_1"] }, items: [item("time", "request", "before_dial", "open")], want: null },
    book_done: { done: { accept: [["time"]], heard: [] }, items: [item("time", "request", "before_dial", "confirmed"), item("party", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "confirmed")], want: "2,2" },
    reschedule_done: { done: { accept: [["reference_no", "orig_time"], ["time"]], heard: [] }, items: [item("reference_no", "give", "before_dial", "open", own("R-100")), item("time", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "confirmed")], want: "2,2" },
    cancel_done: { done: { accept: [["reference_no", "orig_time"]], heard: [] }, items: [item("reference_no", "give", "before_dial", "open", own("R-100")), item("cancel_ok", "get", "required", "confirmed")], want: "1,1" },
    order_done: { done: { accept: [["spec"], ["pickup"]], heard: [] }, items: [item("spec", "request", "before_dial", "confirmed"), item("pickup", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "confirmed")], want: "3,3" },
    hold_done: { done: { accept: [["spec"]], heard: [] }, items: [item("spec", "request", "before_dial", "confirmed"), item("held", "get", "required", "confirmed")], want: "2,2" },
    report_done_accept: { done: { accept: [["item"], ["time"]], heard: [], or_heard: ["next_step"] }, items: [item("item", "request", "before_dial", "confirmed"), item("time", "request", "if_asked", "confirmed"), item("accepted", "get", "optional", "confirmed"), item("next_step", "get", "optional", "open")], want: "3,3" },
    transport_done: { done: { accept: [["time"], ["pickup_place"]], heard: [] }, items: [item("time", "request", "before_dial", "confirmed"), item("pickup_place", "request", "before_dial", "confirmed"), item("dropoff_place", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "confirmed")], want: "3,3" },
    report: { done: { accept: [["item"], ["time"]], heard: [], or_heard: ["next_step"] }, items: [item("item", "request", "before_dial", "open"), item("time", "request", "if_asked", "open"), item("accepted", "get", "optional", "open"), item("next_step", "get", "optional", "heard")], want: "equal" },
    transport: { done: { accept: [["time"], ["pickup_place"]], heard: [] }, items: [item("time", "request", "before_dial", "open"), item("pickup_place", "request", "before_dial", "open"), item("dropoff_place", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "open")], want: "0,3" },
    cancel: { done: { accept: [["reference_no", "orig_time"]], heard: [] }, items: [item("reference_no", "give", "before_dial", "given"), item("cancel_ok", "get", "required", "open")], want: "0,1" },
    reschedule: { done: { accept: [["reference_no", "orig_time"], ["time"]], heard: [] }, items: [item("time", "request", "before_dial", "confirmed"), item("accepted", "get", "required", "open")], want: "1,2" },
    order: { done: { accept: [["spec"], ["pickup"]], heard: [] }, items: [item("spec", "request", "before_dial", "confirmed"), item("pickup", "request", "before_dial", "open"), item("accepted", "get", "required", "open")], want: "1,3" },
    hold: { done: { accept: [["spec"]], heard: [] }, items: [item("spec", "request", "before_dial", "confirmed"), item("held", "get", "required", "open")], want: "1,2" },
  };
  for (const [kind, spec] of Object.entries(kinds)) {
    list.push(base("k-" + kind, "Kind " + kind, "on_call", { checklist: { done: spec.done, items: spec.items } }));
  }
  const LEAKS = ["0912345678", "19910228", "a123456789", "4111-2222-3333-4444", "889977", "+886912345678", "SYNTH-EACH"];
  list.push(base("fb", "Fallback Cafe", "done", {
    result: { outcome: "fallback", summary: "Kept the old booking", reason_code: "fallback_taken" },
  }));
  list.push(base("over", "Over Cafe", "no_answer", {
    result: {
      outcome: "need_owner",
      summary: "They placed it",
      over_limit_accepted: true,
      reason_code: "over_limit_accepted",
      said_commitments: [
        { text: "I will pick it up", exceeded_authority: false },
        { text: "Please place the order", exceeded_authority: true, quote: "please place it" },
      ],
      unanswered_by_owner: ["Do you want delivery?"],
      next_call_hint: { can_redial: false, do_not_call: true, hold_until: "18:00", retry_after: "19:00", hours_note: "9 to 5" },
      original_text: "تم القبول",
      details: "USD 60.00",
    },
  }));
  list.push(base("arcard", "مقهى النور", "done", {
    number: "0912345678",
    result: {
      outcome: "need_owner",
      summary: "المبلغ ٥٠ دولاراً",
      details: "USD 60.00",
      options: ["قبول ٥٠ دولاراً"],
      said_commitments: [{ text: "سأحضر في 18:00", exceeded_authority: false }],
    },
  }));
  // Direction marks from a call or a model: dropped, each value isolated, the number left to right.
  const BIDI = /[\u061c\u200b\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/;
  list.push(base("bidi", "Bidi Cafe", "done", {
    number: "+1 555\u202e 0100",
    result: {
      outcome: "need_owner",
      summary: "Total \u061c\u202eUSD 60.00\u202c for two",
      details: "\u2067مرحبا\u2069 at 18:00\u200f",
      unconfirmed: ["\u202d18:30\u202c", "\u2066Table 4\u2069"],
      said_commitments: [{ text: "Pick up \u202e18:00", exceeded_authority: true }],
      next_call_hint: { can_redial: true, hours_note: "9\u200b to 5" },
    },
  }));
  list.push(base("leak", "Leak Cafe", "done", {
    checklist: { items: [item("nickname", "give", "if_asked", "heard", { share: "each_time" })] },
    result: {
      outcome: "need_owner",
      summary: "Made up",
      details: "Details",
      warnings: ["ai_answered:allergy", "role_swap:name", "ai_answered:0912345678", "ai_out_of_range:19910228", "role_swap:a123456789", "ai_answered:A123456789", "future_unknown_warn:party", "future_unknown_warn:again"],
      checklist_lines: [
        { item: "time", label: "Time", value: "19:00", status: "confirmed" },
        { item: "card", label: "Card", value: "4111-2222-3333-4444", status: "refused" },
        { item: "code", label: "Code", value: "889977", status: "refused" },
        { item: "phone", label: "Phone", value: "+886912345678", status: "missing" },
        { item: "nickname", label: "Nickname", value: "SYNTH-EACH", status: "heard" },
        { item: "note", label: "Note", value: "keep-this-plain", status: "heard" },
        { item: "deposit", label: "Deposit", value: "later", status: "refused" },
        { item: "pickup_place", label: "", value: "Main Station", status: "confirmed" },
        { item: "floor_elevator", status: "missing" },
      ],
    },
  }));

  await sleep(200);
  if (typeof setLang === "function") setLang("en");
  showView("errands");
  await sleep(80);
  if (typeof setLang === "function" && lang !== "en") setLang("en");

  const live = cardOf("Live Cafe");
  const prog = live && live.querySelector(".er-ck-progress");
  const bdi = prog ? Array.from(prog.querySelectorAll("bdi")).map((el) => el.textContent) : [];
  check("progress: line under the title", !!prog && prog.previousElementSibling && prog.previousElementSibling.classList.contains("who"), prog && prog.previousElementSibling && prog.previousElementSibling.className);
  check("progress: 2 of 3", bdi.join(",") === "2,3", bdi);
  check("progress: confirmed words", prog && prog.textContent.indexOf("Confirmed") === 0, prog && prog.textContent);
  check("progress: no explanation", prog && prog.childNodes.length <= 4, prog && prog.childNodes.length);
  check("progress: private value not shown", live && live.textContent.indexOf(SECRET) < 0, live && live.textContent);

  const plain = cardOf("Plain Cafe");
  check("no checklist: no progress line", plain && !plain.querySelector(".er-ck-progress") && !plain.querySelector(".er-ck"));
  check("no checklist: no new id or data-k", plain && !plain.querySelector("[id], [data-k]"));

  const old = cardOf("Old Cafe");
  const oldRes = old && old.querySelector(".er-res");
  check("old result: no table, no warning", oldRes && !oldRes.querySelector(".er-ck") && !oldRes.querySelector(".er-ck-warn"));
  check("old result: summary and details stay", oldRes && oldRes.textContent.indexOf("They are open") >= 0 && oldRes.textContent.indexOf("Open until 9") >= 0 && oldRes.textContent.indexOf("4:30") >= 0, oldRes && oldRes.textContent);
  check("old result: no new id or data-k", old && !old.querySelector("[id], [data-k]"));

  const res = cardOf("Result Cafe");
  const sec = res && res.querySelector(".er-res");
  const kids = sec ? Array.from(sec.children) : [];
  const at = (cls) => kids.findIndex((el) => el.classList.contains(cls));
  check("result: warning is first after the title", at("er-ck-warn") === 1 && kids[0].tagName === "H3", kids.map((el) => el.tagName + "." + el.className));
  check("result: warning before the outcome", at("er-ck-warn") < kids.findIndex((el) => el.classList.contains("tag")));
  check("result: unknown warning code not shown", sec && sec.textContent.indexOf("not_a_code") < 0, sec && sec.textContent);
  check("result: warning names the item, not a value", sec && sec.textContent.indexOf("deposit") >= 0 && sec.textContent.indexOf(SECRET) < 0);
  check("result: table under details", at("er-ck") > at("kv") && at("kv") >= 0);
  const rows = sec ? Array.from(sec.querySelectorAll(".er-ck tbody tr")) : [];
  const row = (label) => rows.find((tr) => tr.querySelector("th") && tr.querySelector("th").textContent === label);
  const time = row("Time");
  const offer = row("Their offer");
  const idRow = row("ID number");
  check("result: item, status, value", time && time.children[1].textContent === "Confirmed" && time.querySelector("bdi") && time.querySelector("bdi").textContent === "19:00", time && time.textContent);
  check("result: decide says what to do", offer && offer.classList.contains("er-ck-decide") && offer.children[1].textContent === "Your decision needed" && offer.querySelector("bdi").textContent === "20:30", offer && offer.textContent);
  check("result: private value is the mask", idRow && idRow.querySelector("bdi") && idRow.querySelector("bdi").textContent === "•••", idRow && idRow.textContent);
  check("result: secret not in the card", res && res.textContent.indexOf(SECRET) < 0, res && res.textContent);
  check("result: unreviewed line is visible", sec && sec.textContent.indexOf(UNREVIEWED) >= 0);
  check("result: reply buttons stay", sec && sec.querySelector(".er-opts") && sec.textContent.indexOf("20:30") >= 0);
  check("result: no new id or data-k", res && !res.querySelector("[id], [data-k]"));

  const say = cardOf("Focus Cafe") && cardOf("Focus Cafe").querySelector(".er-say input");
  if (say) { say.focus(); say.value = "typing now"; say.dispatchEvent(new Event("input", { bubbles: true })); }
  const focusBefore = !!(say && document.activeElement === say);
  list.find((e) => e.id === "focus").checklist.items.find((i) => i.id === "party").state = "confirmed";
  await loadErrands();
  await sleep(40);
  const sayAfter = cardOf("Focus Cafe") && cardOf("Focus Cafe").querySelector(".er-say input");
  check("focus stays while the list changes", focusBefore && document.activeElement === sayAfter && sayAfter.value === "typing now", {
    focusBefore, focusAfter: document.activeElement === sayAfter, value: sayAfter && sayAfter.value,
  });

  // The checklist and updated_at change together, as on a real call.
  await erPoll("type");
  await sleep(20);
  const typeCard = () => cardOf("Type Cafe");
  const typeProg = () => {
    const p = typeCard() && typeCard().querySelector(".er-ck-progress");
    return p ? Array.from(p.querySelectorAll("bdi")).map((el) => el.textContent).join(",") : null;
  };
  const typeEntry = list.find((e) => e.id === "type");
  const bump = (id, stamp) => {
    typeEntry.checklist.items.find((i) => i.id === id).state = "confirmed";
    typeEntry.updated_at = stamp;
  };
  const typeIn = async (sel, text, at, id, stamp) => {
    const card0 = typeCard();
    const el = card0 && card0.querySelector(sel);
    if (!el) return { found: false };
    el.focus();
    el.value = text;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.setSelectionRange(at, at);
    const before = { focused: document.activeElement === el, prog: typeProg() };
    bump(id, stamp);
    await loadErrands();
    await sleep(40);
    const now = typeCard() && typeCard().querySelector(sel);
    return {
      found: true, before, sameCard: typeCard() === card0, sameNode: now === el, focused: document.activeElement === el,
      sel: el ? [el.selectionStart, el.selectionEnd] : null, val: el ? el.value : null, prog: typeProg(),
    };
  };
  const sayGot = await typeIn(".er-live > .er-say input", "typing during call", 6, "party", "2026-12-20T10:02:00+08:00");
  check("focus kept in Tell the AI when updated_at moves", sayGot.found && sayGot.before.focused && sayGot.sameCard && sayGot.sameNode && sayGot.focused
    && sayGot.sel.join(",") === "6,6" && sayGot.val === "typing during call", sayGot);
  check("progress follows in place when updated_at moves", sayGot.before && sayGot.before.prog === "1,3" && sayGot.prog === "2,3", sayGot);
  const qGot = await typeIn(".er-q input", "only if refundable", 4, "accepted", "2026-12-20T10:03:00+08:00");
  check("focus kept in the answer box when updated_at moves", qGot.found && qGot.before.focused && qGot.sameCard && qGot.sameNode && qGot.focused
    && qGot.sel.join(",") === "4,4" && qGot.val === "only if refundable", qGot);
  check("progress follows in place under a question", qGot.prog === "3,3", qGot);
  // What must still be redrawn on the live card: its status, and the result once it ends.
  typeEntry.status = "done";
  typeEntry.updated_at = "2026-12-20T10:04:00+08:00";
  typeEntry.result = { outcome: "done", summary: "Booked for two", checklist_lines: [{ item: "time", label: "Time", value: "19:00", status: "confirmed" }] };
  await loadErrands();
  await sleep(40);
  const ended = typeCard();
  check("ended call is redrawn with its result", ended && !ended.querySelector(".er-ck-progress") && !ended.querySelector(".er-live")
    && ended.querySelector(".er-res .er-ck") && ended.textContent.indexOf("Booked for two") >= 0, ended && ended.textContent);
  const laterVal = () => {
    const b = cardOf("Later Cafe") && cardOf("Later Cafe").querySelector(".er-ck tbody bdi");
    return b ? b.textContent : null;
  };
  const laterBefore = laterVal();
  const laterEntry = list.find((e) => e.id === "later");
  laterEntry.checklist.items[0].share = "each_time";
  laterEntry.updated_at = "2026-12-20T10:06:00+08:00";
  await loadErrands();
  await sleep(40);
  check("ended card still follows updated_at", laterBefore === "SYNTH-LATE" && laterVal() === "•••", [laterBefore, laterVal()]);
  const counts = (name) => {
    const prog = cardOf(name) && cardOf(name).querySelector(".er-ck-progress");
    return prog ? Array.from(prog.querySelectorAll("bdi")).map((el) => el.textContent).join(",") : null;
  };
  for (const [kind, spec] of Object.entries(kinds)) {
    const got = counts("Kind " + kind);
    if (spec.want === "equal") {
      const parts = (got || "").split(",");
      check("progress " + kind + " done is n of n", parts.length === 2 && parts[0] === parts[1] && parts[0] !== "", got);
    } else check("progress " + kind + " is " + spec.want, got === spec.want, got);
  }
  const leak = cardOf("Leak Cafe");
  const warnText = leak ? Array.from(leak.querySelectorAll(".er-ck-warn")).map((el) => el.textContent).join("\n") : "";
  check("warn does not print a raw item", warnText.indexOf("allergy") < 0 && warnText.indexOf(": name") < 0, warnText);
  check("warn does not print a digit secret", ["0912345678", "19910228", "a123456789"].every((s) => warnText.indexOf(s) < 0), warnText);
  check("warn has no empty punctuation", warnText.indexOf(": .") < 0 && warnText.indexOf(":.") < 0, warnText);
  check("unknown warn code is not printed", warnText.indexOf("future_unknown_warn") < 0, warnText);
  check("unknown warn still shows one line", (warnText.match(/something to check/g) || []).length === 1, warnText);
  const leakRow = (label) => {
    const rows = leak ? Array.from(leak.querySelectorAll(".er-ck tbody tr")) : [];
    const tr = rows.find((row) => row.querySelector("th") && row.querySelector("th").textContent === label);
    const b = tr && tr.querySelector("bdi");
    return b ? b.textContent : "";
  };
  check("mask card code phone each_time refused", ["Card", "Code", "Phone", "Nickname", "Deposit"].every((label) => leakRow(label) === "•••"), ["Card", "Code", "Phone", "Nickname", "Deposit"].map((label) => label + "=" + leakRow(label)));
  check("plain value still shown", leakRow("Note") === "keep-this-plain" && leakRow("Time") === "19:00", leakRow("Note") + "/" + leakRow("Time"));
  check("secrets absent from the leak card", leak && LEAKS.every((s) => leak.textContent.indexOf(s) < 0), leak && leak.textContent);
  const heads = leak ? Array.from(leak.querySelectorAll(".er-ck tbody th")).map((el) => el.textContent) : [];
  check("no label: no item code in the table", heads.length > 0 && heads.every((s) => !/_/.test(s) && s.trim() !== "")
    && leak.textContent.indexOf("pickup_place") < 0 && leak.textContent.indexOf("floor_elevator") < 0, heads);
  check("no label: a plain name instead", heads.filter((s) => s === "Other item").length === 2 && leakRow("Other item") === "Main Station", heads);
  const frame = document.createElement("iframe");
  frame.style.cssText = "width:320px;height:900px;border:0;position:absolute";
  document.body.append(frame);
  const doc = frame.contentDocument;
  doc.documentElement.style.fontSize = "30px";
  for (const s of document.querySelectorAll("style")) doc.head.append(s.cloneNode(true));
  const clone = leak.querySelector(".er-ck").cloneNode(true);
  doc.body.style.fontSize = "30px";
  doc.body.append(clone);
  const cells = Array.from(clone.querySelectorAll("tbody tr:first-child > *"));
  const widths = cells.map((el) => Math.round(el.getBoundingClientRect().width));
  const frameDisplay = cells[2] ? frame.contentWindow.getComputedStyle(cells[2]).display : "";
  const narrow = frame.contentWindow.matchMedia("(max-width:480px)").matches;
  frame.remove();
  check("narrow rows stack", narrow && frameDisplay === "block" && widths.length >= 3 && widths.every((w) => w > 200), { narrow, widths, frameDisplay });

  document.documentElement.dir = "rtl";
  const table = sec && sec.querySelector(".er-ck");
  const th = table && table.querySelector("th");
  check("rtl: table direction", table && getComputedStyle(table).direction === "rtl", table && getComputedStyle(table).direction);
  check("rtl: header aligns to the start", th && (getComputedStyle(th).textAlign === "right" || getComputedStyle(th).textAlign === "start"), th && getComputedStyle(th).textAlign);
  check("rtl: value and count are isolated", !!(time && time.querySelector("bdi")) && !!(prog && prog.querySelector("bdi")));
  document.documentElement.dir = "ltr";

  setLang("zh-TW");
  await sleep(30);
  const liveZh = cardOf("Live Cafe");
  const progZh = liveZh && liveZh.querySelector(".er-ck-progress");
  check("zh-TW progress", progZh && progZh.textContent.indexOf("已確認") === 0 && progZh.textContent.indexOf("2") >= 0 && progZh.textContent.indexOf("3") >= 0, progZh && progZh.textContent);
  const offerZh = cardOf("Result Cafe");
  const decideZh = offerZh && Array.from(offerZh.querySelectorAll(".er-ck-decide td"))[0];
  check("zh-TW decide", decideZh && decideZh.textContent === "要你決定", decideZh && decideZh.textContent);
  const leakZh = cardOf("Leak Cafe");
  check("zh-TW no label name", leakZh && Array.from(leakZh.querySelectorAll(".er-ck tbody th")).filter((el) => el.textContent === "其他項目").length === 2);

  // The same words as the rest of the page: the result tag and the transcript.
  const wordsIn = async (code) => {
    await loadLang(code);
    setLang(code);
    await sleep(40);
    const decide = cardOf("Result Cafe") && cardOf("Result Cafe").querySelector(".er-ck-decide td");
    const warns = cardOf("Leak Cafe") ? Array.from(cardOf("Leak Cafe").querySelectorAll(".er-ck-warn")).map((el) => el.textContent) : [];
    return { lang, decide: decide && decide.textContent, needOwner: t("er_oc_need_owner"), warns };
  };
  const ja = await wordsIn("ja");
  check("ja decide matches the result tag", ja.lang === "ja" && ja.decide === ja.needOwner && ja.decide === "あなたの判断が必要", ja);
  check("ja transcript word", ja.warns.some((s) => s.indexOf("文字起こし") >= 0) && ja.warns.every((s) => s.indexOf("逐語録") < 0), ja.warns);
  const ko = await wordsIn("ko");
  check("ko decide matches the result tag", ko.lang === "ko" && ko.decide === ko.needOwner && ko.decide === "결정 필요", ko);
  check("ko transcript words", ko.warns.some((s) => s.indexOf("대화 기록을 확인해 주세요") >= 0) && ko.warns.every((s) => s.indexOf("녹취") < 0), ko.warns);
  const fr = await wordsIn("fr");
  check("fr role swap without a name", fr.lang === "fr" && fr.warns.some((s) => s === "L'IA leur a demandé un détail, alors que c'était à vous de le donner. Vérifiez."), fr.warns);
  check("fr no broken phrase", fr.warns.every((s) => s.indexOf("un détail que c'était") < 0), fr.warns);
  setLang("en");
  await sleep(30);

  const fb = cardOf("Fallback Cafe");
  const fbTag = fb && fb.querySelector(".er-res .tag");
  check("fallback is not done", fb && fb.textContent.indexOf("Used fallback") >= 0 && fb.textContent.indexOf("Backup followed") >= 0 && fbTag && !fbTag.classList.contains("ok") && fbTag.textContent === "Used fallback", fbTag && fbTag.className + " " + (fbTag && fbTag.textContent));
  const over = cardOf("Over Cafe");
  const overText = over ? over.textContent : "";
  check("over-limit warning, no raw code", overText.indexOf("Check the original order") >= 0 && overText.indexOf("over_limit_accepted") < 0 && overText.indexOf("Accepted over the limit") >= 0, overText);
  check("over-limit hides call again", over && !Array.from(over.querySelectorAll("button, a")).some((b) => b.textContent === "Call again"));
  check("commitments mark what went past leave", overText.indexOf("Please place the order") >= 0 && overText.indexOf("Beyond what you allowed") >= 0 && overText.indexOf("I will pick it up") >= 0);
  check("unanswered and next hint", overText.indexOf("Do you want delivery?") >= 0 && overText.indexOf("18:00") >= 0 && overText.indexOf("19:00") >= 0 && overText.indexOf("9 to 5") >= 0 && overText.indexOf("don't call again") >= 0 && overText.indexOf("Won't call again") >= 0, overText);
  const origBox = over && over.querySelector(".er-orig bdi");
  check("original words stay isolated", origBox && origBox.textContent === "تم القبول" && overText.indexOf("USD 60.00") >= 0, origBox && origBox.textContent);
  const ar = cardOf("مقهى النور");
  const arBdi = ar ? Array.from(ar.querySelectorAll("bdi")).map((el) => el.textContent) : [];
  check("arabic mixes the number without cutting it", ar && ar.textContent.indexOf("0912345678") >= 0 && ar.textContent.indexOf("USD 60.00") >= 0 && ar.textContent.indexOf("18:00") >= 0 && arBdi.indexOf("سأحضر في 18:00") >= 0, arBdi);
  document.documentElement.dir = "rtl";
  document.documentElement.style.fontSize = "32px";
  const arBtn = ar && ar.querySelector(".er-opts button");
  const arAmt = ar && ar.querySelector(".er-res");
  const btnStyle = arBtn ? getComputedStyle(arBtn) : null;
  check("rtl long type does not clip the choice", arBtn && arBtn.textContent === "قبول ٥٠ دولاراً" && btnStyle && btnStyle.whiteSpace !== "nowrap" && btnStyle.overflow !== "hidden", arBtn && arBtn.textContent);
  check("rtl amount stays in the result", arAmt && arAmt.textContent.indexOf("USD 60.00") >= 0 && arAmt.querySelector("bdi"));
  document.documentElement.dir = "ltr";
  document.documentElement.style.fontSize = "";

  const bidi = cardOf("Bidi Cafe");
  const bidiRes = bidi && bidi.querySelector(".er-res");
  const sumBdi = bidiRes && bidiRes.querySelector(".er-sum > bdi");
  const unconfBdi = bidiRes ? Array.from(bidiRes.querySelectorAll(".er-unconf > bdi")).map((el) => el.textContent) : [];
  const num = bidi && bidi.querySelector(".er-head .mono");
  check("bidi: no direction mark reaches the card", bidi && !BIDI.test(bidi.textContent), bidi && JSON.stringify(bidi.textContent));
  check("bidi: summary and details isolated", sumBdi && sumBdi.dir === "auto" && sumBdi.textContent === "Total USD 60.00 for two"
    && !!bidiRes.querySelector("dd > bdi[dir='auto']") && bidiRes.textContent.indexOf("مرحبا at 18:00") >= 0, sumBdi && sumBdi.textContent);
  check("bidi: each unconfirmed detail isolated", unconfBdi.join("|") === "18:30|Table 4", unconfBdi);
  check("bidi: the number reads left to right", num && num.dir === "ltr" && num.textContent === "+1 555 0100", num && num.textContent);
  check("bidi: commitments and hours too", bidiRes && bidiRes.textContent.indexOf("Pick up 18:00") >= 0 && bidiRes.textContent.indexOf("9 to 5") >= 0, bidiRes && bidiRes.textContent);

  check("no page errors", errors.length === 0, errors);
  out.push("DONE " + passed + " passed, " + failed + " failed");
  const pre = document.createElement("pre");
  pre.id = "cardTestOut";
  pre.textContent = out.join("\n");
  document.body.append(pre);
})();
