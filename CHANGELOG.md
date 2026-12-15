# RecoilSim changelog — 15 December 2026 (faster engine, Rust goldens)

- **Shotgun scoring 1.6–1.8x faster** (same answers, bit for bit): a pellet well clear of the body is ruled a miss
  before the six hitboxes are checked (about half the one-shot rays miss), and each one-shot distance is traced once
  per setup instead of once per body part asked. REMINGTON 870 "first shot to kill" searches went from 67 s to 40 s
  on one thread, and 10.6 s to 6.6 s on twelve.
- **Every search 1.2–1.4x faster**: compiling a setup takes half the time (the 3D model's parts borrow the model
  library instead of copying it, and the gun's stat table isn't deep-copied). The every-gun stats sheet is 1.4x
  faster; the 3D model request 1.4x.
- **The Python engine is gone**: the Rust engine (native and wasm) is the only one, and its own output is now the
  reference. `cargo run --release -p recoilsim-core --example golden` writes the golden files in about a minute (the
  Python ones took about an hour); `cargo test --release -p recoilsim-core` checks every result bit for bit. The
  Studio-measured attachment and recoil-path checks moved to `crates/recoilsim-core/tests/studio.rs`.
- **`tools/update.py` no longer builds kill tables in Python** (60–100 s per data set, thrown away every time because
  the app's stamp never matched): the app's engine builds them in about 5 s on first open.
- The tier list's `variants` step is part of `tierlist.rs` (7 s, was 1.5 minutes in Python).

---

# RecoilSim changelog — 14 December 2026 (game data)

- **Prod data from the 12 December update** (was 15 November): 307 guns, 772 attachments. New guns: CAR-15SD,
  HENRY 410, M4 URG-I, MK18 CQBR, MK18 MJOLNIR; 13 new attachments (the .410 shells, CAR-15 .300BLK, Full Auto
  Trigger, Rangefinder and more).
- **Test place data from the 12 December test place**: 312 guns, 775 attachments. Test-only guns: ADAR 2-15, AK74M,
  CGNL545, M9 TEST, MK47; 44 guns reworked from prod (the AK-47 / AKM / AK74 / AK105 family, the bolt-action and
  anti-materiel snipers, M4, G36 and more). **Diff** lists everything.

---

# RecoilSim changelog — 6 December 2026 (tier list, mechanics fixed)

- **Semi-automatics fire at a human pace**: at most 6 clicks a second, and never before the last shot's kick has
  settled back to a quarter of its peak (measured per gun; `tierlist.rs` gained `kick`). Every semi-auto used to be
  spammed at 8 a second with the kick held down, which put heavy DMRs like the NEOWULF TCR (.458) at #2; it's #33 now.
- **Reloads with rounds left use the game's tactical reload**; rounds spent between fights are 0.3 s of fire, not a
  second (that drained 20- and 30-round magazines and over-rewarded big ones).
- **Tiers by share of the game**: S is the top 5 % (24 guns), A the next 15 %, B and C 30 % each, D 15 %, F 5 %.
- Best overall: IAR36 (.300 BLK.); AK-9 (7.62x39mm) #2; M4 #6. Best secondaries: MATEBA 6 (.454), AEK-919K,
  AUTOMAG III.

---

# RecoilSim changelog — 6 December 2026 (tier list, calibrated)

- **Calibrated against the community's read**: the human settings the game files can't fix were tuned so the
  IAR36 (.300 BLK.) comes out the best all-rounder (#1), the M4 burst strong but janky (#3), and the SPEAR LT too
  hard to control (#49). Recoil is held down 95 % (±5 % fight to fight) with a 0.05 s ramp, and no faster than
  15°/s; upper-chest aim; 45 / 30 / 25 % pushing / holding / streams.
- **New handling costs**: walking speed is worth 40 ms of head start per stud/s, and half of pushes start from a
  sprint (the game's sprint-to-fire speed).
- **Burst guns are janky to time**: each next burst comes 0.06 s after the cooldown allows it.
- **Head aim**: a gun that can kill with one headshot may aim for the head.
- **Switches spray on**: after a kill a switch keeps firing into the next enemy if they're right there, else it empties
  before you can reload. The G17 now uses the G Switch (#4 secondary).
- 56 alternative assumptions; `tierlist.rs` gained `shake` (a gun's visual camera shake).

---

# RecoilSim changelog — 6 December 2026 (tier list, rebuilt again)

- **Wallbangs**: a quarter of fights are through walls (mostly ones needing 1.2 penetration); if only one side's
  bullets get through, that side usually wins. Hollow Point's lost penetration now costs it: it's in only 6 best
  setups. Each gun's panel shows its penetration.
- **Aim at the chest**, so a slightly high shot is a headshot (head + limb and 2 torso + head kills count).
- **Recoil**: the hand knows the gun's pull but takes 0.1 s to start pulling down, and is a bit uneven from fight
  to fight (it used to lag a whole shot behind, which buried every full-auto at range). Twice the aim error, so
  misses cost burst and semi-automatic guns what they should. Automatics can fire short bursts from 60 studs.
- **Staying power**: a third situation, streams of enemies (20 %, with its own list); two enemies at once; enemies
  who haven't seen you; rounds spent between fights.
- **Suppressors** hide you from the radar, so the next enemy isn't already looking your way.
- **G Switch fix**: a switch can't stop once the trigger is pulled, so it empties the magazine every fight; the G17
  drops from the best secondary to #6.
- 47 alternative assumptions (was 27). Best overall: the M4 (3-round burst); IAR36 (.300 BLK.) #30, #8 in streams.
  `tierlist.rs` gained `try` (search a few guns again against an existing field).

---

# RecoilSim changelog — 5 December 2026 (tier list, rethought)

- **The tier list's model was rebuilt** after a hard look at where it went wrong. Fixed: bullet drop and target lead
  were off (pistols won 80-90 % of fights at 300 studs); recoil was pulled down instantly by the same share on every
  gun (very fast guns were as easy as slow ones; now the hand lags 0.08 s); first shots landed too often (snipers
  and slug guns were flattered up close); scope zoom cost nothing up close; magazines only counted through one
  follow-up fight; enemies whose guns can't kill at a range still counted as easy wins there.
- **The score is now kills per life**: enemies one after another, some straight after a kill and some after a gap
  (reload if there's time, caught mid-reload if not, run dry mid-fight), rounds wasted after a kill with a held
  trigger, both pushing (60 %) and holding an angle (40 %), each with its own list. Checked again under 27 changed
  assumptions. Best overall: the KS-23M; best all-rounder: the M4; best secondary: the G17 with the G Switch.
- **Every gun's best setup is visible**: a *Best setups table* view, setup tooltips on every gun, a CSV download, and
  `docs/tierlist/setups.csv`. The search runs twice (the second time against everyone's best setups from the first);
  `tierlist.rs` gained `quick` (score existing setups with `MODEL=...` changes) and `probe` (a gun's recoil shot by
  shot).

---

# RecoilSim changelog — 5 December 2026 (tier list)

- **Tier list of every gun** (`docs/tierlist/index.html`): 276 live guns plus 213 conversions and variant barrels /
  trigger groups, each with the setup that wins it the most fights, ranked by how often it wins a straight fight
  against the rest of the game at 10-300 studs. The fights are simulated with the engine: recoil, spread, pellets,
  damage falloff, bullet travel, aim time, human aim error (a flick that settles, a strafing target), tap and burst
  fire, and a second enemy right after the first, so magazine size and reload time count. Lists: every gun,
  primaries, secondaries, each game class, three roles found from where each gun is strong, and close / mid / long
  range. Every ranking is checked again under 16 changed assumptions. Best overall: the Jury.
- `crates/recoilsim-core/examples/tierlist.rs` does the scoring and searches (about 25 minutes on 12 cores);
  `docs/tierlist/variants.py` picks what gets scored, `analyse.py` builds the page.

---

# RecoilSim changelog — 5 December 2026 (later)

- **First visits are faster.** The page no longer waits for the engine to show the gun: the gun list and the
  default gun (AK-47, nothing edited) come from answers worked out when the site is built, so the range shows
  while the engine is still downloading. The page's scripts are one file, and the engine's start-up code is in
  the page and in its worker's file, so the engine starts downloading at once. Cold first visit on a simulated
  40 ms / 50 Mbit connection: gun on screen 1.44 s → 0.57 s; engine ready ~1.0–1.9 s → 0.78 s.
- Checked: the search's guided step finds the same best setups as trying every single combination, on 15 guns
  (README, "How the search works"). `crates/recoilsim-core/examples/searchcli.rs` runs a search natively on
  every core, either way.
- Re-checked everything against freshly made Python answers: 23 Rust tests, 46 Python tests, and 1,259
  requests through the WebAssembly engine with 0 differences.
- README: the folder layout lists the Rust engine's files (each with the Python module it ports), the
  tests and examples, `docs/` and `tools/CheckSave.lua`; "Verified against the game" says how the Rust
  engine is held to the Python one.

---

# RecoilSim changelog — 5 December 2026 session

- **Rust engine, everything** (`docs/RUST_PLAN.md`, phases 3–5). The whole engine is in Rust now, and Python
  doesn't run in the page any more, on the site or in the local app:
  - the 3D view's model, the every-gun export, export files (.xlsx / .csv) and sheet import;
  - the Recoil and Gun stats editors (the game's text formats in and out, checks, blank stats) and the recoil
    designer's fitting, 18–30x faster (the "auto" fit 5.0 s → 0.23 s);
  - the Kill ranges tables (118 s in Python → ~5 s) and the changelog (4 s → ~2 s).
  Each is checked against the Python engine, which stays as the reference (`tools/golden.py`,
  `crates/golden/`): the same answers to 1e-9, files byte for byte, error messages word for word.
- **The site no longer loads Pyodide** (Python in the browser, from jsDelivr): nothing comes from other sites any
  more but the visitor count.
- **The local app runs the site's engine** (phase 5). `RecoilSim.bat` / `run.py` serve the same page with the same
  WebAssembly engine; the server only serves files, switches live / test data and keeps the Kill ranges tables
  and the changelog, which the page works out the first time it needs them after an update (a few seconds).
  **numpy isn't needed to run it any more** (only for the developer tools). Searches use helper workers as on
  the site (up to 6), instead of Python processes.
- **One search depth: the full one.** "Quick" and "Standard" are gone from the finder and the export, as are
  their buttons; every search tries everything (up to 3,000 combinations, 200 mags per setup, 3,000 for the
  finalists). The every-gun "best setup" export, which used "quick", now does the full search for every gun.
- Faster: the engine grows its memory in big steps (each step costs ~1 ms in the browser however big it is,
  and the default grew 64 KB at a time): the changelog takes 2.3 s in the browser (was 19 s), the Kill ranges
  tables 5 s (was 12.6 s). The default exclusions are worked out once per data set, not per search.
- Fixed: exports with 0 decimals wrote percentages as `0.%` (Sheets showed "45.%"); now `0%`.
- Fixed: a search with "none" excluded from a slot could stop with an error in its swap checks.
- Fixed (local app): the Kill ranges page and Diff logged "404" errors in the browser console the first time
  after an update (the server now says 202, "not worked out yet").
- The ? help's build hash includes the Rust engine's code.

---

# RecoilSim changelog — 30 November 2026 session

- **Hosted version** (`web/hosted/`, `tools/build_site.py`, `tools/publish_site.py`). The JSON API moved out
  of the web server into `recoilsim/webapi.py`, which the local app and the hosted build share.
- **Kill ranges**: the two-shot table for any mix of hits (`web/kill.*`, `recoilsim/killprofiles.py`).
- Fixed: UpdateProd and UpdateTest started together listened on the same port on Windows, so an update could
  be lost. Exports from the wrong place are refused.
- Fixed: after switching live / test data, searches could use the other data set's base stats.
- Corrected: the 15 November notes below said all stats matched the earlier export and that "the same modifier
  table merged twice counts once". 8 attachment entries still differ by a repeated setter (no effect on results).
- Known: the two-shot list published on 27 November shows the HECATE II rat shot setups too short (118 and 95 st;
  286 and 236 with attachments that only tighten spread, which that calculator never tried).
- Kill ranges opens as a window like Best setup and Export, with the same full-screen button (or **F**).
- Fixed: clicking any switch on the Kill ranges page could scroll the whole page off the top of the screen.
- Fixed (hosted): after an update, a browser with the old page cached got the new scripts ("Failed to start: Cannot
  read properties of null"). File names now contain a hash of their contents, the files of the last 12 deploys stay
  up, and a page that can't find its files refreshes itself once, or says so.
- **Live / Test switch** next to the gun (was in Settings) and **Diff**: the changelog live game -> test place in the
  community's layout (`recoilsim/diff.py`, `web/diff.js`). *Restore defaults* in Settings no longer switches the data.
- **Gun stats: every stat, editable** (`recoilsim/stat_edit.py`, `recoilsim/statdefs.py`, `web/gunstats.js`). Edits come
  with each request's settings (`stat_overrides`), like edited recoil.
- **Attachment restrictions**: equipping attachments the game's data says can't go together (`attachmentConflict`)
  warns first; they can be equipped anyway. Best setup, Export and Kill ranges leave such setups out by default
  (*Skip restricted*, shared by the finder and the export; *Restricted attachment pairs* in Kill ranges).
- **Diff diff** (Diff window): paste an older test place changelog to see what this test place update changed
  compared with that one (`web/diff.js`). Damage profiles are worked out per gun / attachment from both changelogs
  (no more doubled or wrong range lines, "Extended damage profile" when a point was added); recoil % lines are the
  new changelog's over the old one's, and left out when the raw recoil numbers are the same (the % moved with fire
  rate etc.); raw recoil lines show only the numbers that moved; a line that changed colour goes where its stat
  goes; lists show what's new in them.
- Fixed: Diff listed an attachment that goes in several slots (Rangefinder, lasers) once per slot.
- Diff: guns and attachments only super testers get in the test place are tagged 🔒SUPERTESTER ONLY🔒 (like
  ⭐NEW⭐); "Added X attachment!" says the slots it goes in ("Underbarrel, Other").
- Fixed: Diff said "Replaced Remove Stock with Rangefinder!" on the Intervention, where Rangefinder was added (in
  Underbarrel and Other) and Remove Stock removed separately. "Replaced" now needs the new attachment to go in only
  the slot the old one left, and the old one to leave only that slot ("Replaced Carbine Barrel with Light Barrel!").
- Diff: a new gun lists the shared attachments it sets up for itself, with only what those settings change (the MK18
  CQBR's 50rd Drum: magazine, recoil, reload time). Many doing the same is one block ("ANY OPTIC"); how sights look
  is left out, and another firing animation counts only by the fire rate it sets (the SSG-410's Chainsaw Grip and
  Marksman Kit bolt with "aim", which is as long as its own).
- Diff: an alternate reload (a drum) is said as reload times ("1.97s/2.39s -> 3.94s/4.48s"), not "Changes alternate
  reload! (none -> drum)"; one as long as the normal reload still says it's another animation.
- Diff: an attachment several guns share writes its raw recoil like a gun's, one line per spring with what moved
  ("· aim camera x1: mean -10.7% -> -16.7%", was "· aimCameraBody.x.1.3: -10.7% -> -16.7%"). Diff diff reads both.
- **Rust engine, phase 0** (`docs/RUST_PLAN.md`): a Cargo workspace (`crates/recoilsim-core`, `crates/recoilsim-wasm`)
  with numpy's PCG64 / SeedSequence random numbers ported exactly (same as numpy bit for bit, natively, in Node and
  in the browser); `tools/golden.py` writes what the Python engine gives (numpy's numbers; every gun through the
  simulator) for the Rust tests to match; `tools/build_wasm.py` builds and checks the WebAssembly module. The site
  doesn't use it yet.
- **Rust engine, phase 1: live on the site** (`docs/RUST_PLAN.md`). The whole simulator is ported to Rust
  (`crates/recoilsim-core`: data, compile, attachment modifiers, models and poses, shot plans, springs, the
  simulation, kill / First STK analysis, search scoring, the page's simulate / stats / one-shot requests) and gives
  the Python engine's answers: every gun bare and in 7 variations, every gun with every attachment, 17 search
  evaluations (edited guns included) and the page's requests, checked against `tools/golden.py` natively and as
  WebAssembly. On the site, the pattern view, gun stats and every search's scoring run on it: the AK12 "thorough"
  search takes 10 s (was 45 s) with the same results, a 500-mag pattern 16 ms (was ~300 ms). Edited guns' patterns
  and everything else still go to Python, which also takes over if Rust can't start; `?rust=0` turns Rust off.
  `tools/build_site.py` builds and checks the module and won't ship it if the Python engine changed since the golden
  files were made. `GameData.edited_base()` / `edits_json()` and `lua.to_json()` (Python) hand edited guns to it.
- **Rust engine, phase 2: the best-setup search in Rust** (`crates/recoilsim-core/src/search.rs`). The finder's search
  no longer starts Python: the AK12 "thorough" search takes 4.4 s on the site (45 s before phase 1, 10 s after it), the
  REMINGTON 870 First STK "quick" search 2.8 s (was 30 s), and searches use every helper worker in every browser (JSPI
  isn't needed any more). It finds what the Python search finds: 9 whole searches per data set (every kind of goal,
  depths, locks, tie-breaks, restrictions) give the same setups in the same order, the same numbers and the same count
  of setups tried. Exports and searches on guns edited in the Recoil / Gun stats tabs still run in Python (scored by Rust).
  The site's build and publish steps now check that no file names the publishing computer's folders (the Rust
  engine's file kept library source paths for its error messages).
- **Rust engine, phase 3 (most of it): the site starts without Python.** A gun's info and the finder's option groups
  are answered by the Rust engine (checked for every gun against the Python engine), and the gun list and the
  every-attachment list are worked out when the site is built. So the page is ready as soon as the Rust engine is;
  Python starts a moment later in a worker of its own, in the background, for the 3D view, the Recoil and Gun stats
  tabs, edited guns and the every-gun export.
- Diff: an attachment several guns share says what its recoil change does, coloured like a gun's, against what it
  did before ("🟢 Decreases recoil climb slightly more!", "Now increases recoil spread!", "No longer decreases recoil
  climb!"), from its raw numbers (the mean is the climb, the variance the spread), not "Adjusted recoil effects!
  (2 values)". Diff diff reads every wording.
- Updater: an export with far fewer guns than the current data is never saved. **Save checker**
  (`tools/CheckSave.lua`): run it in Studio's Command Bar on a saved test place to see whether its gun, attachment
  and set scripts were decompiled well enough to update from (lists every script that passed or failed, and why).
- Fixed: the range's view snapped to the centre while the recoil was still recovering (3 s after letting go, 0.7 s
  after a Fire mag), then jumped back on the next shot; it also froze while the button was held after a semi shot.
  Past the recorded track the view now follows the springs themselves until they're at rest. Display only.
- Settings: **export / import a session** as a file or a code (`web/session.js`).
- Fixed: exported gun stats couldn't be imported into the game ("Invalid data type for [rarmequip]"): arm poses, fire
  sound and sway weren't in the data. The next Update keeps them (`editor` in game_data); until then imported ones
  are carried over, or the FIVE-0's stand in (the Export window says so).
- Gun stats: **Export / Import** in the game's `gunData` format (`recoilsim/stat_lua.py`), **Reset** and **Blank**.
- The ? help credits the author and, on the hosted site, shows users online and total visits (`web/hosted/visitors.js`).
- A new session starts in hip fire. Diff shows the recoil numbers by default.
- Recoil designer: full screen (button or **F**); it and Kill ranges close when clicking off the window.
- The dock and readout stay in the middle of the window when a side panel is collapsed.
- The ? help shows the version (release date and a hash of the code) and the data's dates.
- Fixed: which attachments add pellets was remembered across a live / test switch.

---

# RecoilSim changelog — 15 November 2026 session

## Game data update, test place data, center spread

### Updating (UpdateProd.bat / UpdateTest.bat)
- The game's place files no longer ship its client modules (`SetFunctions`,
  `LuaUtils`), so the old Studio exporter stopped working.
  `tools/StudioExporter.lua` now rebuilds the attachment-set logic itself:
  sets are `{ entries, operations }`, merged in `attachmentSetOrder`;
  `modify` / `modifyall` / `modifyallexcept` / `modifylist`, `"remove"`,
  `_named` lists from `AttachmentDataSets`; a single name adds an attachment,
  a list only changes existing ones; set modifiers get priority 1; the same
  modifier table merged twice counts once. Checked against the previous
  export: all attachment lists and gun stats match.
- Decompiled modules with more than 200 locals (PKP-B, REAPR) now load.
- New **UpdateProd.bat** and **UpdateTest.bat** (`tools/update.py`): copy the
  filled-in exporter to the clipboard, wait for Studio, write the data. No need
  to have RecoilSim running. RecoilSim's own `/api/import` still works and
  takes `?target=prod|test`.
- Fixed: the exporter's `Content` folder variable hid Roblox's `Content`
  type, so real mesh shapes were never tried (they're still refused for meshes
  you don't own).

### Data
- Live game data refreshed from the live place: 302 guns (new: MSBS B16,
  MSBS C10, XM8), 759 attachments (new: ISM-V, MSBS 7.62x39mm).
- Test place data added in `data/test/`: 312 guns, 780 attachments
  (27 reworked guns, 10 test-only guns, the reworked shotgun ammo and chokes).

### Settings → Game data
- Switch between **Live game** and **Test place**. The server remembers the
  choice (`data/source.json`), search / export workers use the same data,
  the page reloads and keeps your setup. A **TEST** badge shows next to the
  gun name. The server reloads data on its own after an Update .bat.

### Center spread
- New `centerspread` stat in the simulator (see README → How the simulation
  works, and Limits). Shown in Gun stats with the pellet spread. Guns and
  data without it behave exactly as before.

---

# RecoilSim changelog — 7 November 2026 session

Everything changed in this session, in the order it was asked for. The times are
when each batch was copied to `Documents\RecoilSim` (UTC). Restart RecoilSim to
load server changes.

---

## Batch 1 — 13:21

### FPS input
- *Game FPS* on the range and in the Best setup finder is now a number box. It
  takes any value (e.g. 87.5), is clamped to 1–1000, and shows "fps" inside the
  box.

### Export table sorting
- Click a column header in the export preview to sort by it. Click again to
  reverse, and a third time to go back to the original order.
- Copying and saving keep the order shown.

### Useless export columns dropped
- *Best setups · your guns*:
  - The *List* column only appears when you export more than one list.
  - The *#* column only appears with more than one setup per gun.
- *Best setups · one gun* follows the same rules.

### Default exclusions hover
- A default exclusion that applies to several guns now lists those guns (by
  their in-game names) when you hover it. The server sends `gun_list` for this.

### Finder layout
- The **Equip** button sits right after the rank number, so you no longer have
  to scroll the wide table sideways to reach it.
- The Best setup finder has a **full-screen toggle**: a button next to Close,
  or press **F** while it's open. It's remembered between sessions.

### Exporter gun list
- *Best setups · every gun* became *Best setups · your guns*. It has a list of
  guns, all selected by default:
  - click a class to toggle the whole class;
  - *Pick guns* chooses single guns;
  - there's a search box.

### Unlock ranks and kills (new game data)
- `tools/compact_export.py` now also reads the unlock data from the Studio
  export:
  - each gun's `unlockrank`;
  - each attachment's `unlockkills`, plus per-gun overrides.
- That data is stored in `data/game_data.json.gz` under `"unlock"`, and the
  data file was rebuilt.
- `gamedata.py` gained `unlock_rank()`, `kill_req()` and `rank_key()`.
- **Guns are listed in unlock-rank order** within their class (as in the
  game's menu): in the gun picker, the export gun list, and every-gun export
  rows.
- **Attachments are listed in kills-to-unlock order** everywhere, with the
  kills shown.
- New **Unlock rank** column next to the gun name in every-gun exports.

### Import sheet
- New export kind, **Imported sheet**. *Import sheet…* opens a CSV, TSV or
  .xlsx file (exported from here, or any sheet with a header row) so you can
  sort, copy or save it again.
- New server endpoint `/api/import_sheet` (30 MB limit), backed by `read_sheet`
  in `export.py`.

### Tests
- Tests were updated for the new columns, rank ordering and `read_sheet`.

---

## Batch 2 — 13:37

- **FPS presets are back.** The ▾ arrow in every fps box opens a menu of
  common rates (30, 60, 75, 120, 144, 165, 240, 360); typing any value still
  works. The previous white triangle (a browser datalist) did nothing, so it was
  replaced.
- New **Description** tab next to *Pattern* and *Gun stats*. It shows the
  gun's in-game description with its class, unlock rank, ammo type and
  magazine (+ spare rounds).
- **Export gun selector is now a dropdown** with a tick per gun and per class.
  You can open a class to pick single guns. It redraws without losing its
  scroll position or the search box focus.
- **Shooting range gun picker:** fixed the brief black box when scrolling. The
  menu is now solid and on its own layer instead of blurring the live 3D view.
- **Attachment hover text** now gives the name plus the kills required
  ("Name — N kills", or "free"). This applies in the finder results and the
  per-attachment breakdown.
- **Enemy health** box (range and finder) now shows "hp" inside the box on the
  right, like the range and fps boxes.

---

## Batch 3 — 13:48

### Presets and box sizes
- **Range presets:** the range box got a ▾ dropdown of common ranges, like
  the fps box. The fps and range menus share one generic preset menu
  (`presetButton()` in `core.js`).
- The **range input** on the shooting range is now the same size as the other
  boxes.

### Export field order
- Row 1: *Guns*, *Lists*.
- Row 2: *Goal*, *One-shot guns*, *Counts as a one-shot*.

### Test / admin guns and attachments go last
- Admin and super-tester guns are ordered after the normal guns in their
  class, by their own rank.
- Admin and super-tester attachments are ordered after the normal ones in
  their slot, by kills.
- This applies everywhere: the gun picker, attachment pickers, the exporter,
  and the export rows.
- Under the hood:
  - the data rebuild now records which attachments are admin / super-tester
    only on each gun (`"unlock" → "test"`), and `data/game_data.json.gz` was
    rebuilt again;
  - `gamedata.py` gained `is_test_attachment()` and `is_test_weapon()`;
  - `rankLabel()` and `killLabel()` in `core.js` add "· test only" to these items.

### "Off aim" renamed
- Now **"Dist. from aim"** in the tiles, tables and tooltips, and **"Avg
  distance from aim (st)"** in exports.
- The tooltip explains it: the average distance of every bullet from where you
  aim, in studs; misses count too.

---

## Batch 4 — 13:52

- **Attachment description removed** from under the slots on the range. It
  now only shows when you hover a slot, together with the kills required.

---

## Batch 5 — 13:57

### Test-only attachments excluded by default
- Every admin / super-tester-only attachment on a normal gun is now excluded
  by default, e.g. the M107 and M249 bipods and the G36 family's Hensoldt Dual
  Optic.
- Test / admin guns keep theirs.
- The server now sends `default_exclude_map(gd)` instead of the fixed list.

### Same number of shots for every setup
- The finder fires the **bare gun's magazine** with every setup, for every
  goal except damage per mag and DPS (where magazine size really matters).
- This fixes the M107's Reduced Magazine "winning" on recoil only because its
  5-round pattern stopped before it climbed. It now scores the same as the
  stock 10 rounds and is dropped as doing nothing.
- A test covers this.

---

## Batch 6 — 13:59

- **Per-magazine numbers re-run with the real magazine.** Kills / mag,
  damage / mag, TTK, shots to kill and effective RPM in the finder results now
  come from a run of each setup's own magazine, whenever that differs from the
  shared shot count above. They no longer describe rounds the gun doesn't have.

---

## Batch 7 — 14:08

- Export: the *One-shot guns* option "Use the goal above" now reads **"Use
  the goal to the left"**.

---

## Batch 8 — 14:22

### Default exclusions
- **Removed** from the built-in list:
  - .22 LR (Uzi)
  - spring mod (La Rata)
  - rat shot (M107)
  - banana mag (AKM)
  - engravings (1911)
  - fun switch (Juan)
- **Added:** the **.17 Incinerator** (`.17 Wildcat` / `M107 .17 Wildcat`).
- If you had edited your exclusion list, entries taken off the built-in list
  are also removed from it, and new built-in ones are added.

### One-shot goal replaced by three First STK range goals
- The goals are **First STK range (torso)**, **(head)** and **(limb)**.
- Each ranks setups by the fewest shots to kill that part at the gun's best
  range, then by how much range that shot count holds over. Results read like
  "3-shot: 118.8", "1-shot: 80.0–250.0" or "2-shot: any range".
- Fewer shots always win. In the code, score = range − 10 000 × shots.
- One-shots work as before: pellet spread is counted and the chance threshold
  (50 / 80 / 95 %) applies. Multi-shot single-bullet results come from the
  damage curve, multipliers and the 2 s bullet lifetime.
- **The option hiding was removed.** All three goals are always in the list.
- **The automatic choice was kept:** guns that can one-shot get the First STK
  goal, other guns get *Closest to aim point*.
- Older saved settings using `oneshot` map to `stk_torso`.

### Finder results for First STK goals
- *vs #1* shows "+1 shot" when a setup needs more shots, otherwise the range
  difference in studs.
- In the "every attachment on its own" lists, the empty-slot line shows the
  range with "baseline · N-shot" under it. The long text used to cut off the
  "None" label.

### Export
- With a First STK goal, the goal column holds text such as "3-shot: 118.8".
  The *One-shot guns* option is hidden for these goals and reads "First STK
  (torso)" otherwise.
- The export column was renamed *First STK range* (it holds text, so no "(st)"
  unit).

### Tests
- New `test_first_stk` (AK-47 = 3-shot torso, 2-shot head; Sawed Off one-shots).
- The shotgun goal test uses `stk_torso`.

---

## Batch 9 — 14:29

### Export full screen
- The Export window has the same full-screen toggle as the finder: a button
  top right, or **F**. It's remembered.

### Pellets count where they land, for any number of shots
- One-shots already counted every pellet by the part it hits (head, torso,
  limb or miss).
- Pellet guns needing 2+ shots used to assume every pellet hit the aimed part.
  Now each shot is a fresh simulated pellet pattern and every pellet counts
  where it lands:
  - head pellets can lower the shot count;
  - misses can raise it.
- Example: the Sawed Off at 600 hp is "2-shot: 21.1" (torso).
- Under the hood: `one_shot_profile(..., shots=k)` was added in `analysis.py`.
  The optimizer searches the fewest shots that reach the chance threshold.

### Other changes in this batch
- **Limb aim point** confirmed as the centre of the legs (halfway down,
  between the two leg hitboxes). The goal description says so now.
- Fixed: the head goal's one-shot averages were being filed under "torso".
- New test: Sawed Off at 600 hp is a 2-shot to the torso.

---

## Batch 10 — 14:36

- **Limb goal for guns whose limbs take more damage.** When a gun can
  one-shot, the automatic goal aims at whichever of torso or limb takes more
  damage.
- The every-gun export does the same, and its First STK column says which part
  was used, e.g. "1-shot: 60.8 (limb)". This uses `one_shot_part()` in
  `analysis.py`.

---

## Batch 11 — this delivery

### The limb preference is now for single-bullet guns only
- **Pellet guns always use the torso goal**, since their pellets spread onto
  the limbs anyway.
- A pellet gun still counts as a one-shot gun when all its pellets on the
  torso *or* on the limbs would kill.
- **Origin 12** (8 × 14 damage; torso 0.7×; no limb multiplier set, so 1×):
  - 112 damage if every pellet lands on the limbs, 78 on the torso;
  - automatic goal: **First STK range (torso)**;
  - aimed at the torso it's a 2-shot out to about 89 st (80 % chance);
  - aimed at the limbs it one-shots from point blank to about 33 st (80 %)
    or 40 st (50 %);
  - aimed at the head it one-shots out to about 28 st.
- Applies in both the finder and the every-gun export. README and export help
  text updated.

### This changelog
- Added `CHANGELOG.md`.

---

## Batch 12 — corrections

- **Fixed: the Origin 12 auto-selected First STK range (torso)** even though
  it can't one-shot the torso. Batch 11 counted a pellet gun as a one-shot
  gun when all its pellets on the *limbs* would kill. Now a pellet gun only
  counts when every pellet on the torso kills. The Origin 12 (78 damage max to
  the torso) goes back to spread. Fixed in the finder and the every-gun export
  (`one_shot_part()`).
- **Search progress shows the current step's own count.** The old label
  showed a step like "Testing 243 combinations…" next to a counter of every
  setup simulated in all steps, so the counter ran past the step's number.
  It now reads e.g. "Testing 243 combinations of the strongest options
  (120 / 243) · 280 simulated in total". Setups already simulated in an
  earlier step count as done. The server sends `step_done` / `step_total`.

## Batch 13

- In the export, the *One-shot guns* option now reads **"First STK range"**
  instead of "First STK (torso)". The part depends on the gun: torso, or limb
  for single-bullet guns whose limbs take more damage. Each row shows the part
  used next to its range. The option's help text was updated to match.

## Batch 14

Sheet exporter:
- **On target (n st):** the *On target* column names the range it was
  simulated at. This applies to *Best setups · your guns*, *Best setups · one
  gun* and *Gun stats · every gun* (with simulated accuracy).
  - In *Simulation results*, the range goes in the header when every row
    shares it. Otherwise a *Range (st)* column is added; saved patterns now
    remember their range.
- **Handling vs bare gun for every gun.** It used to be only for one-shot
  guns. It's also in *Best setups · one gun*.
- **First STK range for every gun, using the finder's First STK logic.**
  - Torso and limb are both worked out. The column shows the one that needs
    fewer shots, or, with the same shots, reaches further. It names the shot
    count and part, e.g. "3-shot torso: 121.8" (AK-47), "3-shot limb: 77.7"
    (UMP45, whose limbs take more damage) or "1-shot torso: 100.0–300.0" (M107).
  - Rows already ranked by First STK reuse that result. Every other row gets an
    extra first-shot simulation per part (500 runs).
- **Average one-shot ranges only for setups that fire pellets** (shotguns or a
  buckshot conversion). Everything else shows N/a.
  - For a single bullet the average is the same edge as the First STK range,
    just measured on a coarser 2-stud grid (the Henry's 87.5 vs 87.9).
- **Missing values read "N/a"** in the preview, the copied table and the saved
  CSV / Excel, and sort last. Empty attachment slots stay blank.

## Batch 15

- Missing values now read **"N/A"** (was "N/a").
- The single First STK range column is now three fixed columns: **First STK
  range (head)**, **(torso)** and **(limb)**. Each holds the shot count and
  range for that part, e.g. "2-shot: 87.9". There's no more picking between
  parts.

## Batch 16

- The First STK range columns are now ordered **limb, torso, head**. The
  average one-shot columns next to them follow the same order.

## Batch 17

- New goal in *Best setups · your guns*: **First STK range (auto: limb or
  torso)**. Every gun is ranked by First STK range:
  - on the limbs if it's a single-bullet gun whose limbs take more damage than
    its torso;
  - otherwise on the torso (pellet guns always the torso).
  - The part is chosen from the bare gun. The goal column names it, e.g.
    "2-shot: 50.5 (limb)" for the UMP45 / PDX-45 and "3-shot: 130.2 (torso)"
    for the AK-47.
  - `stk_auto_part()` in `analysis.py`.

## Batch 18

- **Fixed the First STK tie order.** It used to be range → handling → recoil
  for every gun. Now:
  - **single-bullet guns that need several shots** go range → **recoil**
    (distance from aim) → **handling**;
  - one-shots and pellet guns keep range → handling → recoil.
  - The order is set per setup (pellet count and shot count) and applies to
    the finder, the every-gun export, and the step that removes attachments
    that do nothing.
  - Example: the AK-47's 3-shot torso list is now sorted by distance from aim
    (0.821, 0.821, 0.842, 0.842, 0.852…).
  - New test `test_stk_recoil_before_handling`. Finder, export help text and
    README updated.

## Batch 19

- **Goal pickers show each goal's description on hover.** The Goal list in
  *Best setups · your guns* and in the Best setup finder opens RecoilSim's own
  menu. Hovering a goal shows what it does underneath the list, and hovering
  the closed picker shows the chosen goal's description. Keyboard: Enter /
  Space / Alt+↓ open it, Esc closes it. (`HINT_SETS` and `.selmenu` in
  `core.js` / `style.css`.)
- **Best setup finder:** the goal description no longer sits as text under the
  goal. It's in the hover instead.
- Added a description for *First STK range (auto: limb or torso)*.

## Batch 20

- The First STK range (head) and (limb) goal descriptions now repeat the full
  explanation, like the torso one. Each also says when that goal is picked
  automatically:
  - torso: guns that can one-shot the torso;
  - limb: single-bullet one-shot guns whose limbs take more damage;
  - head: never.
  The logic was already the same for all three; only the text was shorter.

## Batch 21

- **Recoil-before-handling now applies to every setup that needs more than
  one shot, pellets included.** Batch 18 only swapped the order for
  single-bullet setups, so pellet conversions that don't one-shot still went
  handling first. Examples: the TAR-21 with TAR Duplex Ammo (3-shot torso) and
  the Skorpion with SKORP Rat Shot (2-shot torso).
  - Now any setup that needs 2+ shots ranks range → recoil → handling.
  - One-shots keep range → handling → recoil.
  - Goal descriptions, export help text and README updated.

---

# 9 November 2026

## Batch 22 — feedback round

### Search ranking
- **Fixed: First STK goals ignored small recoil gains.** Recoil only broke ties
  when it differed by 0.001 studs of distance from aim. At 100 % recoil control
  a Full Stock only takes about 0.0005 off, so it counted as a tie and the
  handling tie-break picked a laser instead. The Type 88 chose the Yellow
  Laser for this reason. The threshold is now 0.0001 studs, the same as the
  accuracy goal. The Type 88 now picks Full Stock (and DCL 120 is no longer
  dropped for the same reason).
- **Fixed: attachments that only change handling were treated as "no
  attachment".** The red Laser (+20 % sprint and sprint-to-aim speed) and the
  Blue Laser (+7 % aim speed) were grouped with an empty slot and never tried.
  Whenever handling breaks ties, they are now searched as their own options.
  The finder's slot cards also count them as options.
- **New: tie-breakers you can order yourself.** In the finder's Search section
  and in *Best setups · your guns*, choose *Default* (the built-in order) or
  *Custom*.
  - Custom: tick any of less recoil, better handling, more damage / mag, less
    climb and less spread, and move them up or down.
  - Fewer attachments always comes last.
  - With a custom order, an attachment stays in a setup only if it helps the
    goal or a ticked tie-breaker. For example, *Closest to aim point* with
    handling ticked adds handling-only attachments on top.
  - The finder and the export share the setting, and it's kept across
    restarts.
  - Server side: `tiebreak` in the search request, `TIEBREAKS` /
    `default_tiebreak()` in `optimizer.py`. Every evaluation now records
    distance from aim and damage per mag.

### Simulation accuracy
- **Bullets now leave the barrel (hip) or the sight part (aimed)**, as in the
  game's `FirearmObject.fire`, using the gun model.
  - Recoil turns the gun about its pivot in front of the camera (`mainoffset`),
    not about the camera.
  - Hip-fire shots land a fixed offset from the crosshair at every range (AK-47:
    0.75 st right, 0.71 st low). Recoil control doesn't remove that offset.
  - Aimed shots change by well under 0.01 st.
  - `models.fire_pose()`, `GameData.use_models()`, `WeaponConfig.pose`; search
    workers load the models too.
  - README limits updated. New test `test_fire_point`.
- Fixed the `RuntimeWarning: Mean of empty slice` spam (analysis.py) when no
  pellet of a shot reaches the target.

### Interface
- **Loading screen** on start-up. It shows what's loading and fades out once
  the 3D range has drawn the gun (it never stays longer than 20 s). The "pick
  up where you left off?" question comes after it.
- **Export keeps its settings.** Closing and reopening the export no longer
  resets the scenario to the range's values; only the first open copies them
  (*Copy from range* does it on demand). Every export option is also part of
  the session save, offered again on the next start.
- **Gun classes in the game's loadout order everywhere:**
  - primaries: assault rifle, battle rifle, carbine, shotgun, PDW, DMR, LMG,
    sniper rifle (the Assault / Scout / Support / Recon kits in turn);
  - then secondaries: pistols, machine pistols, revolvers, other.
  - The gun picker and the export gun list have *Primaries* / *Secondaries*
    headings.
- **Exclusions reworked.** There is one chip per attachment.
  - Click excludes it on every gun.
  - **Right-click** opens a list of the guns that can use it, to exclude it on
    some guns only. The chip turns orange and names the guns.
  - "Gun only" entries no longer clutter the list as separate chips.
  - Turning an attachment on for every gun replaces its gun-only entries.
  - This applies in the default-list editor and the export's own exclusions.
- New test `test_custom_tiebreak_keeps_handling_attachments`. README updated
  throughout.

## Batch 23 — recoil editor, designer, controller input, audit

### New
- **Recoil tab** (next to Gun stats): the gun's own recoil per stance (aimed /
  hip) and part.
  - The parts are camera, gun turn, gun move and view shake. Each lists every
    axis's spring layers (damping, speed, mean, variance) and the recovery
    springs with their delay.
  - Every number is editable; **+ layer** / **×** add or remove layers.
  - Edited guns use their recoil everywhere (range, pattern, finder, export —
    search workers included). Attachments still apply on top.
  - **Export**: the game's own recoil text format, taken from the game's weapon
    editor (`PageWeaponEditorRecoilExport`). Copy it or save it as .lua.
  - **Import** reads that format back. **Reset** returns to the game's values.
  - Edits are part of the session save.
  - Code: `recoil_edit.py`, `GameData.set_recoil_overrides()` /
    `base_recoil()`, `/api/recoil*`.
- **Recoil designer** (*Recoil → Design…*).
  - A zoomable dummy at a chosen range. Click the shots in order, as a line
    (shots spread evenly along it) or one point per shot. Drag to move a
    point, right-click to delete it.
  - Helpers: start from the gun's pattern, mirror, smooth.
  - Settings: detail (1–3 spring layers) and randomness. Works for aimed and
    hip fire.
  - *Make recoil* fits the camera springs: a least-squares fit of the kicks
    inside a multi-start search over damping and speed, through the real
    simulator. It shows the new average pattern and the average miss.
  - *Use it on this gun* writes the fit into the Recoil tab.
  - Code: `recoil_fit.py`, `/api/recoil/fit` and `/api/recoil/path`.
- **Input: mouse & keyboard / controller** on the range, in the finder and in
  the export.
  - On a pure controller the game halves the camera kicks
    (`FirearmObject.impulseSprings`); that is now simulated
    (`SimSettings.controller`).
- **Settings parity.** The finder and the export got the range's remaining
  settings: input, shots per mag (export: best setups) and click rate.

### Changed
- **Tie-breakers.** *Custom* now opens a compact drop-down list instead of
  growing the panel. The chosen order shows as one line next to it.
- **Exclusions.** Ticking every gun an attachment is on (for example the only
  gun it's on) now counts as excluding it everywhere, so the chip just turns
  red.
- **Default exclusions.**
  - Taken off: DCL 120, the Muffler and Oil Filter variants on 27 / 24 guns,
    and Suppressor..?.
  - Added: Chainsaw Grip.
  - Edited lists follow automatically.
- **Everything survives a relaunch.** "Load previous session" brings back:
  - the finder's results (last 6 guns searched), its scenario and its other
    settings;
  - finished or stopped every-gun export tables and an imported sheet (kept
    separately, as they can be large);
  - edited recoil;
  - the simulation that was on screen (it is run again).
  The finder's scenario now also keeps your values instead of re-copying the
  range's every time it opens (*Copy from range* still does that).

### Audit fixes
- The tie-breaker *Custom* button didn't open its list (the click handler
  read the button after re-rendering it).
- The recoil designer's search could be poisoned by spring settings that fling
  shots off the target (NaN paths). It now measures each layer with a small
  kick and skips invalid settings.
- Small layout fixes (finder labels, the export click-rate box).
- Tests added: recoil text round trip and override, designer fit, controller
  halving, the new default list. 40 tests, all passing.

## Batch 24

- **Fixed: the start-up screen showed as a giant logo instead of fading.** A
  stylesheet edit in Batch 23 had dropped its styles. They're back, and the
  overlay now also carries its essential layout inline, so it can't show
  unstyled again.
- **Recoil tab:**
  - New **Blank** button next to Reset. It sets every recoil value to 0
    (aimed and hip, every part, recovery included) and leaves one layer per
    axis, to build recoil from scratch. Reset brings the game's values back.
  - Renamed: Gun turn → **Rotational**, Gun move → **Translational**, View
    shake → **Head Camera**.

## Batch 25 — recoil designer rebuilt

- **Every shot is editable.** The pattern is now the whole magazine, one
  numbered dot per shot. *Move shots*: click any shot, drag it, nudge it with
  the arrow keys, type its exact x / y, step through shots with `[` / `]`.
- **Per-shot weight**: Free / Soft / Normal / Strong / Lock decides how tightly
  the fit has to hit each shot.
- **Three tools**: *Draw line* (shots spread along it), *Place shots* (one
  click per shot), *Move shots*. The line now always starts at shot 1, which
  fires before any recoil.
- **Shots after the line**: *Line covers* sets how many shots the line spans;
  the rest are *Free*, *Settle* around the last point, or *Keep going* in the
  line's direction — and each can still be moved by hand, so the end of the
  magazine is fully designable.
- **More layers**: Auto, or 1–16 per direction (was 1–3). Fits are much closer:
  in testing a zig-zag pattern fits to ~0.06 st average miss.
- **Editable result**: the fitted layers (damping, speed, kick, variance) are
  listed and editable, layers can be added or removed, and every shot's landing
  point redraws live. *Re-fit kicks* keeps your springs and solves the kicks.
- After a fit the canvas shows where every shot of the magazine lands, red
  miss lines, the average miss and the furthest-off shot (click to select it).
- *Spread* shows 150 simulated magazines with randomness; *Randomness* updates
  a finished fit straight away.
- *Undo / Redo* (Ctrl+Z / Ctrl+Y) for every pattern edit; keys L / P / M pick
  the tool.
- Server: new fitting engine (`recoil_fit.py`), `/api/recoil/path` (a recoil's
  path for any number of shots, optional spread), recoil layers allowed per
  axis raised to 16.
- Note: the game has no per-shot recoil, recovery or damping — every shot gets
  the same kick on each layer. Per-shot control is over where each shot should
  land; the layers are what you tune.
- Tests: designer fit with free shots and fixed-spring refit. 40 tests passing.

## Batch 26

- **Field of view** (Settings) now goes from 60° to 120°, default 80°. Saved
  settings that still had the old default move to 80; a value you set
  yourself is kept (clamped to the new range).
- **Fixed: "invalid literal for int() with base 10: 'auto'"** in the recoil
  designer. This came from RecoilSim still running the code from before the
  Batch 25 update (the page was new, the server was not). Restarting fixes it.
  To stop this catching you out again, the page now checks whether the server
  is older than its files and, if so, shows a banner asking you to restart.

## Batch 27 — recoil designer, round two

- **Fixed: designed recoil felt floaty and didn't snap back.** The game pairs
  every recoil layer with a recovery spring *by layer number*, and switches to
  it once no shot has come for the delay (0.1 s on almost every gun — so with
  most automatics it happens between shots, too). The old designer kept the
  gun's recovery list while replacing its layers: new layers got another
  layer's recovery spring, or none (they never recovered), and the fit was
  free to use slow, barely-damped springs. Now every designed layer has its own
  recovery spring, the fit models the switch exactly, and the *Game-like* feel
  only uses springs like the game's own guns (slow springs never bounce).
- **Snap back** (Camera tab): how soon after the last shot the view is back at
  the centre (default 0.6 s, or off), plus the recovery damping, speed and
  delay new layers start from.
- **Spread rings instead of exact coordinates**: each shot's ring says how
  widely it may land around its point (± left/right, ± up/down). Set rings on
  a few shots (or one size / a growing size for all); the ones between follow.
  Make recoil solves every layer's variance to match, adding randomness-only
  layers where needed. Drag the ring's handles or Shift+wheel to size it.
- **A line through the shots in every tool** (Place and Move too).
- **Gun & view tab**: Rotational, Translational, Head Camera and camera roll —
  every axis's layers with recovery springs and delay, presets, *This gun's
  own*, or copy a part from any gun. Live preview.
- **Start from any gun's recoil**; *Copy pattern* now also copies the spread.
- **Camera tab**: feel (Game-like / Smooth / Free), layers, snap back,
  **Punch** and **Side shake** per shot, randomness. Layers table with
  recovery columns, **lock** (kept through Make recoil), *Re-fit kicks*,
  *Gun's camera layers*.
- **Motion chart**: camera, gun and view-shake angles over time, with when
  the view is back at the centre.
- **Test fire**: fire a magazine on the range with the design, then use it,
  fire again or go back.
- **Faster and closer fits** (a second or two): the search runs on exact
  spring maths, keeps the best few combinations at each size, tunes recovery
  springs too, and corrects the kicks with the simulator. The G11K2's own
  pattern and spread, rebuilt from scratch: about 0.01–0.07 st average miss at
  50 st; with its own springs the kicks come out exactly (1.5, 0.35).
- **Tie-breakers**: *Default* now shows the built-in order for the chosen
  goal on the line under the buttons, like *Custom*. Long lines end in "…";
  hover shows the whole list.
- **Start fresh** now resets the tie-breakers, the default exclusion list and
  full-screen choices too (the Settings panel stays). A session that only
  changed recoil, export options or those also gets the question now, instead
  of being dropped silently.
- Tests: designed layers carry their own recovery and snap back; the G11K2
  rebuilt from scratch and from its own springs. 41 tests passing.

## Batch 28 — README check

README brought up to date with the code:
- Recovery explained as the game does it: each layer switches to the recovery
  spring with the same number after the delay, and on guns slower than
  600 rpm that also happens between shots (simulation section and Recoil tab).
- Controller input moved from *Limits* to *How the simulation works* (it's
  modelled, not a limit).
- Display settings: field of view 60–120° (default 80°), translucent panels.
- Starting up: `--data` option; restart after copying in a new version (and
  the banner that says so).
- Recoil designer: toolbar switches (Rings, Spread), Motion chart chips, what
  Test fire restores, the design staying until you open it for another gun.
- Export: tie-breakers and input in the every-gun options; *Copy from range*
  lists everything it copies (input, shots per mag, click rate).
- Folder layout: `recoil_edit.py`, `recoil_fit.py`, `recoil.js`, `designer.js`.

## Batch 29

- **Make recoil moved out of the Camera tab.** It's now the big button at the
  bottom of the designer's side panel, visible on every tab, with the result
  (average miss, furthest-off shot) under it. It pulses while the result is
  out of date and says so ("Something changed — make it again"); Ctrl+Enter
  works too. *Use it on this gun (aimed / hip fire)* and *Test fire* sit under it.
- **Fixed: clicking a shot didn't show its settings.** The shot panel lives on
  the Pattern tab, so with the Camera or Gun & view tab open a click selected
  the shot without showing anything; and clicking a shot's orange landing dot
  (rather than its target marker) selected nothing. Now a click on either
  selects the shot, switches to the Pattern tab and scrolls its panel into view
  (it flashes briefly). In *Place shots*, clicking a shot you already placed
  selects it instead of placing another one on top.

## Batch 30

- *Make recoil* is now **Combine Recoil**.
- The button, its result and *Use it* / *Test fire* are locked to the bottom
  of the designer's side panel on every tab: the open tab scrolls above them,
  and the result area has a fixed height, so nothing moves when the tab,
  the selected shot or the result changes.
- The line of small text inside the button is gone. The button still pulses
  while the result is out of date, and the result area says "Changed since the
  last Combine Recoil". Ctrl+Enter still works.

## Batch 31 — designer fixes

- **Fixed: "After the line" did nothing with placed shots.** It only looked at
  the drawn line, so with *Place shots* (or a line covering the whole magazine)
  every later shot was free and the recoil ran off to the side. It's now
  **After your shots**: it starts after the last shot you gave a place, line or
  placed, in the direction of your last shots. *Settle* is the default.
- **Free shots can't run away any more.** A free shot gets a very light hint —
  along the straight line between the placed shots around it, or carrying on
  after the last one — that only matters when nothing else does.
- **Fixed: recoil that "spazzed out".** Three causes:
  - Between shots the fit couldn't see the view, so springs could twitch
    wildly between shots and still land every one. Extra checks now keep the
    motion between two shots near the line between them, and the return after
    the last shot a smooth glide (no more overshoot dips). New **Smoothness**
    setting (Camera tab, default 30 %).
  - Layers could cancel each other with huge kicks; the kicks are now kept in
    check.
  - With *Randomness*, each layer's variance was a share of its own kick, so
    cancelling layers piled up enormous spread (±4 st at shot 30 in one test).
    Randomness is now a share of each shot's step along the pattern, and the
    variances are solved to match (±1 st there).
- **Fixed: resizing one spread ring resized all of them.** Rings used to carry
  over to the shots around them; now each ring belongs to its own shot. *Set* /
  *Growing* put a ring on every shot; shots without a ring use Randomness.
- Test updated: recreating the G11K2 from its own springs uses Smoothness 0.

## Batch 32

- **Clear now clears the combined recoil too** (the orange path, spread and
  miss lines): the pattern, rings and the camera go back to what the design
  started from. Gun & view edits stay, and *Undo* brings everything back,
  including whether the result was up to date.
- Until you press Combine Recoil, the recoil you started from is drawn as a
  grey dashed path (a reference, not a result); orange is only a combined
  result.

## Batch 33

- The orange path, spread and landing dots of the gun's own recoil show again
  when the designer opens (Batch 32 had turned them into a faint grey line
  before the first Combine Recoil). Orange is always what the recoil being
  designed does; *Clear* puts it back to the recoil you started from.

## Batch 34

- **Reset** button in the designer's toolbar, next to Clear: everything back to
  how the designer opens — the gun's recoil as it is now (every part, Gun &
  view included, *Start from* back to it), no pattern or rings, and the
  default settings (feel, layers, smoothness, snap back, recovery, punch,
  shake, randomness, After your shots, magazine, range). Undo brings the
  pattern and recoil back.

## Batch 35

- **Clear empties the canvas again**, while the gun's own orange recoil still
  shows when the designer opens: Clear hides the orange path, spread rings,
  landing dots, miss lines and the Motion chart (and undoes Combine Recoil).
  They come back with the next Combine Recoil, Reset, Copy pattern, a new
  *Start from*, the other stance, or an edit to the camera layers or Gun &
  view parts. Drawing a new pattern keeps the canvas clean. Undo brings back
  what Clear removed.
