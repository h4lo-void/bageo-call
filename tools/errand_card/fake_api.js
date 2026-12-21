// The console's API, faked inside the page for run_card_tests.py. Every request
// is recorded in __T.calls; a case answers the errand requests through __T.pre
// (preflight) and __T.post (create), which return {status, data} or a promise of one.
(function () {
  const T = (window.__T = { calls: [], pre: null, post: null, i18n: __I18N_ALL__ });
  const reply = (status, data) => new Response(JSON.stringify(data), { status, headers: { "Content-Type": "application/json" } });
  window.fetch = async function (url, init) {
    const u = String((url && url.url) || url);
    const method = String((init && init.method) || "GET").toUpperCase();
    let body = null;
    try { body = init && init.body ? JSON.parse(init.body) : null; } catch (_) { body = null; }
    const lang = /\/i18n\/([A-Za-z-]+)\.json/.exec(u);
    if (lang && T.i18n[lang[1]]) return reply(200, { schema: 1, lang: lang[1], strings: T.i18n[lang[1]] });
    if (/\/api\/errands\/preflight/.test(u)) {
      T.calls.push(["preflight", body]);
      const r = await (T.pre ? T.pre(body) : { status: 200, data: { ok: true, missing: [], optional: [] } });
      return reply(r.status || 200, r.data);
    }
    if (/\/api\/errands(\?|$)/.test(u) && method === "POST") {
      T.calls.push(["errands", body]);
      const r = await (T.post ? T.post(body) : { status: 200, data: { ok: true } });
      return reply(r.status || 200, r.data);
    }
    if (/\/api\/errands/.test(u)) return reply(200, { ok: true, errands: [] });
    if (/\/translate/.test(u)) {
      T.calls.push(["translate", method, u, body]);
      const r = await (T.tr ? T.tr(u, body, method) : { status: 200, data: {} });
      return reply(r.status || 200, r.data);
    }
    return reply(200, {});
  };
})();
