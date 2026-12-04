/* RecoilSim's Python engine inside a web worker (hosted build only).
   Roles:  main  answers API requests        (handle)
           job   runs one search / export    (runJob), reporting its status as it goes
           eval  scores setups for a job     (evalTask)
   The Python code is the same as the local app's: recoilsim/webapi.py answers requests. */
"use strict";
let py = null, cfg = null, posted = 0;
const say = (m, t) => postMessage(m, t || []);
const getBytes = async (url, what) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`couldn't load ${what} (${r.status})`);
  return new Uint8Array(await r.arrayBuffer());
};

async function boot(c) {
  cfg = c;
  importScripts(`${c.pyodide}pyodide.js`);
  say({ t: "boot", msg: "Starting the simulator engine…" });
  // everything downloads side by side
  const [p, zip, gd, models] = await Promise.all([
    loadPyodide({ indexURL: c.pyodide, packages: ["numpy"] }),
    getBytes(c.engine, "the engine"),
    getBytes(c.data.game, "the gun data"),
    getBytes(c.data.models, "the gun models"),
  ]);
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
}

/* a job's view of the worker pool: same calls as the local app's process pool */
const POOL_PY = `
import json, pickle, time
from recoilsim import optimizer, webapi
from recoilsim.export import BatchJob
from recoilsim.optimizer import OptimizeJob
from recoilsim.webapi import _clean

class _Future:
    """One setup to score: on another worker if there are any, else right here."""
    def __init__(self, pool, fn, args):
        self.pool, self.fn, self.args, self.p, self.v, self.got = pool, fn, args, None, None, False
        if pool.parallel:
            self.p = pool.send(pickle.dumps(args))
    def result(self, timeout=None):
        if not self.got:
            if self.p is not None:
                from pyodide.ffi import run_sync
                self.v = pickle.loads(run_sync(self.p).to_bytes())
            else:
                self.v = self.fn(*self.args)
            self.got, self.p = True, None
            self.pool.tick()
        return self.v
    def cancel(self):
        return True

class _Pool:
    def __init__(self, parallel):
        self.parallel, self.job, self.last = parallel, None, 0.0
    def send(self, data):
        return js_send(to_js_bytes(data))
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

def run_job(kind, body_json, jid, parallel):
    body = json.loads(body_json)
    if isinstance(body.get("settings"), dict):
        app.gd.set_edits(body["settings"])
    pool = _Pool(parallel)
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
async function runJob(m) {
  // scoring on several workers needs Python to wait for them (JSPI); without it the job scores one by one
  let parallel = false;
  await py.runPythonAsync("from pyodide.ffi import can_run_sync\n_can = can_run_sync()");
  if (m.ports && m.ports.length && py.globals.get("_can")) {
    parallel = true;
    evals = m.ports.map((port) => {
      const w = { port, load: 0 };
      port.onmessage = (e) => {
        const p = pending.get(e.data.id); pending.delete(e.data.id); w.load--;
        if (e.data.err) p.rej(new Error(e.data.err)); else p.res(e.data.data);
        pump();
      };
      return w;
    });
  }
  py.globals.set("js_status", (s) => say({ t: "status", id: m.id, status: s }));
  py.globals.set("js_send", (u8) => new Promise((res, rej) => { waiting.push({ id: ++seq, data: u8.slice ? u8.slice() : u8, res, rej }); pump(); }));
  py.globals.set("_job", py.toPy([m.kind, m.body, m.id, parallel]));
  say({ t: "jobmode", id: m.id, parallel, workers: evals.length });
  await py.runPythonAsync(POOL_PY + "\nrun_job(*_job)\n");
}

self.onmessage = async (e) => {
  const m = e.data;
  try {
    if (m.t === "boot") { await boot(m.cfg); say({ t: "ready" }); }
    else if (m.t === "req") {
      const h = py.globals.get("handle");
      const r = h(m.method, m.path, JSON.stringify(m.q || {}), m.raw ? new Uint8Array(m.raw) : undefined);
      const [code, data, ctype, extra] = [r.get(0), r.get(1), r.get(2), r.get(3)];
      const out = typeof data === "string" ? data : data.toJs().slice();
      r.destroy(); h.destroy();
      say({ t: "res", id: m.id, code, data: out, ctype, extra });
    } else if (m.t === "job") await runJob(m);
    else if (m.t === "port") {
      const port = m.port;
      py.runPython("import pickle\nfrom recoilsim import optimizer\ndef ev(b):\n    from pyodide.ffi import to_js\n    return to_js(pickle.dumps(optimizer._eval_task(*pickle.loads(b.to_bytes()))))\n");
      const ev = py.globals.get("ev");
      port.onmessage = (x) => {
        try { const u = ev(x.data.data); port.postMessage({ id: x.data.id, data: u }, [u.buffer]); }
        catch (err) { port.postMessage({ id: x.data.id, err: String(err) }); }
      };
      say({ t: "evalready" });
    }
  } catch (err) {
    const msg = String((err && err.message) || err);
    if (m.t === "req") say({ t: "res", id: m.id, code: 500, data: JSON.stringify({ error: msg.split("\n").filter(Boolean).pop() }), ctype: "application/json", extra: "{}" });
    else say({ t: "fail", what: m.t, id: m.id, error: msg });
  }
};
