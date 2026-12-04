/* RecoilSim's engines inside a web worker (hosted build only).
   Roles:  main  answers API requests        (request): the Rust engine only; what it can't answer
                 comes back marked "py" and hosted.js asks the py worker (Python only when the
                 site has no Rust engine or it couldn't start)
           py    the Python engine for those requests (editors, 3D model, edited guns...)
           job   runs one search / export    (runJob), reporting its status as it goes: a search
                 on the Rust engine alone (runRustSearch), exports and edited guns in Python
                 (started only then)
           eval  scores setups for a job     (port): the Rust engine only, no Python
   The Python code is the same as the local app's: recoilsim/webapi.py answers requests.
   The Rust engine (crates/, compiled to WebAssembly) gives the same answers far faster: it takes
   the requests it has (RUST_PATHS) and every search's scoring; whatever it can't do (code 501:
   edited guns, the other pages' requests), or if it couldn't start, goes to Python. */
"use strict";
let py = null, cfg = null, rust = null;
const say = (m, t) => postMessage(m, t || []);
const getBytes = async (url, what) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`couldn't load ${what} (${r.status})`);
  return new Uint8Array(await r.arrayBuffer());
};
const gunzip = async (u8) => new Uint8Array(await new Response(new Blob([u8]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer());
const RUST_PATHS = new Set(["/api/simulate", "/api/stats", "/api/oneshot_info", "/api/weapon", "/api/attachment_groups"]);
const rustInfo = { ok: false, ms: 0, error: null };

/* the Rust engine from the downloaded (gzipped) data; null if it can't start (Python does it all) */
async function bootRust(c, gd, models) {
  if (!c.rust) return null;
  const t0 = performance.now();
  try {
    importScripts(c.rust.js);
    await wasm_bindgen({ module_or_path: c.rust.wasm });
    const [g, m] = await Promise.all([gunzip(gd), gunzip(models)]);
    const e = new wasm_bindgen.RustEngine(g, m);
    const r = crypto.getRandomValues(new Uint32Array(2));
    e.stir(r[0], r[1]);
    Object.assign(rustInfo, { ok: true, ms: Math.round(performance.now() - t0) });
    return e;
  } catch (err) {
    rustInfo.error = String((err && err.message) || err);
    console.warn("RecoilSim: the Rust engine couldn't start, Python does everything:", err);
    return null;
  }
}
/* a call into Rust; if it fails (a bug: it stops) Python takes over for good */
function rustCall(f) {
  if (!rust) return null;
  try { return f(rust); } catch (err) {
    console.warn("RecoilSim: the Rust engine failed, Python takes over:", err);
    rustInfo.ok = false; rustInfo.error = String((err && err.message) || err);
    rust = null;
    return null;
  }
}

let data = null;
const getData = (c) => data || (data = Promise.all([getBytes(c.data.game, "the gun data"), getBytes(c.data.models, "the gun models")]));

async function boot(c) {
  cfg = c;
  if (c.role === "py") return bootPython(c, false);
  if (c.rust) {
    // the page's engine, a search's helper, or a job (which only starts Python if it needs it):
    // the Rust engine first
    say({ t: "boot", msg: c.role === "main" ? "Starting the simulator engine…" : "Starting the search engine…" });
    const [gd, models] = await getData(c);
    rust = await bootRust(c, gd, models);
    if (rust || c.role === "eval") return;
  }
  await bootPython(c, false);
}

/* the Python engine (and the Rust one alongside when `withRust`) */
async function bootPython(c, withRust) {
  importScripts(`${c.pyodide}pyodide.js`);
  say({ t: "boot", msg: "Starting the simulator engine…" });
  // everything downloads side by side
  const [p, zip, [gd, models]] = await Promise.all([
    loadPyodide({ indexURL: c.pyodide, packages: ["numpy"] }),
    getBytes(c.engine, "the engine"),
    getData(c),
  ]);
  const rs = withRust ? bootRust(c, gd, models) : null;
  py = p;
  say({ t: "boot", msg: "Loading guns and attachments…" });
  const dir = c.source === "test" ? "/app/data/test" : "/app/data";
  py.FS.mkdirTree("/app/data/test");
  py.unpackArchive(zip, "zip", { extractDir: "/app" });
  py.FS.writeFile(`${dir}/game_data.json.gz`, gd);
  py.FS.writeFile(`${dir}/models.json.gz`, models);
  py.FS.writeFile("/app/data/source.json", JSON.stringify({ source: c.source }));
  py.globals.set("SOURCES_JSON", JSON.stringify(c.sources));
  await py.runPythonAsync(`
import sys, json
sys.path.insert(0, "/app")
from recoilsim import webapi, optimizer
_infos = json.loads(SOURCES_JSON)
webapi.source_info = lambda k: _infos.get(k) or {"available": False}
app = webapi.App()
optimizer._WORKER_GD = app.gd

def handle(method, path, q_json, raw):
    r = webapi.handle(app, method, path, json.loads(q_json), raw.to_bytes() if raw is not None else b"")
    if len(r) == 2:
        return [r[0], json.dumps(r[1], separators=(",", ":")), "application/json", "{}"]
    code, data, ctype, extra = r
    return [code, data, ctype, json.dumps(extra)]
`);
  if (rs) rust = await rs;
}

/* does a request carry edits (Recoil / Gun stats tabs) for its gun? Those need Python */
function edited(body) {
  const s = (body && body.settings) || {};
  return ["recoil_overrides", "stat_overrides"].some((k) => {
    const v = s[k] && s[k][body.weapon];
    return v && (typeof v !== "object" || Object.keys(v).length);
  });
}

/* a job's view of the worker pool: same calls as the local app's process pool */
const POOL_PY = `
import json, pickle, time
import numpy as np
from recoilsim import optimizer, webapi
from recoilsim.export import BatchJob
from recoilsim.optimizer import OptimizeJob
from recoilsim.webapi import _clean

_EDIT_KEYS = ("recoil_overrides", "stat_overrides")

def _rust_args(a):
    """optimizer._eval_task's args as JSON for the Rust engine (the edits go to it separately)."""
    w, atts, settings, metric, runs, seed, ws = a
    s = {k: v for k, v in (settings or {}).items() if k not in _EDIT_KEYS}
    if isinstance(seed, (int, np.integer)) and not isinstance(seed, bool):
        seed = str(int(seed))  # exactly, however big
    return json.dumps([w, atts, s, metric, int(runs), seed, bool(ws)], separators=(",", ":"), allow_nan=False)

def _num(x):
    return float(x) if isinstance(x, str) else x  # "nan" / "inf" / "-inf"

def _rust_result(r):
    """The Rust engine's answer -> what optimizer.evaluate() returns; None if it couldn't."""
    if r is None or r.code != 200:
        return None
    j = json.loads(r.data)
    parts = {k: _num(v) for k, v in j["parts"].items() if k != "batches"}
    if j["parts"].get("batches") is not None:
        parts["batches"] = np.array([[_num(x) for x in row] for row in j["parts"]["batches"]], dtype=np.float64)
    if j.get("K"):
        fifth = np.frombuffer(bytes(r.k.to_py()), dtype=np.uint8).astype(bool).reshape(j["K"]["n"], j["K"]["g"])
    elif j.get("per_run") is not None:
        fifth = np.array([_num(x) for x in j["per_run"]], dtype=np.float64)
    else:
        fifth = None
    return (_num(j["score"]), _num(j["stderr"]), _num(j["third"]), j["summary"], fifth, parts)

class _Future:
    """One setup to score: by the Rust engine (on another worker if there are any, else right
    here), else by Python right here."""
    def __init__(self, pool, fn, args):
        self.pool, self.fn, self.args, self.p, self.v, self.got = pool, fn, args, None, None, False
        self.rs = pool.rust and fn is optimizer._eval_task
        if self.rs:
            try:
                self.js = _rust_args(args[0])
            except (TypeError, ValueError):
                self.rs = False
        if pool.parallel and self.rs:
            self.p = pool.send(self.js)
        elif pool.parallel and not pool.rust:
            self.p = pool.send(to_js_bytes(pickle.dumps(args)))
    def result(self, timeout=None):
        if not self.got:
            v = None
            if self.p is not None:
                from pyodide.ffi import run_sync
                r = run_sync(self.p)
                v = _rust_result(r) if self.rs else pickle.loads(r.to_bytes())
            elif self.rs:
                v = _rust_result(js_eval(self.js))
            if v is None:
                v = self.fn(*self.args)
            self.v, self.got, self.p = v, True, None
            self.pool.tick()
        return self.v
    def cancel(self):
        return True

class _Pool:
    def __init__(self, parallel, rust):
        self.parallel, self.rust, self.job, self.last = parallel, rust, None, 0.0
    def send(self, data):
        return js_send(data)
    def submit(self, fn, *args):
        return _Future(self, fn, args)
    def map(self, fn, *its, **kw):
        return [f.result() for f in [self.submit(fn, *a) for a in zip(*its)]]
    def tick(self, force=False):
        now = time.time()
        if force or now - self.last > 0.2:
            self.last = now
            st = self.job.status(with_table=True) if isinstance(self.job, BatchJob) else self.job.status()
            js_status(json.dumps(_clean(st), separators=(",", ":")))

def to_js_bytes(b):
    from pyodide.ffi import to_js
    return to_js(b)

def run_job(kind, body_json, jid, parallel, rust):
    body = json.loads(body_json)
    if isinstance(body.get("settings"), dict):
        app.gd.set_edits(body["settings"])
    if rust:
        js_edits(json.dumps(app.gd.edits_json(), separators=(",", ":")))
    pool = _Pool(parallel, rust)
    job = BatchJob(app.gd, body) if kind == "batch" else OptimizeJob(app.gd, body)
    job.id, job.kind, job.pool, pool.job = jid, kind, pool, job
    pool.tick(True)
    job._run()
    pool.tick(True)
`;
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
  evals = ports.map((port) => {
    const w = { port, load: 0 };
    port.onmessage = (e) => {
      const p = pending.get(e.data.id); pending.delete(e.data.id); w.load--;
      if (e.data.err) p.rej(new Error(e.data.err)); else p.res(e.data);
      pump();
    };
    return w;
  });
}

/* a search on the Rust engine alone: its candidates scored on the helper workers, else here */
async function runRustSearch(m) {
  const t0 = performance.now();
  const job = new wasm_bindgen.SearchJob(rust, m.body);
  const parallel = !!(m.ports && m.ports.length && m.rustEvals);
  if (parallel) listen(m.ports);
  const here = (s) => rustCall((e) => { const data = e.eval(s); return { code: e.code, data, k: e.take_k() }; })
    || { code: 500, data: JSON.stringify({ error: "the Rust engine stopped" }) };
  const remote = (list) => Promise.all(list.map((s) => new Promise((res) => {
    const done = (r) => { job.item_done(); res(r); };
    waiting.push({ id: ++seq, data: s, res: done, rej: () => done(here(s)) });
    pump();
  })));
  const local = async (list) => {
    await Promise.resolve();
    const out = [];
    let t = performance.now();
    for (const s of list) {
      out.push(here(s));
      job.item_done();
      if (performance.now() - t > 100) { await new Promise((r) => setTimeout(r, 0)); t = performance.now(); }
    }
    return out;
  };
  const status = (extra) => JSON.stringify({ id: m.id, done: false, error: null, result: null, ...JSON.parse(job.status()),
    elapsed: Math.round((performance.now() - t0) / 100) / 10, ...extra });
  say({ t: "jobmode", id: m.id, parallel, workers: parallel ? evals.length : 0, rust: true, search: "rust" });
  say({ t: "status", id: m.id, status: status() });
  const timer = setInterval(() => say({ t: "status", id: m.id, status: status() }), 200);
  try {
    const result = await job.run(parallel ? remote : local);
    clearInterval(timer);
    say({ t: "status", id: m.id, status: status({ done: true, progress: 1, stage: "Done", result: JSON.parse(result) }) });
  } catch (err) {
    clearInterval(timer);
    say({ t: "status", id: m.id, status: status({ done: true, progress: 1, error: String((err && err.message) || err) }) });
  }
}

async function runJob(m) {
  if (m.kind === "search" && rust && !edited(JSON.parse(m.body))) return runRustSearch(m);
  if (!py) await bootPython(cfg, false);
  // scoring on several workers needs Python to wait for them (JSPI); without it the job scores one
  // by one, right here (by the Rust engine if it's running, which is fast anyway)
  let parallel = false;
  await py.runPythonAsync("from pyodide.ffi import can_run_sync\n_can = can_run_sync()");
  if (m.ports && m.ports.length && py.globals.get("_can")) {
    parallel = true;
    listen(m.ports);
  }
  // the eval workers run Rust only: without it here (it failed to start) they can't help
  const useRust = !!rust && (!parallel || !!m.rustEvals);
  if (parallel && !!m.rustEvals !== !!rust) parallel = false;
  py.globals.set("js_status", (s) => say({ t: "status", id: m.id, status: s }));
  py.globals.set("js_send", (d) => {
    const p = new Promise((res, rej) => {
      waiting.push({ id: ++seq, data: typeof d === "string" ? d : d.slice(), res: useRust ? res : (r) => res(r.data), rej }); pump();
    });
    // a Rust helper that couldn't score it: Python does it here instead
    return useRust ? p.catch((err) => ({ code: 500, data: JSON.stringify({ error: String(err) }) })) : p;
  });
  py.globals.set("js_eval", (s) => rustCall((e) => { const data = e.eval(s); return { code: e.code, data, k: e.take_k() }; }));
  py.globals.set("js_edits", (s) => {
    rustCall((e) => e.set_edits(s));
    for (const w of evals) w.port.postMessage({ t: "edits", data: s });
  });
  py.globals.set("_job", py.toPy([m.kind, m.body, m.id, parallel, useRust]));
  say({ t: "jobmode", id: m.id, parallel, workers: parallel ? evals.length : 0, rust: useRust });
  await py.runPythonAsync(POOL_PY + "\nrun_job(*_job)\n");
}

/* a page request: the Rust engine's answer if it has one, else Python's */
function request(m) {
  if (m.method === "POST" && RUST_PATHS.has(m.path)) {
    const body = m.raw ? new TextDecoder().decode(new Uint8Array(m.raw)) : "{}";
    const r = rustCall((e) => { const data = e.handle(m.method, m.path, body); return { code: e.code, data }; });
    if (r && r.code !== 501) return { code: r.code, data: r.data, ctype: "application/json", extra: JSON.stringify({ "X-Engine": "rust" }) };
  }
  // no Python here: the page asks the py worker
  if (!py) return { py: true };
  const h = py.globals.get("handle");
  const r = h(m.method, m.path, JSON.stringify(m.q || {}), m.raw ? new Uint8Array(m.raw) : undefined);
  const [code, data, ctype, extra] = [r.get(0), r.get(1), r.get(2), r.get(3)];
  const out = typeof data === "string" ? data : data.toJs().slice();
  r.destroy(); h.destroy();
  return { code, data: out, ctype, extra };
}

/* an eval worker's end of a job's channel */
function serveEvals(port) {
  if (cfg.rust) {
    port.onmessage = (x) => {
      const d = x.data;
      if (d.t === "edits") { rustCall((e) => e.set_edits(d.data)); return; }
      const r = rustCall((e) => { const data = e.eval(d.data); return { code: e.code, data, k: e.take_k() }; });
      if (!r) port.postMessage({ id: d.id, err: "the Rust engine isn't running" });
      else port.postMessage({ id: d.id, code: r.code, data: r.data, k: r.k }, r.k ? [r.k.buffer] : []);
    };
    return;
  }
  // a site built without the Rust engine: Python scores here as well
  py.runPython("import pickle\nfrom recoilsim import optimizer\ndef ev(b):\n    from pyodide.ffi import to_js\n    return to_js(pickle.dumps(optimizer._eval_task(*pickle.loads(b.to_bytes()))))\n");
  const ev = py.globals.get("ev");
  port.onmessage = (x) => {
    try { const u = ev(x.data.data); port.postMessage({ id: x.data.id, data: u }, [u.buffer]); }
    catch (err) { port.postMessage({ id: x.data.id, err: String(err) }); }
  };
}

self.onmessage = async (e) => {
  const m = e.data;
  try {
    if (m.t === "boot") { await boot(m.cfg); say({ t: "ready", rust: { ...rustInfo }, python: !!py }); }
    else if (m.t === "req") say({ t: "res", id: m.id, ...request(m) });
    else if (m.t === "job") await runJob(m);
    else if (m.t === "port") { serveEvals(m.port); say({ t: "evalready", rust: !!rust }); }
  } catch (err) {
    const msg = String((err && err.message) || err);
    if (m.t === "req") say({ t: "res", id: m.id, code: 500, data: JSON.stringify({ error: msg.split("\n").filter(Boolean).pop() }), ctype: "application/json", extra: "{}" });
    else say({ t: "fail", what: m.t, id: m.id, error: msg });
  }
};
