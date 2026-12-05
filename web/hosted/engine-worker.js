/* RecoilSim's engine inside a web worker: the Rust engine (crates/, compiled to WebAssembly), on
   the site and in the local app alike. Every answer is the Rust engine's; its golden tests hold it
   to the old Python engine's answers (crates/golden/).
   Roles:  main  answers the page's requests       (request)
           job   runs one search / every-gun job   (runJob), reporting its status as it goes; it
                 can run job after job
           eval  scores setups for jobs            (port): one channel per job, kept between jobs
           kill  works out the Kill ranges page's tables of its data, gzipped, and is done
           diff  works out the changelog between two data sets (data.old, data.new), and is done
                 (these two: the local app, once per game update; the site has them ready-made) */
"use strict";
let cfg = null, rust = null;
const say = (m, t) => postMessage(m, t || []);
const getBytes = async (url, what) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`couldn't load ${what} (${r.status})`);
  return new Uint8Array(await r.arrayBuffer());
};
const gunzip = async (u8) => new Uint8Array(await new Response(new Blob([u8]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer());
const info = { ms: 0 };

const gzip = async (u8) => new Uint8Array(await new Response(new Blob([u8]).stream().pipeThrough(new CompressionStream("gzip"))).arrayBuffer());

/* false when the worker's done (kill, diff) */
async function boot(c) {
  cfg = c;
  const t0 = performance.now();
  say({ t: "boot", msg: c.role === "main" ? "Starting the simulator engine…" : "Starting the search engine…" });
  // the engine's code and the data download side by side
  // (on the site the engine's JavaScript side is part of this file: one download fewer)
  const code = (async () => { if (typeof wasm_bindgen === "undefined") importScripts(c.rust.js); await wasm_bindgen({ module_or_path: c.rust.wasm }); })();
  if (c.role === "diff") {
    const [a, b] = await Promise.all([getBytes(c.data.old, "the live game data"), getBytes(c.data.new, "the test place data")]);
    const [x, y] = await Promise.all([gunzip(a), gunzip(b), code]);
    say({ t: "diff", data: wasm_bindgen.changelog(x, y), ms: Math.round(performance.now() - t0) });
    return false;
  }
  const [gd, models] = await Promise.all([getBytes(c.data.game, "the gun data"), getBytes(c.data.models, "the gun models")]);
  const [g, m] = await Promise.all([gunzip(gd), gunzip(models), code]);
  if (c.role === "main") say({ t: "boot", msg: "Loading guns and attachments…" });
  rust = new wasm_bindgen.RustEngine(g, m);
  const r = crypto.getRandomValues(new Uint32Array(2));
  rust.stir(r[0], r[1]);
  rust.set_host(JSON.stringify(c.host || {}));
  info.ms = Math.round(performance.now() - t0);
  if (c.role === "kill") {
    const z = await gzip(new TextEncoder().encode(rust.kill_profiles(c.source)));
    say({ t: "kill", data: z.buffer, ms: Math.round(performance.now() - t0) }, [z.buffer]);
    return false;
  }
}

/* one setup scored here: what the search wants back */
const evalHere = (s) => { const data = rust.eval(s); return { code: rust.code, data, k: rust.take_k() }; };

/* ------------------------------------------------------------------ jobs */
let evals = [], waiting = [], seq = 0;
const pending = new Map();
function pump() {
  for (const w of evals) {
    if (w.load >= 2 || !waiting.length) continue;
    const t = waiting.shift();
    w.load++; pending.set(t.id, { w, res: t.res, rej: t.rej });
    w.port.postMessage({ t: "eval", id: t.id, data: t.data });
  }
}
function listen(ports) {
  for (const w of evals) w.port.close();  // the last job's helpers
  waiting = []; pending.clear();
  evals = ports.map((port) => {
    const w = { port, load: 0 };
    port.onmessage = (e) => {
      const p = pending.get(e.data.id);
      if (!p) return;
      pending.delete(e.data.id); w.load--;
      if (e.data.err) p.rej(new Error(e.data.err)); else p.res(e.data);
      pump();
    };
    return w;
  });
}

/* a search (SearchJob) or every-gun job (BatchJob): its setups scored on the helper workers, else
   here */
async function runJob(m) {
  const t0 = performance.now();
  const batch = m.kind === "batch";
  const job = batch ? new wasm_bindgen.BatchJob(rust, m.body) : new wasm_bindgen.SearchJob(rust, m.body);
  const parallel = !!(m.ports && m.ports.length);
  listen(parallel ? m.ports : []);
  const remote = (list) => Promise.all(list.map((s) => new Promise((res) => {
    const done = (r) => { job.item_done(); res(r); };
    waiting.push({ id: ++seq, data: s, res: done, rej: () => done(evalHere(s)) });  // a helper that couldn't: here
    pump();
  })));
  const local = async (list) => {
    await Promise.resolve();
    const out = [];
    let t = performance.now();
    for (const s of list) {
      out.push(evalHere(s));
      job.item_done();
      if (performance.now() - t > 100) { await new Promise((r) => setTimeout(r, 0)); t = performance.now(); }
    }
    return out;
  };
  const elapsed = () => Math.round((performance.now() - t0) / 100) / 10;
  // a search's status: SearchJob's plus id / done / result; an every-gun job's is complete (its table
  // included: the page asks for it as it fills)
  const status = (extra) => JSON.stringify(batch
    ? { id: m.id, ...JSON.parse(job.status(true)), elapsed: elapsed(), ...extra }
    : { id: m.id, done: false, error: null, result: null, ...JSON.parse(job.status()), elapsed: elapsed(), ...extra });
  say({ t: "jobmode", id: m.id, parallel, workers: evals.length });
  say({ t: "status", id: m.id, status: status() });
  const timer = setInterval(() => say({ t: "status", id: m.id, status: status() }), batch ? 400 : 200);
  try {
    const out = await job.run(parallel ? remote : local);
    clearInterval(timer);
    if (batch) say({ t: "status", id: m.id, status: JSON.stringify({ id: m.id, ...JSON.parse(out), elapsed: elapsed() }) });
    else say({ t: "status", id: m.id, status: status({ done: true, progress: 1, stage: "Done", result: JSON.parse(out) }) });
  } catch (err) {
    clearInterval(timer);
    say({ t: "status", id: m.id, status: status({ done: true, progress: 1, error: String((err && err.message) || err) }) });
  } finally {
    job.free();
    say({ t: "jobdone", id: m.id });
  }
}

/* ------------------------------------------------------------------ the page's requests */
function request(m) {
  const raw = m.raw ? new Uint8Array(m.raw) : new Uint8Array();
  const data = rust.request(m.method, m.path, JSON.stringify(m.q || {}), raw);
  return { code: rust.code, data: data.buffer, ctype: rust.ctype, extra: rust.extra };
}

/* an eval worker's end of a job's channel */
function serveEvals(port) {
  port.onmessage = (x) => {
    const d = x.data;
    let r;
    try { r = evalHere(d.data); } catch (err) { port.postMessage({ id: d.id, err: String((err && err.message) || err) }); return; }
    port.postMessage({ id: d.id, code: r.code, data: r.data, k: r.k }, r.k ? [r.k.buffer] : []);
  };
}

self.onmessage = async (e) => {
  const m = e.data;
  try {
    if (m.t === "boot") { if (await boot(m.cfg) !== false) say({ t: "ready", rust: { ok: true, ms: info.ms } }); }
    else if (m.t === "req") { const r = request(m); say({ t: "res", id: m.id, ...r }, [r.data]); }
    else if (m.t === "job") await runJob(m);
    else if (m.t === "port") serveEvals(m.port);
  } catch (err) {
    const msg = String((err && err.message) || err);
    if (m.t === "req") say({ t: "res", id: m.id, code: 500, data: new TextEncoder().encode(JSON.stringify({ error: msg.split("\n").filter(Boolean).pop() })).buffer, ctype: "application/json", extra: "{}" });
    else say({ t: "fail", what: m.t, id: m.id, error: msg });
  }
};
