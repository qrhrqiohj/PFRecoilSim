/* Hosted build: there's no server, so requests to /api/... are answered by the
   engines running in web workers (engine-worker.js): the Rust engine in the main worker, and
   Python in a worker of its own (started in the background) for what Rust can't answer. The gun
   list and the every-attachment list never depend on the visitor: tools/build_site.py worked them
   out with the Python engine, and they're read from those files. The rest of the page is
   exactly the local app's. Loaded before every other script; HOSTED_CFG is written by
   tools/build_site.py. Nothing a visitor does leaves their browser
   (visitors.js counts visits and live users with a random ID, and sends nothing else). */
(function () {
  "use strict";
  const C = window.HOSTED_CFG, SRC_KEY = "recoilsim.hosted.source";
  const store = { get(k) { try { return localStorage.getItem(k); } catch (e) { return null; } }, set(k, v) { try { localStorage.setItem(k, v); } catch (e) { /* storage unavailable */ } } };
  // which game data: ?data=test|prod in the link, else this visitor's last choice, else live
  const asked = new URLSearchParams(location.search).get("data");
  const pick = [asked, store.get(SRC_KEY), "prod"].find((s) => s && C.sources[s] && C.sources[s].available);
  const abs = (p) => new URL(p, document.baseURI).href;
  const cfgFor = (role) => ({ role, pyodide: C.pyodide, engine: abs(C.engine), source: pick, sources: C.sources, data: { game: abs(C.data[pick].game), models: abs(C.data[pick].models) },
    rust: C.rust && !noRust ? { js: abs(C.rust.js), wasm: abs(C.rust.wasm) } : null });
  const workerUrl = abs(C.worker);
  // ?rust=0: everything by the Python engine (to compare the two)
  const noRust = new URLSearchParams(location.search).get("rust") === "0";
  const START = C.start && C.start[pick] && C.rust && !noRust ? C.start[pick] : null;
  let seq = 0, failed = null;
  const open = new Map(), jobs = new Map();
  let readyRes, readyRej;
  const ready = new Promise((a, b) => { readyRes = a; readyRej = b; });
  ready.catch(() => {});
  window.HOSTED = { ready, source: pick, asked: !!asked, jobs, timeoutScale: 5, info: {}, version: C.version };

  function spawn(onmsg, role = "main") {
    const w = new Worker(workerUrl);
    w.onmessage = (e) => onmsg(e.data);
    w.onerror = (e) => onmsg({ t: "fail", what: "boot", error: e.message || "the engine couldn't start" });
    w.postMessage({ t: "boot", cfg: cfgFor(role) });
    return w;
  }
  const t0 = performance.now();
  const main = spawn((m) => {
    if (m.t === "boot") { const b = document.getElementById("bootMsg"); if (b) b.textContent = m.msg; }
    else if (m.t === "ready") {
      Object.assign(window.HOSTED.info, { bootMs: Math.round(performance.now() - t0), rust: m.rust });
      readyRes();
      // Python for the editors, the 3D view and edited guns: started now, in its own worker, so
      // it's there when it's needed without holding anything up
      if (!m.python) setTimeout(() => python().catch(() => {}), 1500);
    }
    else if (m.t === "res" && m.py) {
      const r = open.get(m.id);
      if (!r) { next(); return; }
      viaPython(r).then((x) => { open.delete(r.id); r.res(x); next(); }, (e) => { open.delete(r.id); r.rej(e); next(); });
    }
    else if (m.t === "res") { const r = open.get(m.id); open.delete(m.id); if (r) r.res(m); next(); }
    else if (m.t === "fail" && /\(404\)|importScripts|NetworkError/.test(m.error) && window.heal && window.heal()) return;
    else if (m.t === "fail") { failed = new Error(`The simulator engine couldn't start: ${m.error}`); readyRej(failed); open.forEach((r) => r.rej(failed)); open.clear(); }
  });

  /* the Python engine's worker: what the Rust engine can't answer */
  let pyW = null, pyReady = null;
  const pyOpen = new Map();
  function python() {
    if (!pyReady) {
      const t1 = performance.now();
      pyReady = new Promise((ok, bad) => {
        pyW = spawn((m) => {
          if (m.t === "ready") { window.HOSTED.info.pythonMs = Math.round(performance.now() - t1); ok(); }
          else if (m.t === "res") { const f = pyOpen.get(m.id); pyOpen.delete(m.id); if (f) f(m); }
          else if (m.t === "fail" && /\(404\)|importScripts|NetworkError/.test(m.error) && window.heal && window.heal()) return;
          else if (m.t === "fail") { const e = new Error(`The simulator engine couldn't start: ${m.error}`); bad(e); pyOpen.forEach((f, id) => f({ id, code: 500, data: JSON.stringify({ error: e.message }), ctype: "application/json", extra: "{}" })); pyOpen.clear(); }
        }, "py");
      });
    }
    return pyReady;
  }
  async function viaPython(r) {
    await python();
    return new Promise((res) => { pyOpen.set(r.id, res); pyW.postMessage({ t: "req", id: r.id, method: r.method, path: r.path, q: r.q, raw: r.raw }); });
  }
  /* an answer tools/build_site.py worked out (the same for every visitor) */
  async function prebuilt(f, signal) {
    const r = await realFetch(f, { signal });
    if (!r.ok) { if (window.heal) window.heal(); return json({ error: `couldn't load ${f} (${r.status})` }, 502); }
    return new Response(await r.text(), { status: 200, headers: { "Content-Type": "application/json", "X-Engine": "prebuilt" } });
  }

  /* one request at a time; ones the page has given up on before their turn are skipped */
  const queue = [];
  function next() {
    if (open.size) return;
    while (queue.length) {
      const r = queue.shift();
      if (r.signal && r.signal.aborted) continue;
      open.set(r.id, r);
      main.postMessage({ t: "req", id: r.id, method: r.method, path: r.path, q: r.q, raw: r.raw });
      return;
    }
  }
  const abortErr = () => new DOMException("The operation was aborted.", "AbortError");
  async function call(method, path, q, raw, signal) {
    await ready;
    if (signal && signal.aborted) throw abortErr();
    return new Promise((res, rej) => {
      const r = { id: ++seq, method, path, q, raw, signal, res, rej };
      if (signal) signal.addEventListener("abort", () => { open.delete(r.id) ; rej(abortErr()); if (!open.size && !queue.length) return; next(); });
      queue.push(r); next();
    });
  }
  const json = (o, code = 200) => new Response(JSON.stringify(o), { status: code, headers: { "Content-Type": "application/json" } });

  /* ---------------------------------------------------------------- searches and every-gun exports */
  const cores = navigator.hardwareConcurrency || 4;
  const mem = navigator.deviceMemory || 4;
  // extra workers need the browser to let Python wait for them (JSPI); ?workers=0 turns them off.
  // With the Rust engine they run only Rust (light: no Python in them)
  const wanted = new URLSearchParams(location.search).get("workers");
  const EVALS = wanted !== null ? Math.max(0, Math.min(12, +wanted || 0)) : Math.max(0, Math.min(6, cores - 2, mem - 1));
  const JSPI = "Suspending" in WebAssembly;
  const rustOn = !!(C.rust && !noRust);
  // a search on the Rust engine waits for its helpers itself; Python (exports, edited guns) needs JSPI for that
  const editedGun = (b) => { const s = (b && b.settings) || {}; return ["recoil_overrides", "stat_overrides"].some((k) => { const v = s[k] && s[k][b.weapon]; return v && (typeof v !== "object" || Object.keys(v).length); }); };
  const helpersFor = (kind, body) => { let b = {}; try { b = JSON.parse(body); } catch (e) { /* the job reports it */ } return (rustOn && kind === "search" && !editedGun(b)) || JSPI ? EVALS : 0; };
  function stop(j) { j.workers.forEach((w) => w.terminate()); j.workers = []; }
  function cancel(id) {
    for (const [jid, j] of jobs) {
      if ((id && jid !== id) || j.status.done) continue;
      stop(j);
      Object.assign(j.status, { done: true, error: "cancelled", stage: "Cancelled" });
    }
  }
  function launch(kind, body) {
    for (const [id, j] of jobs) if (j.kind === kind && !j.status.done) cancel(id);
    const id = `h${++seq}-${Date.now().toString(36)}`;
    const j = { kind, workers: [], mode: null, status: { id, progress: 0, stage: "Starting the search engine…", done: false, error: null, result: null, evaluated: 0, elapsed: 0, step_done: 0, step_total: 0 } };
    jobs.set(id, j);
    if (kind === "batch") Object.assign(j.status, { rows: 0, guns_done: 0, guns_total: 0 });
    const fail = (e) => { stop(j); Object.assign(j.status, { done: true, error: String(e), stage: "Failed" }); };
    const ports = [], evalReady = [];
    const n = helpersFor(kind, body);
    for (let i = 0; i < n; i++) {
      const ch = new MessageChannel();
      ports.push(ch.port1);
      evalReady.push(new Promise((ok) => {
        const w = spawn((m) => {
          if (m.t === "ready") w.postMessage({ t: "port", port: ch.port2 }, [ch.port2]);
          else if (m.t === "evalready") ok(true);
          else if (m.t === "fail") fail(m.error);
        }, "eval");
        j.workers.push(w);
      }));
    }
    const w = spawn((m) => {
      if (m.t === "ready") Promise.all(evalReady).then(() => { if (!j.status.done) w.postMessage({ t: "job", id, kind, body, ports, rustEvals: rustOn }, ports); });
      else if (m.t === "jobmode") j.mode = m;
      else if (m.t === "status" && !(j.status.done && j.status.error === "cancelled")) { j.status = JSON.parse(m.status); if (j.status.done) stop(j); }
      else if (m.t === "fail") fail(m.error);
    }, "job");
    j.workers.push(w);
    return json({ id });
  }
  function jobStatus(q) {
    const j = jobs.get(q.id);
    if (!j) return json({ error: "unknown job" }, 404);
    if (j.kind === "batch" && q.table !== "1" && !j.status.done) { const { table, ...s } = j.status; return json(s); }
    return json(j.status);
  }

  /* ---------------------------------------------------------------- fetch("/api/...") */
  const realFetch = window.fetch.bind(window);
  window.fetch = async function (input, opt = {}) {
    const url = typeof input === "string" ? input : input.url;
    if (!url.startsWith("/api/")) return realFetch(input, opt);
    const u = new URL(url, "http://x"), q = Object.fromEntries(u.searchParams), method = (opt.method || "GET").toUpperCase();
    if (u.pathname === "/api/stale") return json({ stale: false });
    if (u.pathname === "/api/job") return jobStatus(q);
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
    if (u.pathname === "/api/optimize") return launch("search", opt.body || "{}");
    if (u.pathname === "/api/batch") return launch("batch", opt.body || "{}");
    if (u.pathname === "/api/optimize/cancel") { cancel((JSON.parse(opt.body || "{}") || {}).id); return json({ ok: true }); }
    let raw = null;
    if (opt.body !== undefined && opt.body !== null) raw = await new Response(opt.body).arrayBuffer();
    const r = await call(method, u.pathname, q, raw, opt.signal);
    return new Response(r.data, { status: r.code, headers: { "Content-Type": r.ctype, ...JSON.parse(r.extra || "{}") } });
  };
})();
