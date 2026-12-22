// Result card on an errand (calls.html and standalone.html).
// Checklist progress and the result table are gone. These cover the result
// that remains, including RTL, large type, and an old record that still
// carries checklist fields. Numbers and names are made up.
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

  list.push(base("old", "Old Cafe", "done", {
    checklist: { items: [{ id: "time", state: "confirmed" }] },
    result: {
      outcome: "done", summary: "They are open", details: "Open until 9",
      unconfirmed: ["4:30"], follow_up: "None",
      warnings: ["ai_number:phone"],
      checklist_lines: [{ item: "time", label: "Time", value: SECRET, status: "confirmed" }],
    },
  }));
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
      warnings: ["ai_answered:deposit"],
      checklist_lines: [{ item: "time", label: "Time", value: SECRET, status: "confirmed" }],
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

  await sleep(200);
  if (typeof setLang === "function") setLang("en");
  if (typeof showView === "function") showView("errands");
  await sleep(80);

  const old = cardOf("Old Cafe");
  const oldRes = old && old.querySelector(".er-res");
  check("old result: no checklist table or warning", oldRes && !oldRes.querySelector(".er-ck") && !oldRes.querySelector(".er-ck-warn") && !document.querySelector(".er-ck-progress"));
  check("old result: summary and details stay", oldRes && oldRes.textContent.indexOf("They are open") >= 0 && oldRes.textContent.indexOf("Open until 9") >= 0 && oldRes.textContent.indexOf("4:30") >= 0, oldRes && oldRes.textContent);
  check("old result: secret from a leftover line is not shown", old && old.textContent.indexOf(SECRET) < 0, old && old.textContent);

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
  check("over: leftover checklist line is not shown", over && !over.querySelector(".er-ck") && over.textContent.indexOf(SECRET) < 0);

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
  check("rtl: result follows the page", arAmt && getComputedStyle(arAmt).direction === "rtl", arAmt && getComputedStyle(arAmt).direction);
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
