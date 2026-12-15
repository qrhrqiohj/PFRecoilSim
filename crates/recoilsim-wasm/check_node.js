/* The WebAssembly build against numpy's own numbers (crates/recoilsim-core/tests/data/numpy_rng.json):
   same check as the Rust tests, but through the compiled .wasm and its JS bindings.
     node crates/recoilsim-wasm/check_node.js <dir with the wasm-bindgen --target nodejs output> */
"use strict";
const path = require("path");
const fs = require("fs");
const dir = path.resolve(process.argv[2] || "pkg-node");
const w = require(path.join(dir, "recoilsim_wasm.js"));
const golden = JSON.parse(fs.readFileSync(path.join(__dirname, "..", "recoilsim-core", "tests", "data", "numpy_rng.json"), "utf8"));

// a seed of any size -> its 32-bit words, least significant first
const words = (s) => { let n = BigInt(s); const out = []; do { out.push(Number(n & 0xffffffffn)); n >>= 32n; } while (n > 0n); return Uint32Array.from(out); };
const bits = (x) => { const b = new DataView(new ArrayBuffer(8)); b.setFloat64(0, x, true); return b.getBigUint64(0, true).toString(); };

let bad = 0, checked = 0;
for (const c of golden.cases) {
  const ws = words(c.seed);
  const r = w.numpy_random(ws, c.random.length);
  r.forEach((x, i) => { checked++; if (bits(x) !== c.random[i]) { bad++; console.log(`seed ${c.seed} random[${i}]: ${bits(x)} != ${c.random[i]}`); } });
  for (const [key, high] of [["integers_100000", 100000], ["integers_3000", 3000]]) {
    const got = Array.from(w.numpy_integers(ws, 0n, BigInt(high), c[key].length), Number);
    got.forEach((x, i) => { checked++; if (x !== c[key][i]) { bad++; console.log(`seed ${c.seed} ${key}[${i}]: ${x} != ${c[key][i]}`); } });
  }
}
console.log(`engine ${w.engine_version()}: ${checked} numbers checked, ${bad} different`);

/* the engine itself, through the .wasm: the page's requests, search evaluations, searches, every-gun
   jobs, the Kill ranges tables and the changelog against the native engine's answers (crates/golden/,
   from `cargo run --release -p recoilsim-core --example golden`). Numbers may differ in the last
   bits only: the .wasm has its own sin / cos / exp / pow, a unit in the last place off at times. */
const zlib = require("zlib");
const root = path.join(__dirname, "..", "..");
const gz = (p) => (fs.existsSync(p) ? JSON.parse(zlib.gunzipSync(fs.readFileSync(p)).toString("utf8")) : null);
const close = (a, b, tol = 1e-9) => Math.abs(a - b) <= tol * Math.max(Math.abs(a), Math.abs(b), 1);
function same(a, b, at, errs, tol = 1e-9) {
  if (a === "nan" && b === null) return;
  if (typeof a === "number" && typeof b === "number") { if (!close(a, b, tol)) errs.push(`${at}: ${a} vs ${b}`); return; }
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) { errs.push(`${at}: length ${a.length} vs ${b.length}`); return; }
    a.forEach((x, i) => same(x, b[i], `${at}[${i}]`, errs, tol)); return;
  }
  if (a && b && typeof a === "object" && typeof b === "object") {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
      if (k === "elapsed") continue;
      if (a[k] == null && b[k] == null) continue;
      if (!(k in a) || !(k in b)) { errs.push(`${at}.${k}: missing`); continue; }
      same(a[k], b[k], `${at}.${k}`, errs, tol);
    }
    return;
  }
  if (a !== b) errs.push(`${at}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`);
}
let engineBad = 0;
(async () => {
if (w.RustEngine) {
  for (const [src, dir] of [["prod", "data"], ["test", "data/test"]]) {
    const gamePath = path.join(root, dir, "game_data.json.gz");
    const api = gz(path.join(root, "crates", "golden", `api_${src}.json.gz`));
    const ev = gz(path.join(root, "crates", "golden", `eval_${src}.json.gz`));
    if (!fs.existsSync(gamePath) || !api) continue;
    const t0 = Date.now();
    const models = path.join(root, dir, "models.json.gz");
    const eng = new w.RustEngine(zlib.gunzipSync(fs.readFileSync(gamePath)), fs.existsSync(models) ? zlib.gunzipSync(fs.readFileSync(models)) : new Uint8Array());
    const loadMs = Date.now() - t0;
    let n = 0;
    const t1 = Date.now();
    for (const c of api.cases) {
      const got = JSON.parse(eng.handle("POST", c.path, JSON.stringify(c.body)));
      const errs = [];
      if (eng.code !== c.code) errs.push(`code ${eng.code} vs ${c.code}`);
      // the 3D view's part placements are rounded to 5 places after rotations (sin / cos): one
      // right on a rounding boundary can come out a unit apart
      else same(got, c.result, "", errs, c.path === "/api/model" ? 1.1e-5 : 1e-9);
      n++;
      if (errs.length) { engineBad++; console.log(`${src} ${c.path} ${c.body.weapon || c.body.name}:\n    ${errs.slice(0, 6).join("\n    ")}`); }
    }
    for (const c of (ev && ev.cases) || []) {
      // the edits come with the settings
      const got = JSON.parse(eng.eval(JSON.stringify([c.weapon, c.attachments, c.settings, c.metric, c.runs, c.seed, c.want_summary])));
      const k = eng.take_k();
      const errs = [];
      for (const key of Object.keys(c.result)) if (key !== "K") same(got[key], c.result[key], key, errs);
      if (!!k !== !!c.result.K) errs.push("K present differs");
      else if (k) {
        const ones = k.reduce((s, x) => s + x, 0);
        if (ones !== c.result.K.ones || got.K.n !== c.result.K.shape[0]) errs.push(`K ${got.K.n}x${got.K.g} ${ones} vs ${c.result.K.shape} ${c.result.K.ones}`);
      }
      n++;
      if (errs.length) { engineBad++; console.log(`${src} eval ${c.weapon} ${c.metric}:\n    ${errs.slice(0, 6).join("\n    ")}`); }
    }
    // GET requests and an every-gun job (BatchJob), as the site's workers run them
    const cat = JSON.parse(new TextDecoder().decode(eng.request("GET", "/api/catalog", "{}", new Uint8Array())));
    if (eng.code !== 200 || !cat.classes || !cat.metrics) { engineBad++; console.log(`${src} /api/catalog: ${eng.code}`); }
    const ex = gz(path.join(root, "crates", "golden", `export_${src}.json.gz`));
    const batches = ((ex && ex.cases) || []).filter((x) => x.kind === "batch");
    for (const c of [batches.find((x) => x.body.kind === "stats"), batches.find((x) => x.body.kind === "best")].filter(Boolean)) {
      const t2 = Date.now();
      const job = new w.BatchJob(eng, JSON.stringify(c.body));
      const batch = async (list) => list.map((s) => { const data = eng.eval(s); const r = { code: eng.code, data, k: eng.take_k() }; job.item_done(); return r; });
      const st = JSON.parse(await job.run(batch));
      const errs = [];
      for (const k of ["error", "guns_done", "guns_total", "rows", "table"]) same(st[k], c.result[k], k, errs);
      if (errs.length) { engineBad++; console.log(`${src} batch ${c.body.kind}:\n    ${errs.slice(0, 6).join("\n    ")}`); }
      console.log(`${src}: every-gun ${c.body.kind} job on ${c.body.weapons.length} guns in ${Date.now() - t2} ms, ${errs.length ? "DIFFERENT" : "same as native"}`);
      job.free();
    }
    console.log(`${src}: engine loaded in ${loadMs} ms; ${n} requests and evaluations in ${Date.now() - t1} ms, ${engineBad} different`);
    // two whole searches through SearchJob (scored here, as a browser without helper workers does)
    const se = gz(path.join(root, "crates", "golden", `search_${src}.json.gz`));
    for (const c of ((se && se.cases) || []).slice(0, 2)) {
      if (c.error) continue;
      const t2 = Date.now();
      const job = new w.SearchJob(eng, JSON.stringify(c.request));
      const batch = async (list) => list.map((s) => { const data = eng.eval(s); const r = { code: eng.code, data, k: eng.take_k() }; job.item_done(); return r; });
      let got;
      try { got = JSON.parse(await job.run(batch)); } catch (err) { engineBad++; console.log(`${src} search ${c.request.weapon}: ${err}`); continue; }
      const errs = [];
      same(got, c.result, "", errs);
      const st = JSON.parse(job.status());
      if (st.evaluated !== c.evaluated) errs.push(`evaluated ${st.evaluated} vs ${c.evaluated}`);
      if (errs.length) { engineBad++; console.log(`${src} search ${c.request.weapon} ${c.request.metric}:\n    ${errs.slice(0, 6).join("\n    ")}`); }
      console.log(`${src}: search ${c.request.weapon} ${c.request.metric}: ${st.evaluated} setups in ${Date.now() - t2} ms, ${errs.length ? "DIFFERENT" : "same as native"}`);
      job.free();
    }
    eng.free();
    // the Kill ranges page's tables, on an engine of their own (as the local app's kill worker)
    const kg = gz(path.join(root, "crates", "golden", `kill_${src}.json.gz`));
    if (kg) {
      const t3 = Date.now();
      const ke = new w.RustEngine(zlib.gunzipSync(fs.readFileSync(gamePath)), fs.existsSync(models) ? zlib.gunzipSync(fs.readFileSync(models)) : new Uint8Array());
      const got = JSON.parse(ke.kill_profiles(src));
      ke.free();
      const errs = [];
      same(got, kg.profiles, "", errs);
      if (errs.length) { engineBad++; console.log(`${src} kill tables:\n    ${errs.slice(0, 6).join("\n    ")}`); }
      console.log(`${src}: kill tables of ${got.guns.length} guns in ${Date.now() - t3} ms (native ${kg.seconds} s), ${errs.length ? "DIFFERENT" : "same as native"}`);
    }
  }
  // the changelog live -> test place
  const dg = gz(path.join(root, "crates", "golden", "diff.json.gz"));
  if (dg && w.changelog) {
    const t4 = Date.now();
    const got = JSON.parse(w.changelog(zlib.gunzipSync(fs.readFileSync(path.join(root, "data", "game_data.json.gz"))), zlib.gunzipSync(fs.readFileSync(path.join(root, "data", "test", "game_data.json.gz")))));
    const errs = [];
    same(got, dg.changelog, "", errs);
    if (errs.length) { engineBad++; console.log(`changelog:\n    ${errs.slice(0, 6).join("\n    ")}`); }
    console.log(`changelog in ${Date.now() - t4} ms (native ${dg.seconds} s), ${errs.length ? "DIFFERENT" : "same as native"}`);
  }
}
process.exit(bad || engineBad ? 1 : 0);
})();
