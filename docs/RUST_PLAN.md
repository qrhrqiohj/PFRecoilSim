# Moving RecoilSim's engine to Rust (WebAssembly): feasibility and plan

*4 December 2026. Written from measurements on this PC and the live site, plus a working prototype of
the simulation hot loop (`docs/rust-prototype/`).*

## Status

**Phase 0 is done (4 December 2026).**

- **Toolchain:** Rust 1.100.1 (MSVC, using the Build Tools 2022 already on this PC), the
  `wasm32-unknown-unknown` target, and `wasm-bindgen-cli` 0.2.130.
- **Workspace:** `Cargo.toml` at the root, with two crates:
  - `crates/recoilsim-core`: the engine, no browser code;
  - `crates/recoilsim-wasm`: the browser wrapper.
- **numpy's random numbers in Rust** (`crates/recoilsim-core/src/rng.rs`): PCG64 and SeedSequence,
  `random()`, and `integers()`. They're identical to numpy **bit for bit** for 12 seeds (seeds over
  2^64 included) in:
  - native Rust: `cargo test`;
  - the WebAssembly build in Node: `crates/recoilsim-wasm/check_node.js`;
  - the browser: a local test page, 204 / 204 numbers the same; the module loads in 9 ms and draws
    10 million numbers in about 105 ms.
- **Golden data:** `python tools/golden.py` writes:
  - numpy's numbers, kept in git;
  - every gun (bare, aimed, 50 studs) plus 7 variations (hip fire, crouch + controller, drop at 300
    studs, attachments, burst, shotgun from the hip, replay track), run through the Python engine:
    compiled stats, recoil, animations, pose, shot plan, and exact impacts, hit parts, damage and
    travel times. That's 309 prod and 314 test cases in `crates/golden/`, which isn't in git
    because it depends on the data.
- **Build:** `python tools/build_wasm.py` builds the WebAssembly module, generates its JS
  bindings, and checks the build against numpy.

**Commands**

```
cargo test -p recoilsim-core        Rust tests (numpy numbers, golden files)
python tools/golden.py              refresh the golden data (after a data update or an engine change)
python tools/build_wasm.py          build target/wasm-pkg/web (+ node) and check it
```

**Next: phase 1** (load the data and compile setups, `plan_shots`, springs, `simulate`), checked
case by case against `crates/golden/`.

## Short answer

**Yes, it's possible, and it's worth doing.** GitHub Pages can host it as it stands. WebAssembly
(`.wasm`) files are ordinary static files, and nothing about the hosting has to change.

- **Best setup search:** the AK12 "thorough" search would go from about **48 s** on the live site to
  an estimated **3–5 s**.
- **Pattern simulation:** **8–12× faster** per setup.
- **Every browser gets parallel searches.** Today that needs JSPI support.
- **The page starts almost instantly.** Today it takes about 4 s with a warm cache, longer on a first
  visit, because it downloads and boots Python.

The recommended route is **not a big-bang rewrite**. Build one Rust engine crate, port it in phases,
and check every phase against the Python engine, which stays the reference. Most of the work is
keeping results identical, not raw speed. There's a reliable way to do that: reproduce numpy's
random number generator exactly, so Python and Rust can be compared number for number.

---

## 1. How the site runs today

- The hosted build has **no server code**. `web/hosted/engine-worker.js` loads **Pyodide 0.28.3**
  (CPython compiled to WebAssembly) and **numpy** from jsDelivr. It then unpacks the whole `recoilsim`
  Python package (`engine.zip`) into it and answers every `fetch("/api/...")` from the page with
  `recoilsim/webapi.py`, the same code the local app runs.
- **Searches** use one job worker plus up to 6 "eval" workers, each running its own copy of Python.
  The job worker can only wait on the others through **JSPI** (`WebAssembly.Suspending`). Without
  JSPI, a search scores setups one at a time.
- **Prebuilt at publish time, no engine needed:** the changelog (`diff.*.json`) and the kill profiles.
  The Kill ranges page already does its work in JavaScript (`kill-worker.js`).
- **The only third-party dependency is numpy.** No scipy or anything heavier, so everything is portable.

### Measured

| What | Python (native, 1 core) | Python in the site (Pyodide) | JS prototype (scalar loops) |
|---|---|---|---|
| AK12, 200 mags (one search candidate) | 25.6 ms | 35–37 ms | **3.05 ms** |
| AK12, 3000 mags (one finalist) | 169 ms | – | **33 ms** |
| M4A1, 200 / 3000 mags | 27.7 / 183 ms | – | **3.3 / 41 ms** |
| Remington 870, 200 / 3000 mags | 21.3 / 278 ms | – | **2.8 / 23 ms** |
| AK12 thorough accuracy search (4,794 setups) | 146.5 s | **47.8 s** (Chrome, 6 workers) | (est.) see §2 |
| Page boot, engine ready (warm cache) | – | 4.1 s | – |

- The simulation rows time `simulate()` alone. Scoring adds to it:
  - accuracy goals: about 2 ms;
  - First STK goals: about 20–40 ms (Remington 870 `stk_torso`: 61 ms in total, of which about 40 ms
    is `one_shot_profile`).
- The prototype's climb and spread agree with Python's to within run-to-run noise on all three guns.
  For example, the AK12 at 3000 mags: Python climb 2.5410 / spread 0.3806, prototype 2.5394 / 0.3811.
  So the model ports cleanly.

### Why it's slow now

The engine is vectorised over the runs (mag dumps) with numpy. Each shot runs about 30 numpy
operations per spring group, whether there are 200 runs or 3000. With the search's 200 runs per
candidate, each operation handles a tiny array, so most of the time goes on Python and numpy call
overhead, not maths. The profile shows that `aa_to_mat` alone is called 120 times per setup.
Compiled code loops over runs and shots directly and pays no per-call overhead.

---

## 2. Expected gains

- **Per setup:** the untuned JavaScript prototype is already 8–12× faster than the site's
  Python. Rust compiled to WebAssembly should be at least that fast, typically 1–1.5× faster than JS
  for this kind of loop, plus SIMD later.
- **Best setup search:**
  - Native Python averages 30.5 ms per evaluated setup. At the prototype's ratio that's about 4 ms,
    or about 18 s of work on one core.
  - Spread over 6 workers, that's **about 3–5 s**, against **47.8 s** today: roughly **10–15× faster**.
  - First STK goals gain at least as much once the one-shot scoring is ported, since that's numpy-heavy too.
- **Every-gun export:** it runs a quick search for every gun, so it gets the same factor.
- **Start-up:** a wasm engine is about 0.3–0.8 MB, against Pyodide plus numpy at several MB. The
  page would be ready in well under a second instead of about 4 s, or longer on a first visit.
- **Parallel everywhere:** the Rust engine needs no JSPI. Visitors whose browser lacks JSPI
  (`hosted.js` checks `"Suspending" in WebAssembly`) get one-at-a-time scoring today; they'd get
  multi-worker searches too.
- **Recoil fitting** (`recoil_fit.py`) calls the simulator in a loop, so it speeds up as well.

---

## 3. What has to move

| Python module | Lines | Used for | Phase |
|---|---|---|---|
| `simulate.py`, `springs.py` | 994 | shooting a setup | 1 |
| `gamedata.py`, `modifiers.py`, `lua.py`, `statdefs.py` | 1,013 | loading data, compiling gun + attachments | 1 |
| fire pose from `models.py` (part of 390) | ~150 | where bullets leave the gun | 1 |
| `analysis.py` | 557 | scores, summaries, one-shot profiles, heatmap | 1–2 |
| `optimizer.py` | 1,258 | best setup search | 2 |
| `export.py` (BatchJob, gun stats sheet) | 671 | every-gun export (xlsx/csv writing can be JS) | 3 |
| `webapi.py` | 554 | the `/api/...` endpoints, becomes a small JS router | 1–3 |
| rest of `models.py` (3D scenes) | ~240 | the 3D gun view | 3 |
| `stat_edit.py`, `stat_lua.py`, `recoil_edit.py`, `recoil_fit.py` | 1,566 | the stat and recoil editors | 4, or keep in Python |
| `diff.py`, `killprofiles.py` | – | built when publishing | stay Python |

Getting a fast site that never loads Python in normal use means porting about **4,500 lines of
Python** (phases 1–3), likely **5,000–6,000 lines of Rust**.

---

## 4. Architecture

```
crates/
  recoilsim-core/     pure Rust, no I/O. Data model (serde from game_data.json), compile
                      (modifiers, Lua rounding), plan_shots, springs, simulate, analysis,
                      optimizer as a step-by-step state machine, numpy-exact PCG64 RNG
  recoilsim-wasm/     wasm-bindgen wrapper: load(data), compile, simulate, stats,
                      job_new / job_next_batch / job_feed_results, ... (JSON in, JSON/typed arrays out)
  recoilsim-py/       (optional, later) PyO3 module so the local app runs the same engine
web/hosted/
  hosted.js           unchanged idea: intercepts fetch("/api/...") and routes each endpoint
                      to the Rust worker (or, during the transition, to Pyodide)
  engine-worker.js    loads the wasm instead of Pyodide
```

- **The front end doesn't change.** `main.js`, `finder.js`, `panels.js` and the rest keep calling
  `/api/...` exactly as now. Only the thing answering behind `hosted.js` changes. Each endpoint can
  switch over on its own, behind a `?engine=rust` flag at first.
- **Parallel searches without JSPI or SharedArrayBuffer.** GitHub Pages can't send the
  COOP/COEP headers that wasm threads need, and none are needed:
  1. N ordinary workers each hold their own wasm instance and data.
  2. The job worker asks the core for the next batch of setups and hands them out with `postMessage`.
  3. It feeds the scores back, and the core decides the next stage.

  The optimizer already works in batches (`_batch`, `pool.map`), so it maps naturally onto
  `next_batch` / `feed`.
- **Data:** fetch `game_data.json.gz`, decompress with the browser's `DecompressionStream`, or
  `flate2` in Rust, and parse once per worker. Memory use per worker needs measuring.
- **Build:**
  - Install `rustup`, the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` (or `wasm-pack`),
    and optionally `wasm-opt`.
  - `tools/publish_site.py` would run the release build and give the `.wasm` a hashed file name
    like the other files. The 12-deploy history and self-healing reload keep working.
  - The `.wasm` needs to arrive as `application/wasm` for streaming compilation. GitHub Pages should
    serve it that way; check it in phase 0, and fall back to compiling from an ArrayBuffer if not.

---

## 5. Keeping the results identical (the hard part)

1. **Python stays the reference.** A golden-test exporter writes cases (gun, attachments, settings,
   seed) together with Python's outputs: compiled stats, shot plan, impacts, scores and search
   top-10s. Rust must reproduce them, and the publish step runs the check.
2. **Same random numbers.**
   - numpy's `default_rng` is PCG64 seeded through SeedSequence. Both are published algorithms, and
     so are `random()` (53-bit doubles) and `integers()` (Lemire's bounded method).
   - Rust can draw the identical stream, as long as draws happen in the same order: `rng.random((R, n, 3))`
     fills row-major.
   - Then impacts can be compared to about 1e-12 instead of statistically, and any porting mistake
     shows up at once.
3. **Floating point:** `exp`, `cos` and `sin` can differ in the last bit between Rust's maths
   library and C's. Compare with a small tolerance. Rankings already treat tiny differences as
   ties (`RESOLUTION`, `STUD_RES`), and the test checks the finder's top-10 lists match for a sample
   of guns and goals.
4. **Compiling setups** (modifiers with Lua semantics, `lua_round`, priorities): test every gun with
   every single attachment, about 300 guns times their options. It's cheap and exhaustive.
5. **One engine long term.** While Python (local app) and Rust (site) both exist, they can drift.
   The golden tests catch that. Phase 5 removes the problem by having the local app run the Rust core
   too, through PyO3.

---

## 6. Phases (each one ships and is checked on its own)

| Phase | Work | Done when |
|---|---|---|
| **0** | Install the toolchain, set up the crate skeleton, the golden-test exporter and the PCG64 port | Rust draws numpy's exact numbers for a seed |
| **1** | Data loading, compile, `plan_shots`, springs, `simulate` (all fire modes, hip fire, center spread, pellets, pose), `summarize`; route `/api/simulate` and `/api/stats` to Rust behind `?engine=rust` | Every gun's bare setup matches Python; pattern view runs on Rust |
| **2** | Scoring (`score_runs`, one-shot / STK profiles), optimizer state machine, JS worker pool; `/api/optimize` on Rust | Top-10s match Python for a sample of guns and goals; search time measured |
| **3** | Endpoints the page needs at start (`catalog`, `weapon`, `attachments_all`, `oneshot_info`, `attachment_groups`, `model`), every-gun export | **The site boots without Pyodide**; Pyodide only loads for editors |
| **4** | Stat and recoil editors (Lua text in and out, fitting, sheet import): port, or load Pyodide only when one is opened | Nothing in normal use loads Python |
| **5** *(optional)* | Local app on the Rust core (PyO3), with searches on every core | One engine everywhere |

Phases 0–2 hold most of the risk and most of the gain. Each is a long session or two of work and
can be checked against Python before anything goes live. Phase 1 can be live behind the flag while
phase 2 is built.

---

## 7. Risks

- **Divergence between two engines:** golden tests in the publish step; phase 5 to end it.
- **Memory:** 7 workers each holding the parsed data. Measure in phase 1. If it's too much, share
  one parsed copy through a compact binary format, or use fewer workers on low-memory devices (the
  site already scales workers to `deviceMemory`).
- **Debugging wasm crashes:** `console_error_panic_hook` gives readable errors, and the golden tests
  catch most problems before the browser sees them.
- **Toolchain on this PC:** installing rustup is about 1 GB, and it downloads and runs the official
  installer. I haven't done that without asking.
- **Long tail of behaviour:** auto-burst, heat ramps, fire caps, double-action delay, chambering and
  similar in `plan_shots` (about 270 lines of special cases). The golden tests need a case for each.

---

## 8. More speed once it's in Rust (optional, later)

- **Don't store what isn't needed:** search candidates only need aggregates (climb, spread, hits,
  damage), not every impact. Accumulate them as the simulation runs.
- **Simulate a pattern once:** setups whose recoil and firing are identical, and that only differ
  in damage or multipliers, can share one simulation and score it several ways. This needs the
  signature split into "pattern" and "damage" keys. Python could do this today too.
- **Linear springs:** spring positions at the sample times are linear in the random kicks. The
  parameter switches happen at the same times in every run. Per setup, precompute the response once,
  then each run is a short multiply-add, which suits SIMD.
- **Racing candidates:** stop simulating setups that are clearly losing early on, for example by
  successive halving. Fewer total evaluations with the same final answer.
- **wasm SIMD128** for the per-run loops.

---

## 9. Decisions needed from you

1. ~~**OK to install the Rust toolchain on this PC?**~~ Yes, installed 4 December. (rustup, the wasm32 target and wasm-bindgen-cli,
   all from the official Rust sources.)
2. **Local app:** should it eventually run the Rust engine too (phase 5), or stay Python and only be
   checked against it?
3. **Editors** (stat / recoil Lua, fitting, sheet import): port them, or keep them in Python and load
   Pyodide only when one is opened?

## Prototype

- `docs/rust-prototype/export_case.py <gun> <out.json>` dumps one setup's exact simulation inputs
  (springs, recovery, shot times, pose, spread) as the Python engine builds them. It also times
  Python's `simulate()` and prints its climb and spread.
- `node docs/rust-prototype/sim_proto.js <out.json>` runs the same simulation as plain scalar loops
  and prints its time and climb / spread.
- It only covers the search's default case: aimed, drop held over, no hip-fire spread spring. That's
  enough to measure speed and confirm the model ports.
