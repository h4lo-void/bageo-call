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
  const orig = window.fetch;
  window.fetch = async function (url, init) {
    const u = String((url && url.url) || url);
    const method = String((init && init.method) || "GET").toUpperCase();
    if (method === "GET" && /\/api\/errands\/?(?:\?|$)/.test(u)) {
      return new Response(JSON.stringify({ ok: true, errands: list }), { status: 200, headers: { "Content-Type": "application/json" } });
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
  const item = (id, role, need, state) => ({ id, role, need, state });

  list.push(base("live", "Live Cafe", "on_call", {
    checklist: {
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
      ],
    },
  }));

  await sleep(200);
  showView("errands");
  await sleep(80);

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
  check("result: decide says what to do", offer && offer.classList.contains("er-ck-decide") && offer.children[1].textContent === "Needs your decision" && offer.querySelector("bdi").textContent === "20:30", offer && offer.textContent);
  check("result: private value is the mask", idRow && idRow.querySelector("bdi") && idRow.querySelector("bdi").textContent === "•••", idRow && idRow.textContent);
  check("result: secret not in the card", res && res.textContent.indexOf(SECRET) < 0, res && res.textContent);
  check("result: unreviewed line is visible", sec && sec.textContent.indexOf(UNREVIEWED) >= 0);
  check("result: reply buttons stay", sec && sec.querySelector(".er-opts") && sec.textContent.indexOf("20:30") >= 0);
  check("result: no new id or data-k", res && !res.querySelector("[id], [data-k]"));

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

  check("no page errors", errors.length === 0, errors);
  out.push("DONE " + passed + " passed, " + failed + " failed");
  const pre = document.createElement("pre");
  pre.id = "cardTestOut";
  pre.textContent = out.join("\n");
  document.body.append(pre);
})();
