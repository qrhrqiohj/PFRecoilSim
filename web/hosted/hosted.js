/* The page's engine: requests to /api/... are answered by the Rust engine running in web workers
   (engine-worker.js), on the site and in the local app alike. HOSTED_CFG says where the engine and
   the data are: written by tools/build_site.py for the site, by recoilsim/server.py for the local
   app (`local: true`: the computer's own data, which it can switch and refresh). The gun list and
   the every-attachment list never depend on the visitor: on the site they're worked out when it's
   built and read from files, so the page can show them before the engine is up; so are the default
   gun's answers a first visit asks for (START.first: the AK-47 with no edits), so the page shows
   it while the engine is still downloading. On the site this is written into the page itself, so
   the engine starts downloading at once; in the local app it's loaded before every other script. Nothing a visitor does leaves their browser (visitors.js, on the site only,
   counts visits and live users with a random ID, and sends nothing else). */
(function () {
  "use strict";
  const C = window.HOSTED_CFG, SRC_KEY = "recoilsim.hosted.source", LOCAL = !!C.local;
  const store = { get(k) { try { return localStorage.getItem(k); } catch (e) { return null; } }, set(k, v) { try { localStorage.setItem(k, v); } catch (e) { /* storage unavailable */ } } };
  // which game data: the local app's own choice; on the site ?data=test|prod in the link, else this
  // visitor's last choice, else live
  const asked = LOCAL ? null : new URLSearchParams(location.search).get("data");
  const pick = LOCAL ? C.source : [asked, store.get(SRC_KEY), "prod"].find((s) => s && C.sources[s] && C.sources[s].available);
  const abs = (p) => new URL(p, document.baseURI).href;
  const host = { source: pick, sources: C.sources, source_locked: !!C.source_locked, version: LOCAL ? C.version : null };
  const cfgFor = (role) => ({ role, host, data: { game: abs(C.data[pick].game), models: abs(C.data[pick].models) },
    rust: { js: abs(C.rust.js), wasm: abs(C.rust.wasm) } });
  const workerUrl = abs(C.worker);
  const START = C.start && C.start[pick];
  const realFetch = window.fetch.bind(window);
  // the site's ready-made answers, asked for at once (side by side with the engine's download)
  const early = (f) => realFetch(f).then((r) => (r.ok ? r.text() : null)).catch(() => null);
  const catalogP = START && START.catalog ? early(START.catalog) : null;
  const firstP = (START && START.first ? early(START.first) : Promise.resolve(null))
    .then((t) => { try { return t ? JSON.parse(t) : {}; } catch (e) { return {}; } });
  // a request's key: method, path and the body with its keys sorted (answer_node.js: the same)
  const canon = (v) => Array.isArray(v) ? `[${v.map(canon).join(",")}]`
    : v && typeof v === "object" ? `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canon(v[k])}`).join(",")}}` : JSON.stringify(v);
  let seq = 0, failed = null;
  const open = new Map(), jobs = new Map();
  let readyRes, readyRej;
  const ready = new Promise((a, b) => { readyRes = a; readyRej = b; });
  ready.catch(() => {});
  window.HOSTED = { ready, source: pick, asked: !!asked, local: LOCAL, jobs, timeoutScale: 5, info: {}, version: C.version };

  const healable = (e) => !LOCAL && /\(404\)|importScripts|NetworkError/.test(e) && window.heal && window.heal();
  function spawn(onmsg, role = "main") {
    const w = new Worker(workerUrl);
    w.onmessage = (e) => onmsg(e.data);
    w.onerror = (e) => onmsg({ t: "fail", what: "boot", error: e.message || "the engine couldn't start" });
    w.postMessage({ t: "boot", cfg: cfgFor(role) });
    return w;
  }
  const t0 = performance.now();
  const main = spawn((m) => {
    // the engine's progress, until the page's own scripts say what they're doing
    if (m.t === "boot") { const b = document.getElementById("bootMsg"); if (b && typeof bootMsg !== "function") b.textContent = m.msg; }
    else if (m.t === "ready") {
      Object.assign(window.HOSTED.info, { bootMs: Math.round(performance.now() - t0), rust: m.rust });
      readyRes();
    }
    else if (m.t === "res") { const r = open.get(m.id); open.delete(m.id); if (r) r.res(m); next(); }
    else if (m.t === "fail" && healable(m.error)) return;
    else if (m.t === "fail") { failed = new Error(`The simulator engine couldn't start: ${m.error}`); readyRej(failed); open.forEach((r) => r.rej(failed)); open.clear(); }
  });

  /* an answer worked out when the site was built (the same for every visitor) */
  const answer = (text) => new Response(text, { status: 200, headers: { "Content-Type": "application/json", "X-Engine": "prebuilt" } });
  async function prebuilt(f, signal) {
    const got = f === START.catalog && catalogP ? await catalogP : null;
    if (got !== null) return answer(got);
    const r = await realFetch(f, { signal });
    if (!r.ok) { if (window.heal) window.heal(); return json({ error: `couldn't load ${f} (${r.status})` }, 502); }
    return answer(await r.text());
  }
  /* the default gun's answers for a first visit, if this request is one of them */
  async function firstAnswer(method, u, body) {
    if (method !== "POST" || u.search || typeof body !== "string") return null;
    let key;
    try { key = `POST ${u.pathname} ${canon(JSON.parse(body))}`; } catch (e) { return null; }
    const t = (await firstP)[key];
    return t === undefined ? null : answer(t);
  }

  /* one request at a time; ones the page has given up on before their turn are skipped */
  const queue = [];
  function next() {
    if (open.size) return;
    while (queue.length) {
      const r = queue.shift();
      if (r.signal && r.signal.aborted) continue;
      open.set(r.id, r);
      main.postMessage({ t: "req", id: r.id, method: r.method, path: r.path, q: r.q, raw: r.raw }, r.raw ? [r.raw] : []);
      return;
    }
  }
  const abortErr = () => new DOMException("The operation was aborted.", "AbortError");
  async function call(method, path, q, raw, signal) {
    await ready;
    if (signal && signal.aborted) throw abortErr();
    return new Promise((res, rej) => {
      const r = { id: ++seq, method, path, q, raw, signal, res, rej };
      if (signal) signal.addEventListener("abort", () => { open.delete(r.id); rej(abortErr()); if (!open.size && !queue.length) return; next(); });
      queue.push(r); next();
    });
  }
  const json = (o, code = 200) => new Response(JSON.stringify(o), { status: code, headers: { "Content-Type": "application/json" } });

  /* ---------------------------------------------------------------- searches and every-gun jobs */
  // helpers score a job's setups side by side. They and the job's worker start with the first job
  // and stay up IDLE_MS after the last one (each holds an engine: ~200 MB), so the next search
  // starts at once. A cancelled job's worker is stopped (the engine can't be interrupted mid-job).
  // ?workers=N sets how many helpers (0: the job scores alone)
  const cores = navigator.hardwareConcurrency || 4;
  const mem = navigator.deviceMemory || 4;
  const wanted = new URLSearchParams(location.search).get("workers");
  const EVALS = wanted !== null ? Math.max(0, Math.min(16, +wanted || 0)) : Math.max(0, Math.min(6, cores - 2, mem - 1));
  const IDLE_MS = 90000;
  const pool = [];  // {w, ready: Promise<bool>}
  let idleTimer = null;
  function idle() {
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => {
      if ([...jobs.values()].some((j) => !j.status.done)) return;
      pool.splice(0).forEach((h) => h.w.terminate());
      if (runner) { runner.w.terminate(); runner = null; }
    }, IDLE_MS);
  }
  function helpers(n) {
    while (pool.length < n) {
      const h = { w: null, ready: null };
      h.ready = new Promise((ok) => {
        h.w = spawn((m) => {
          if (m.t === "ready") ok(true);
          else if (m.t === "fail") { ok(false); h.w.terminate(); const i = pool.indexOf(h); if (i >= 0) pool.splice(i, 1); }
        }, "eval");
      });
      pool.push(h);
    }
    return pool;
  }
  let runner = null;  // {w, ready, busy: job id or null, onmsg}
  function jobWorker() {
    if (runner && !runner.busy) return runner;
    const r = { w: null, ready: null, busy: null, onmsg: null };
    r.ready = new Promise((ok, bad) => {
      r.w = spawn((m) => {
        if (m.t === "ready") ok();
        else if (m.t === "fail" && m.what === "boot") bad(new Error(m.error));
        else if (r.onmsg) r.onmsg(m);
      }, "job");
    });
    r.ready.catch(() => {});
    runner = r;
    return r;
  }
  function cancel(id) {
    for (const [jid, j] of jobs) {
      if ((id && jid !== id) || j.status.done) continue;
      Object.assign(j.status, { done: true, error: "cancelled", stage: "Cancelled" });
      if (j.r && j.r.busy === jid) { j.r.w.terminate(); j.r.busy = null; if (runner === j.r) runner = null; }
    }
    idle();
  }
  function launch(kind, body) {
    for (const [id, j] of jobs) if (j.kind === kind && !j.status.done) cancel(id);
    const id = `h${++seq}-${Date.now().toString(36)}`;
    const j = { kind, mode: null, status: { id, progress: 0, stage: "Starting the search engine…", done: false, error: null, result: null, evaluated: 0, elapsed: 0, step_done: 0, step_total: 0 } };
    jobs.set(id, j);
    if (kind === "batch") Object.assign(j.status, { rows: 0, guns_done: 0, guns_total: 0 });
    const fail = (e) => Object.assign(j.status, { done: true, error: String(e), stage: "Failed" });
    // a job already running (the other kind) keeps its worker: this one gets a fresh one
    clearTimeout(idleTimer);
    const r = jobWorker();
    r.busy = id;
    j.r = r;
    r.onmsg = (m) => {
      if (m.id !== id) return;
      if (m.t === "jobmode") j.mode = m;
      else if (m.t === "status" && !(j.status.done && j.status.error === "cancelled")) j.status = JSON.parse(m.status);
      else if (m.t === "jobdone") { if (runner === r) r.busy = null; else r.w.terminate(); idle(); }
      else if (m.t === "fail") { fail(m.error); r.w.terminate(); if (runner === r) runner = null; idle(); }
    };
    Promise.all([r.ready, ...helpers(EVALS).map((h) => h.ready)]).then((oks) => {
      if (j.status.done) return;
      // a channel per helper for this job
      const ports = [];
      pool.forEach((h, i) => {
        if (!oks[i + 1] || !h.w) return;
        const ch = new MessageChannel();
        h.w.postMessage({ t: "port", port: ch.port2 }, [ch.port2]);
        ports.push(ch.port1);
      });
      r.w.postMessage({ t: "job", id, kind, body, ports }, ports);
    }, (e) => { fail(e); if (runner === r) runner = null; idle(); });
    return json({ id });
  }
  function jobStatus(q) {
    const j = jobs.get(q.id);
    if (!j) return json({ error: "unknown job" }, 404);
    if (j.kind === "batch" && q.table !== "1" && !j.status.done) { const { table, ...s } = j.status; return json(s); }
    return json(j.status);
  }

  /* ---------------------------------------------------------------- the local app's changelog */
  let diffing = null;
  async function localDiff(signal) {
    const r = await realFetch("/api/diff", { signal });
    if (r.status !== 202) return r;  // 202: not kept, here's the stamp to send it back with
    const { stamp } = await r.json();
    diffing = diffing || new Promise((ok, bad) => {
      const w = new Worker(workerUrl);
      const done = (f, v) => { w.terminate(); diffing = null; f(v); };
      w.onmessage = ({ data: m }) => { if (m.t === "diff") done(ok, m.data); else if (m.t === "fail") done(bad, new Error(m.error)); };
      w.onerror = (e) => done(bad, new Error(e.message || "the engine couldn't start"));
      w.postMessage({ t: "boot", cfg: { role: "diff", data: { old: abs(C.data.prod.game), new: abs(C.data.test.game) }, rust: { js: abs(C.rust.js), wasm: abs(C.rust.wasm) } } });
    }).then(async (text) => {
      // kept for next time (the server checks it's still for the same data)
      await realFetch(`/api/diff?stamp=${encodeURIComponent(stamp)}`, { method: "POST", body: text }).catch(() => {});
      return text;
    });
    try {
      return new Response(await diffing, { status: 200, headers: { "Content-Type": "application/json" } });
    } catch (e) {
      return json({ error: `Couldn't work out the changelog: ${e.message}` }, 500);
    }
  }

  /* ---------------------------------------------------------------- fetch("/api/...") */
  window.fetch = async function (input, opt = {}) {
    const url = typeof input === "string" ? input : input.url;
    if (!url.startsWith("/api/")) return realFetch(input, opt);
    const u = new URL(url, "http://x"), q = Object.fromEntries(u.searchParams), method = (opt.method || "GET").toUpperCase();
    if (u.pathname === "/api/job") return jobStatus(q);
    if (u.pathname === "/api/optimize") return launch("search", opt.body || "{}");
    if (u.pathname === "/api/batch") return launch("batch", opt.body || "{}");
    if (u.pathname === "/api/optimize/cancel") { cancel((JSON.parse(opt.body || "{}") || {}).id); return json({ ok: true }); }
    // the local app: which data set and whether it's been updated are the computer's; it keeps the
    // changelog the engine works out (once per game update)
    if (LOCAL && ["/api/stale", "/api/source"].includes(u.pathname)) return realFetch(input, opt);
    if (LOCAL && u.pathname === "/api/diff") return localDiff(opt.signal);
    if (u.pathname === "/api/stale") return json({ stale: false });
    if (u.pathname === "/api/source") {
      const s = JSON.parse(opt.body || "{}").source;
      if (!C.sources[s] || !C.sources[s].available) return json({ error: "That game data isn't on this site." }, 400);
      store.set(SRC_KEY, s);
      if (asked) { const n = new URL(location.href); n.searchParams.delete("data"); history.replaceState(null, "", n); }
      return json({ ok: true, source: s });
    }
    if (u.pathname === "/api/diff") {
      if (!C.diff) return json({ error: "This site doesn't have both game versions." }, 400);
      const r = await realFetch(C.diff, { signal: opt.signal });
      if (!r.ok && window.heal) window.heal();
      return r.ok ? r : json({ error: `couldn't load the changelog (${r.status})` }, 502);
    }
    if (START && u.pathname === "/api/catalog") return prebuilt(START.catalog, opt.signal);
    if (START && u.pathname === "/api/attachments_all") return prebuilt(START.attachments_all, opt.signal);
    if (START && START.first) { const a = await firstAnswer(method, u, opt.body); if (a) return a; }
    let raw = null;
    if (opt.body !== undefined && opt.body !== null) raw = await new Response(opt.body).arrayBuffer();
    const r = await call(method, u.pathname, q, raw, opt.signal);
    return new Response(r.data, { status: r.code, headers: { "Content-Type": r.ctype, ...JSON.parse(r.extra || "{}") } });
  };
})();
