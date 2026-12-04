# Moving RecoilSim's engine to Rust (WebAssembly): feasibility and plan

*4 December 2026. Written from measurements on this PC and the live site, plus a working prototype of
the simulation hot loop (`docs/rust-prototype/`).*

## Status

**Phases 1 and 2 are done and live, and most of phase 3 (4 December 2026).** The site's pattern view,
gun stats, gun info, the finder's option groups and the whole best-setup search run on the Rust
engine, and **the page starts without Python**: it's ready as soon as the Rust engine is. Python starts
in a worker of its own a moment later, in the background, for what's left: the 3D view's model, the
Recoil and Gun stats tabs (and anything edited in them), the every-gun export and sheet import.

### Phase 3 so far: the page starts on Rust

- `/api/weapon` (a gun's info: fire modes, attachments in loadout order with kills / test flags,
  conflicts, one-shot damage, pellet conversions) and `/api/attachment_groups` (the finder's groups)
  are in `api.rs`. Checked: **every gun's** `/api/weapon` (302 + 307) and 5 `attachment_groups`
  requests (locks, empty locks, no locks) in the golden files.
- `/api/catalog` and `/api/attachments_all` are the same for every visitor, so `tools/build_site.py`
  works them out with the Python engine itself (`start_answers`: set up exactly as the site's Python
  is) and the page reads them from files (`f/prod-catalog.<hash>.json`, 5 KB gzipped;
  `attachments_all` 41 KB gzipped, only fetched by the export dialog).
- `engine-worker.js`: the main worker starts only Rust. A request it can't answer comes back marked
  `py`, and `hosted.js` sends it to the **py worker** (Python only), started 1.5 s after the page is
  ready, or at once if something needs it sooner. Without the Rust engine (`?rust=0`, a site built
  without it, or Rust failing to start) the main worker runs Python as before.
- Left of phase 3: `/api/model` (the 3D view, `models.py`'s scene) and the every-gun export in Rust;
  then Python would start only for the editors (phase 4).

### Phase 2: the search (`crates/recoilsim-core/src/search.rs`)

`optimizer.OptimizeJob` step for step: grouping options that shoot the same (`slot_groups_for`,
`signature`), the game's attachment restrictions (`_Allowed`), singles, exhaustive or pooled
combinations, refinement, the swap checks, stripping passengers, the diverse top lists, the final
re-runs and the paired / bootstrapped "real difference" tests. Python's details that decide the
results are kept: setups as insertion-ordered dicts, the scored-setup cache in first-scored order,
stable sorts, rank keys of `round(x / resolution)` (half to even) compared as tuples.

It's an `async fn`: scoring is handed out a batch at a time (`Evaluator`). Natively the batch is
scored right there; in the browser (`SearchJob` in `crates/recoilsim-wasm`) the job's worker sends
the batch to the helper workers and waits for them without blocking. **So searches are parallel in
every browser now, JSPI or not.**

Checked: `tools/golden.py` runs 9 whole searches per data set through Python (quick and standard
depths; accuracy, TTK, damage, hits and First STK goals; custom tie-breaks, locks, restricted pairs
on and off; one list only) and `searches_match_python` must give **the same setups, in the same
order, with every number within 1e-9, and the same number of setups scored**: 18 / 18 do. Through
the WebAssembly build in Node too (`check_node.js`), and in the browser (below). Also every gun's
option grouping (604 + 614 gun / tie-break sets): identical but one, the NTW-20's optics when
handling breaks ties, because Python's signature tells `1` from `1.0` and the Rust engine's numbers
are all floats (14 groups vs 15: one more setup tried in Python, same result).

### What phase 1 ported (`crates/recoilsim-core/src/`, ~5,400 lines)

| Module | Python it matches | What it does |
|---|---|---|
| `value.rs` | `lua.py` | Lua-style tables: insertion order, `pairs()` order (array part, then numbers, then the rest), `#t`, `table.insert/remove` |
| `modifiers.rs` | `modifiers.py` | attachment modifiers: setters, adders, inserters, removers, relative and true multipliers, by path |
| `gamedata.rs` | `gamedata.py` | data loading, compile (cached), fire-rate animation cap, damage graph sorting, fire pose, edited guns (`set_edits`) |
| `models.rs` | `models.py` | gun models, sight / barrel positions, aim and fire poses |
| `recoil.rs`, `springs.rs` | `simulate.py` | recoil tables, springs (dt rounded to 12 places as Python does) |
| `plan.rs` | `simulate.plan_shots` | fire modes, bursts, trigger holds, click rate, chambering and the other special cases |
| `simulate.rs` | `simulate.simulate` | the simulation: recoil, spread, pellets, drop, hitboxes, damage, travel time, replay track |
| `np.rs`, `pyround.rs` | numpy / Python | numpy's pairwise sum, mean, std, nanmean, nanmedian, interp, arange; Python's `round` |
| `analysis.rs` | `analysis.py`, parts of `optimizer.py` | kill stats, one-shot / First STK profiles, heatmap, summaries, handling score |
| `evaluate.rs` | `optimizer.evaluate` | scoring one search candidate (every goal) |
| `api.rs` | `webapi.py` | `/api/simulate`, `/api/stats`, `/api/oneshot_info`, `/api/weapon`, `/api/attachment_groups` (phase 3), answered exactly as Python does |
| `search.rs` | `optimizer.py` | the best-setup search (phase 2) |

### How it's checked

`python tools/golden.py sim` runs the Python engine and writes its answers to `crates/golden/`;
`cargo test --release -p recoilsim-core` must give the same:

- **every gun, bare and in 7 variations** (309 prod + 314 test cases): stats, recoil and animations
  identical, pose to 1e-12, shot plans identical, impacts / damage / travel times to 1e-9, hit parts:
  0 different of 29,238 + 29,649 bullets;
- **every gun with every single attachment** compiled (41,135 + 41,941 pairs): identical;
- **search evaluations** (17 + 17, every goal, edited guns included): to 1e-9;
- **the page's requests** (14 + 14, and every gun's `/api/weapon`): to 1e-9;
- **whole searches** (9 + 9) and **every gun's option groups** (604 + 614): see phase 2.

`python tools/build_wasm.py` then builds the WebAssembly module and runs the request and evaluation
cases again through it in Node (the browser's floating-point maths: same answers). In practice the
scores come out bit for bit the same; climb / spread / aim sometimes differ in the last bit (numpy's
summation order), which never changed a search's choices in the tests below.

**The site won't ship a Rust engine that wasn't checked.** `tools/build_site.py` builds it with
`build_wasm.py` (and its checks), and refuses if the Python engine's code changed since the golden
files were made (`crates/golden/engine_hash.txt`). Without the Rust toolchain, or with
`RECOILSIM_NO_RUST=1`, it builds the site without Rust (Python does everything, as before).

### How the site uses it

- `web/hosted/engine-worker.js` loads the module (`recoilsim_wasm.<hash>.js` / `.wasm`) next to
  Python. Page requests the Rust engine has go to it; it answers **501** for anything it can't do
  (edited guns, other endpoints) and Python answers instead. If Rust fails to start or crashes, Python
  does everything from then on.
- **Searches and exports:** the Python job still drives the search, but every candidate is scored by
  Rust: on the helper workers (Rust only, no Python in them) when the browser has JSPI, else right in
  the job's worker. Edited guns go to Rust as their edited data (`GameData.edits_json()`).
- **Searches (phase 2):** the job's worker starts only Rust and runs the search itself
  (`runRustSearch`); exports and searches of edited guns start Python in that worker on demand.
- `?rust=0` in the address makes the page use Python for everything (to compare).
- Deviation from the plan below: phase 1 is on by default, not behind `?engine=rust`, because it
  falls back to Python for anything it doesn't do and matched Python on everything tested.

### Measured (this PC, Chrome, local build of the site)

| | Python (before) | Rust |
|---|---|---|
| AK12 "thorough" accuracy search, 6 helpers | 44.7 s | phase 1 (Python search, Rust scoring): 10.2 s; **phase 2: 4.4 s** (same top 10, same scores to the last digit, 3,806 setups every time) |
| REMINGTON 870 "quick" First STK torso search, 6 helpers | 30.4 s | phase 1: 15.4 s; **phase 2: 2.8 s** (same top 10, 927 setups) |
| same, no helpers (`?workers=0`, like a browser without JSPI before) | – | phase 1: 19.1 s; **phase 2: 5.3 s** |
| edited AK12 (recoil x1.3, 750 RPM, 40 rounds), "quick", no helpers | native Python, 603 setups | 9.5 s (Python search, Rust scoring), same 603 setups and top 10 |
| export, best setup of 2 guns, "quick", no helpers | – | 7.7 s (Python job started on demand, Rust scoring) |
| native, single thread (`cargo test`): AK12 "quick" / R870 First STK "quick" / AK12 "standard" | 18.0 / 45.0 / 56.0 s | 1.0 / 3.9 / 3.8 s |
| pattern, AK12, 500 mags | ~300 ms | 16 ms |
| pattern, AK12, 3,000 mags (request, heatmap and cloud included) | – | 42–70 ms |
| Rust engine start in the page (download, compile, data) | – | ~1.7 s, alongside Python's start |
| **page ready to use** (engine started; files from the browser's cache) | 3.3 s (`?rust=0`), ~4.5 s on the live site | **phase 3: 0.35 s** (Python ready in its own worker ~3.4 s later, in the background) |
| a gun's info (`/api/weapon`) | – | 50–80 ms the first time (every attachment compiled to find pellet conversions), ~1.5 ms after |
| the finder's option groups (`/api/attachment_groups`) | – | ~30 ms |

Native Rust (`cargo run --release --example bench`): AK12 3,000 mags 14.5 ms (Python 169 ms), one
search candidate 1.2 ms (Python ~30 ms), First STK R870 candidate 7.8 ms.

What's left of a search's time is mostly starting its workers: each helper downloads (from cache) and
parses the data, ~1–2 s. Keeping the helpers alive between searches would take most of that off.

- **Memory:** a Rust engine holds ~240 MB (the parsed data, ~16x its JSON). Python helpers held more.
  Loading grows the WebAssembly memory in one step: grown bit by bit as the data was parsed, loading
  took ~4 s in Node (see `RustEngine::new`).

**Commands**

```
cargo test --release -p recoilsim-core     Rust tests (numpy numbers, golden files)
python tools/golden.py sim                  refresh the golden files (after a data update or ANY engine change)
python tools/build_wasm.py                  build target/wasm-pkg/{web,worker,node} and check it in Node
python tools/build_site.py                  the site (builds and checks the Rust engine first)
```

**Phase 0 (4 December 2026):** toolchain (Rust 1.100.1 MSVC, `wasm32-unknown-unknown`,
`wasm-bindgen-cli` 0.2.130), the workspace, numpy's PCG64 / SeedSequence bit for bit (native, Node,
browser), the golden exporter and `build_wasm.py`.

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
