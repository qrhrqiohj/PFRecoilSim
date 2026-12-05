# RecoilSim

An offline shooting range that recreates the game's recoil system shot for shot.
Pick any gun, bolt on attachments exactly as the in-game loadout allows, set the
range, and look down the sights of the gun as it empties a magazine into a target with
the game's character hitboxes. Run thousands of mag dumps in a second to get a
heatmap, or let the optimiser find the best attachment setup for a range.

**Use it in your browser, nothing to install: https://qrhrqiohj.github.io/PFRecoilSim/**

## Quick start (Windows)

1. Install Python 3.9 or newer from python.org (tick "Add python.exe to PATH").
2. Double-click **RecoilSim.bat**. Nothing else to install: the simulator is the same
   Rust engine as the site's (WebAssembly, in `web/engine/`), and Python only serves the
   page and keeps your data files.
3. Your browser opens the range at `http://127.0.0.1:8765/`. Keep the black
   console window open while you use it; close it to quit.

Any OS: `python run.py` (options: `--port 9000`, `--no-browser`, `--data
path/to/game_data.json.gz`).

After copying in a new version, close RecoilSim and start it again: the page
loads the new files straight away, but the server keeps running the old code
until it's restarted. If that happens, a banner at the top says so.

## Starting up

A loading screen covers the window until the 3D range has drawn the gun, then
fades out. RecoilSim always starts from its defaults (AK-47, 50 studs, aimed, no
attachments). If your last session changed anything, it asks whether to pick up
where you left off or start fresh; if it didn't, it just starts. Loading brings
back everything from last time:

* the gun and its attachments (per gun), every Setup setting (fire mode,
  recoil control, input, shots, click rate…), 1st / 3rd person and the camera
  orbit, sound, playback speed, the pattern view / fit / zoom, the open tab and
  hidden panels, and saved patterns;
* the simulation that was on screen (it's run again: results that size aren't
  stored);
* edited recoil (Recoil tab), per gun;
* the setup finder's goal, scenario, sight, recoil control, exclusions
  and its **results** (the last few guns searched);
* every export option (scenario, goal, guns, exclusions, locks…), finished or
  stopped **every-gun tables**, and an imported sheet.

*Start fresh* also puts the Settings panel (gear icon: game data version, field of view, sound, graphics…) back to its defaults, switching back to live game data if the test place's was in use; so does its *Restore defaults* link. A changed setting or the test place's data alone is enough for the question to be asked.
*Start fresh* resets everything else straight away — the tie-breakers go back to
*Default*, the default exclusion list to the built-in one, the finder and
export leave full screen, stored results are dropped — and the old session's
save is replaced once you change something. (A session that only changed
recoil, export options, tie-breakers or exclusions also gets the question.)

The finder's and the export's scenarios start from the range's the first time
you open them; after that they keep what you set there, also when you close and
reopen them (*Copy from range* takes the range's values again).

Gun classes are listed in the game's loadout order everywhere: primaries
(assault rifles, battle rifles, carbines, shotguns, PDWs, DMRs, LMGs, sniper
rifles), then secondaries (pistols, machine pistols, revolvers, other), each
class in unlock-rank order.

## What's on screen

The range fills the window. Everything else floats on top of it: a top bar,
**Setup** on the left, **Analysis** on the right and a small dock at the bottom.
Hide either panel with its panel icon (or **[** / **]**) to see more of the range.

| Part | What it does |
|---|---|
| **Top bar** | The gun picker (click the gun name or press **G**: search, filter by class, arrow keys + Enter), **Best setup**, **Export**, display settings (gear) and the controls / shortcuts sheet (**?**). |
| **Setup** (left) | *Attachments*: the five slots; click one to pick from only the attachments that gun can use, with each attachment's description. Ones the game doesn't allow together with what you have on are marked; picking one warns you and lets you swap or **equip it anyway**. Best setup, Export and Kill ranges leave such setups out unless you turn *Skip restricted* off (Kill ranges: *Also include → Restricted attachment pairs*). *Reset* clears them. If an attachment adds or removes fire modes (e.g. a conversion kit), the fire-mode buttons update and keep your mode when it still exists. *Target*: range, aim point, stance, sight (aimed / hip fire) and **Mouse aim** (off by default): control the recoil yourself. Hold the **right** mouse button and move the mouse to turn your view (shoot with the left button as usual, or use *Fire mag*); every bullet lands where you were aiming when it fired, with hits worked out by the same hitbox rules as the simulator. *Mouse sensitivity* sets how far the view turns per pixel (1× = the point under the cursor moves to the centre). While the right button is held the mouse pointer is locked to the range (hidden and kept still), so it can't drift onto the panels and every click stays on the range. Your aim carries over between magazines and only re-centres when you reload (**R**). *Shooting*: fire mode and recoil control; *More options* has shots per mag, click rate for semi / burst, enemy health, game FPS and bullet drop. |
| **Range** (background) | Endless baseplate and back wall with the target dummy at the chosen distance. In **1st person** *Aimed* puts the gun in the game's aim-down-sights pose (optics zoom, scopes black out the edges) and the gun fades so the target stays visible; *Hip fire* uses the hip pose. **3rd person** shows the gun on a stand; right-drag (or middle-drag, which works even with Mouse aim on) to orbit, scroll to zoom. **Hold the left mouse button** on the range to shoot and let go to stop: the magazine carries on from where it stopped on the next press, and the recoil springs keep recovering during the pause exactly as in game. Presses and releases follow the game's trigger code: on semi-auto and burst guns each click is one trigger pull, clicks while the gun is still cycling are ignored, letting go early cuts a burst short unless the gun has burst lock, binary triggers also fire on release, force-capped guns ignore clicks until the cap allows, and auto-burst guns (e.g. the AN-94's 1800 rpm pair, which restarts with every pull) wait 60 / fire-cap after you let go. With recoil control above 0 %, the view and gun also show the shooter pulling against the climb. Tracers fly with real bullet travel time and holes stay until you clear them. |
| **Dock** (bottom) | *Fire mag* empties a whole magazine (**F**; again to stop), 1st / 3rd person (**V**), playback speed (takes effect immediately, even mid-magazine), sound, new magazine (**R**) and clear bullet holes (**C**, also clears the shots in the pattern). Above it the read-out shows the fire mode and **fire rate** (while firing: the live rate of the last few shots, so burst rates, auto-burst and heat ramp-up show), ammo left, hits, head / torso / limb hits, damage and the kill time. |
| **Analysis → Pattern** (right) | Front view of the target at range with the exact hitboxes. *Heatmap* / *Shots* / *Both* switch what's drawn; − / + (or the mouse wheel) zoom and the fit button switches between fitting everything drawn and fitting the target. **Simulate** runs any number of full magazines (1 to 100 000) in one go; with *Auto* on it re-runs whenever the setup changes, and the bin icon (or **X**) clears the result. The six key results are shown as tiles (hover *Climb* / *Spread* / *Dist. from aim* — the average distance of every bullet from where you aim — for what they mean); *Show all results* adds six more and the hit chance of every shot in the mag. **Compare**: *Save pattern* keeps the current heatmap and numbers (up to 6). Saved patterns are drawn in their own colour as outlines of the areas holding 50 % (solid), 80 % (dashed) and 95 % (dotted) of their bullets plus their average recoil path, and a table compares them with the current setup (green / red = better / worse). The eye hides one, × deletes it. |
| **Analysis → Recoil** | The gun's own recoil values (before attachments, which still apply on top as in game), per stance (aimed / hip fire) and part: **Camera** (turns the view, and with it the gun and the bullets: the main climb), **Rotational** (turns the gun in front of the camera), **Translational** (moves it, mostly the visible kick back) and **Head Camera** (moves only what you see; bullets don't follow it). Every axis lists its spring layers — damping, speed, mean kick, variance — and its recovery springs with their delay: layer 1 switches to recovery spring 1, layer 2 to recovery spring 2 and so on, once no shot has come for the delay (on most automatics that also happens between shots). Edit any number, **+ layer** / **×** to add or remove layers. Edited guns are marked *edited* and use their recoil everywhere (range, pattern, finder, export); **Reset** goes back to the game's; **Blank** sets every value (aimed and hip, recovery included) to 0 with one layer per axis, to build recoil from scratch. **Export** gives the recoil in the game's own text format (the weapon editor's recoil export, `gunData.recoil["aimRotation"] = {...}`) to copy or save as .lua; **Import** reads that format back. **Design…** opens the recoil designer (below). |
| **Analysis → Gun stats** | Compiled stats of the current setup and the damage-over-range graph. Dots on the curves mark the **shots-to-kill breakpoints** with their range, coloured bands underneath show shots to kill, and hovering reads off damage and shots to kill at any range. Scroll to zoom, drag to pan, double-click to reset. **All stats** below it lists every stat the gun has, each one editable (before attachments, like the Recoil tab; → shows the result with yours). **Export** / **Import** use the game's own `gunData.… = …` format (values RecoilSim doesn't use, like arm poses and sounds, go back out as they came in), **Reset** and **Blank** work like the Recoil tab's. Edits are used by the range, the pattern, the finder and the export, and are saved with the session; Kill ranges and Diff always use the game's values. |
| **Display settings** (gear) | Field of view (60–120°, default 80°), how visible the gun stays while aiming, tracers, range markers, shot numbers in the pattern, heatmap colours, translucent panels and volume. **Session**: export everything you've set up (gun, attachments, range settings, edited recoil and stats, saved patterns, exclusions, tie-breakers; search results if you want) as a file or a code, and import someone else's. Use your browser's zoom (Ctrl + / Ctrl −) to make the whole interface bigger or smaller. |

Clicking the range always takes keyboard focus off boxes, so the shortcuts
reach the range. **Esc** closes whatever is open.

**Simulating magazines:** 500 mags of a 30-round gun take well under a tenth
of a second. Very large runs
are capped at 3 million bullets (shotguns hit that sooner), and a new run
cancels one that's still going, so the range never gets stuck behind it.

**Recoil control:** 0 % means nobody touches the mouse: the pattern is exactly
what the gun does on its own. 100 % means a shooter who has perfectly learned
the average pattern and pulls against it, so only the random part is left. The
optimiser uses the same setting, so you can optimise for "raw" guns or for
skilled players.

**Units:** distances are in **studs** (shown as *st*), Roblox's unit of
distance. The target dummy is 5 studs tall, and one stud is about 28 cm.
*Climb* is how far the average pattern drifts from the aim point (after your
recoil control) and *spread* is how far bullets scatter randomly around that
average; both are measured on the target at the chosen range.

## How the simulation works

Everything below was read from the game's scripts and is reproduced, not
approximated, unless listed under *Limits*.

* **Recoil springs.** Three layered spring groups move the shot: camera body,
  gun rotation and gun translation. Each layer is a 3-axis damped spring solved
  analytically (the game's `Vector3Spring`). Every shot adds a random velocity
  impulse per layer and axis, uniform in *mean ± variance*, scaled by
  `(1 − fire-mode stability) × (1 − stance stability)` (stand 0, crouch 0.15,
  prone 0.1). Camera *head* springs only shake the view and never move bullets,
  same as the game.
* **Recovery.** When an axis has gone `delay` seconds without an impulse it
  switches to its recovery damping and speed — each layer to the recovery
  spring with the same number (a layer without one keeps its own) — and back
  on the next shot. The game checks this once per rendered frame, so the
  simulator does too. Almost every gun uses a 0.1 s delay, so on guns firing
  slower than 600 rpm the recovery springs also act between shots.
* **Controller input** (*Mouse & KB* or *Controller*: Setup panel, finder and
  export). On a pure controller the game halves the camera's recoil kicks
  (view and head camera); the gun's own kicks and the spread stay the same
  (`FirearmObject.impulseSprings`).
* **Frame timing.** Shots fire on frame boundaries (several per frame if the
  fire rate is higher than the frame rate). The game's clock keeps running
  while its fire loop runs inside a frame, so guns with near-instant multi-shots
  (AF2011-A1, Sawed Off, Stevens DB, Ropod Shotty: 2 rounds; M7644: 4 rounds,
  all at 999 000 rpm) fire every round of the shot in the same frame, from the
  same point of the recoil. A shot's direction is read before
  that frame's recoil impulse, so the first shot always goes exactly where the
  gun points. Change *Game FPS* (any value, e.g. 87.5, or pick a common one) to see how frame rate affects patterns.
* **Fire modes.** Auto, semi, burst, binary, switch, single/double action,
  auto-burst (hyperburst, e.g. the AN-94 fires its first two rounds at
  1800 rpm, then 600 rpm), fire caps, aimed fire rate, heat fire-rate springs
  (fire rate that ramps up on guns like the PKM or USAS-12, or drops on
  semi-autos when spammed, then recovers), fire and recoil delays, and
  animation-limited fire rates.
* **Hip fire.** The hip spread spring is kicked by the current crosshair size,
  as in the game.
* **Pellets.** Shotgun pellets use the game's quasi-random gaussian sample
  sequence (`SamplePointGenerator`) with spread, choke and x/y bias.
* **Center spread** (test place, supported for either data version). A layer
  applied before the pellet spread: each shot's whole pellet pattern is
  centred on a random point up to `centerspread` from where you aim, then the
  pellets spread around that point. Slugs use only center spread, buckshot only
  spread, flechette / duplex / bolo both (Flechette + Full Choke: a tight
  cluster that lands well off the aim point). *Gun stats* lists both values
  and their size at the current range. See *Limits* for how exact it is.
* **Ballistics.** Bullet speed, bullet acceleration and gravity (196.2
  studs/s²), with a 2-second bullet lifetime.
* **Hitboxes and damage.** The character hitboxes are head 1×1, torso 2×2, arms
  and legs 1×2 studs with a 0.1-stud margin. When a bullet is within the margin
  of several parts, head beats torso, torso beats arms, and arms beat legs.
  Damage comes from the gun's damage graph at the bullet's travel distance ×
  `multhead` / `multtorso` / `multlimb`.
* **Attachments.** The game's stat-modifier pipeline (setters, adders, table
  inserters and removers, relative and true multipliers) is ported one-to-one,
  including weapon-specific overrides from attachment sets and the
  priority/ordering rules.

### Verified against the game

`tests/` contains reference results generated inside Roblox Studio by the
game's own modules:

* 16 random gun + attachment setups compiled by the game's
  `StatModifierInterface` match the simulator's compiled stats exactly.
* A full AK-47 magazine run through the game's `RecoilSprings`, `Vector3Spring`
  and `CFrameLib` (with a controlled clock) matches the simulator's recoil path
  to within 0.00001°.

Run the tests with `python -m unittest discover tests`.

The app itself runs the Rust engine, which is held to the Python one: `python tools/golden.py
sim` writes what the Python engine answers (simulations, searches, kill tables, exports, the
changelog, error messages) to `crates/golden/`, and the Rust engine must give the same answers,
both natively (`cargo test --release -p recoilsim-core`) and as the built WebAssembly in Node
(`python tools/build_wasm.py`). `tools/build_site.py` refuses to build the site from an engine
that hasn't passed. `docs/RUST_PLAN.md` has the details and timings.

### Limits

* Center spread: the values (`centerspread` on guns, and the ammo / choke
  setters, adders and multipliers that change it) come straight from the test
  place, but the place files don't contain the firing code that uses them. The
  simulator follows the patch notes: one centre per shot, uniform inside a disc
  of radius `centerspread` (the notes call it "more consistent" than spread,
  so no long gaussian tail), shared by every pellet of that shot.
  `center_offsets` in `recoilsim/simulate.py` is the one place to change if
  the real formula turns out different.
* The gun is static: walking, idle and sniper-scope sway are not modelled.
* Gun models: the exact part layout (position, size, colour, attachments,
  optics) comes from the game, but Roblox only lets Studio read a mesh's shape
  if you own the mesh asset. Mesh parts and unions it can't read are drawn
  as stand-in shapes built from their bounding boxes: tube-shaped ones (scope
  bodies, suppressors, barrels) as cylinders, lenses as tinted glass, and the
  rest as slightly rounded blocks. The exporter grabs real shapes for any
  meshes it is allowed to read.
* Bullets leave the gun where the game fires them from (`FirearmObject.fire`):
  the **barrel** at the hip, the **sight part** when aimed. The recoil springs
  turn the gun about its pivot in front of the camera, as in game, so the gun's
  lever arm moves the fire point too. Hip-fire bullets fly parallel to the view
  from the barrel, so they land a fixed offset from the crosshair, the same at
  every range (the AK-47's: 0.75 studs right, 0.71 low). Recoil control pulls
  against the recoil only, not that offset. (The fire point needs the gun
  model; a gun without one fires from the camera.)
* The game starts each bullet part-way through its first frame. That changes
  its travel time by under a frame but not where it lands, so it's left out.
* Recoil control is an idealised model: a fixed percentage of the average path.
* Penetration and map geometry are not simulated, and targets don't move.

### Recoil designer

*Recoil → Design…* builds recoil the game can run from what you lay out: where
every shot of the magazine lands, how widely it spreads, how the camera snaps
back, how the gun kicks and the view shakes. Whatever the recoil being designed
does is always on screen — every shot's landing point (orange), its spread
ring, red lines to your targets, and the **Motion** chart under the canvas
(camera, gun and view-shake angles over time, with when the view is back at the
centre after the last shot).

The design starts from the gun's recoil as it is now; **Start from** (Pattern
tab) picks its game values or any other gun's recoil instead — every part.

**Pattern tab** — the canvas tools (keys L / P / M):

* **Draw line** — click points along the path; the first *Line covers* shots
  are spread evenly along it. It always starts at shot 1 (which fires before
  any recoil, so it lands where you aim).
* **Place shots** — each click puts the next shot exactly there (clicking a
  shot you already placed selects it instead).
* **Move shots** — click any shot (its marker or its orange landing dot) to
  select it — the Pattern tab opens on its panel — and drag it; arrows nudge it
  (Shift: more), `[` / `]` step through the shots, Delete frees it. Drag the small squares on
  the selected shot's ring (or Shift+wheel) to size its spread.

A thin line joins the shots in order in every tool. **After your shots**
decides the shots after the last one you gave a place (on the line or placed
yourself): *Settle* around it (the default), *Keep going* in the direction of
your last shots, slowing down (both soft targets), or *Free* (no target — only
a very light hint to carry on, so the springs can't run off sideways). A free
shot between two placed ones gets the same light hint along the straight line
between them. *Copy pattern* puts
every shot of the current recoil — and its spread — on the canvas to edit.
*Undo / Redo* (Ctrl+Z / Ctrl+Y), *Mirror* and *Smooth* work on the pattern;
*Clear* empties the canvas: the pattern, rings and the orange recoil (path,
spread, landing dots and the Motion chart), and undoes Combine Recoil (the
camera goes back to what the design started from; Gun & view edits stay). The
orange comes back with the next Combine Recoil, Reset, Copy pattern or any
change to the recoil itself; Undo brings it all back.
*Reset* puts everything back to how the designer opens: the gun's recoil as it
is now (every part, Gun & view included), no pattern and the default settings
(Undo brings the pattern and recoil back). Orange is
always what the recoil being designed does — the gun's own until you combine —
with red lines to your targets; the *Rings* switch shows or hides the spread rings, *Spread* draws 150
simulated magazines (randomness included); wheel zooms, right / middle drag
pans. The Motion chart's chips switch its lines on and off.

The **selected shot** panel: when it fires, how much it **counts** (Free /
Soft / Normal / Strong / Lock), its **spread ring** (± left/right and ±
up/down in studs: about 19 magazines in 20 land inside) and where it really
lands and spreads. A ring belongs to its own shot only — resizing one never
changes the others; shots without a ring spread by *Randomness*. *Spread
rings* puts a ring of one size on every shot, or one that grows through the
magazine.

**Combine Recoil** — the big button at the bottom of the side panel, on every tab
(or Ctrl+Enter) — builds the final recoil: it fits the camera's pitch / yaw
layers to the pattern and spread rings, with the Camera settings and the Gun &
view parts, in a second or two. It pulses while the result is out of date
(nothing made yet, or something changed since).

**Camera tab** — how Combine Recoil builds the camera:

* **Feel**: *Game-like* (like the game's guns: fast springs may bounce a little,
  slow ones never do — no floaty swinging), *Smooth* (nothing bounces) or
  *Free* (anything, for zig-zags).
* **Layers**: Auto or 1–16 per direction.
* **Smoothness** (default 30 %): how strongly the view is kept on a calm path
  between shots and after the last one. The fit only sees where each shot
  lands, so without it springs could twitch wildly between shots and still hit
  every target. Lower it to match targets more exactly (0 % to recreate a gun's
  own twitchy springs).
* **Snap back**: how soon after the last shot the view should be back at the
  centre. Every layer gets its own **recovery spring** (the game pairs them by
  layer and switches to them when no shot has come for the *delay*); the
  recovery damping / speed set where new layers start, and the fit tunes them.
* **Punch** (a sharp kick on each shot that's gone before the next — felt, not
  seen in the pattern) and **Side shake** (random left / right per shot) are
  layers kept as they are, which the fit works around.
* **Randomness** (shots without a ring): how random each shot's kick is, as a
  share of that shot's step along the pattern; the variations add up shot after
  shot, as in game (an AK-47-like pattern at 30 % spreads about like the
  AK-47). Either way each layer's variance is solved so every shot spreads as
  asked (adding randomness-only layers where needed), so layers that cancel
  each other can't pile up randomness.

The **Camera layers** table lists every layer — damping, speed, kick,
variance, recovery damping and speed — editable, with the picture updating
live. **Lock** a layer to keep it through the next Combine Recoil; *Re-fit kicks*
keeps the springs and solves only the kicks; *Gun's camera layers* puts the
gun's own back (locked) to build on.

**Gun & view tab** — the other parts for the stance being designed:
**Rotational** (turns the gun; bullets follow it), **Translational** (moves the
gun, mostly the kick back), **Head Camera** (view shake only) and **Camera
roll**. Each axis has its layers with recovery springs and its delay;
presets (None / Light / Medium / Heavy / Snappy / Bouncy), *This gun's own*,
or copy the part from any gun. Changes show live; Combine Recoil again to land the
pattern with them.

**Use it on this gun** puts the design (camera, gun kick, view shake and all
their recovery) into the Recoil tab for that stance. **Test fire** fires a
magazine on the range with it first, in the stance being designed (*Use it*,
*Fire again* or *Back to designer*; the range's stance always comes back, and
the gun's recoil too unless you pick *Use it*). The design stays while you switch tabs or close
the designer; opening it for another gun starts a new one.

What the game can do: every layer is a spring that gets the same random kick
(mean ± variance) on every shot, and switches to its recovery spring once no
shot has come for the delay — there's no per-shot recoil table. Shots behave
differently only because the springs are at different points when each kick
lands, so per-shot control is over where each shot should land and how widely
it spreads; the fit finds springs, kicks, variances and recovery that do it.
Recreating a real gun works: the G11K2's pattern and per-shot spread, rebuilt
from scratch, land within a few hundredths of a stud.

How: every camera layer moves the shots by a fixed amount times where its
spring is at each shot, which the designer computes exactly (spring maths with
the game's recovery switch, checked against the simulator). It searches the
feel's springs and recovery springs (keeping the best few combinations at each
size, then fine-tuning), solves the kicks with the full simulator (a few
correction steps for big kicks), and solves the variances from the per-shot
spread. The gun's other parts are accounted for.

## Best setup finder

The finder has everything that affects the search in one place:

* **Goal**: closest to aim point (the default: average distance of every bullet
  from where you aim), time to kill, damage per mag, damage per second,
  headshot rate or hit rate.
* **Gun**: the finder opens on the gun that's on the range; click the gun name
  in its header to search another gun without leaving the finder. **Equip**
  puts the chosen setup (and that gun) on the range.
* **Scenario**: range, aim point, stance, sight, fire mode, recoil control,
  input (mouse & keyboard / controller), shots per mag (empty = the bare gun's
  magazine), click rate (semi / burst), enemy health, game FPS and bullet drop
  (off = you aim for drop, so it never counts as recoil) — the same settings
  the range has. It's copied from the Setup panel the first time the finder
  opens and after that keeps what you set (*Copy from range* copies it again);
  changing it never changes the range. Sight (default aimed) and recoil control
  (default 100 %) are the finder's own. All of it is remembered.
* **Slots to search**: each slot card shows what it searches and has two
  buttons. **Exclude** opens a chip list of that slot's attachments: red ones
  are left out (click to toggle, filter, include / exclude all). **Lock** opens
  the same kind of list: click one attachment (or *Empty slot*) to fix the slot
  to it, so you can search around e.g. a conversion kit without equipping it;
  the equipped one is marked. Exclusions are remembered per gun.
* **Joke attachments start out excluded**: Halbek Device, Oil Filter and
  Muffler (the versions on 235+ guns; the alternative versions on 24 / 27 guns
  are searched), Chainsaw Grip, Ballistics Tracker, the canted ACOG / Animu /
  Furro sights, the .17 Incinerator (M107 and the other .50 snipers),
  .223 Remington ammo and the
  KS-23M harpoon, plus the Heavy Buffer on the M231 only (it drops the M231
  from 1 225 to 200 rpm; on the Colt SMG 635 it's a normal 1 000 → 800 rpm
  attachment, so it stays in), and every
  admin / super-tester-only attachment on normal guns (e.g. the M107 and M249
  bipods, the G36 family's Hensoldt Dual Optic; test guns keep theirs). Click a red chip to
  put one back. **Reset all** clears every exclusion and lock so everything is
  searched; pressed again (it then reads *Restore default exclusions*), it
  brings the default list back.
  **Edit default list** (next to *Reset all*, in the finder and the export)
  opens the whole list for every slot, one chip per attachment: **click** to
  exclude it on every gun (red) or put it back; **right-click** for a list of
  the guns that can use it, to exclude it on some guns only (the chip turns
  orange and says which guns; ticking every gun that has it is the same as
  excluding it everywhere, so an attachment only one gun has just turns red).
  The export's own exclusions work the same way.
  *Restore built-in list* undoes your changes. Your list is kept on this computer and is
  used by every gun whose own exclusions you haven't changed, and by the export.
* **Search**: how many setups to list (every search is the full one, described below): a preset, *All* (every distinct setup the search
  finds; slower) or *Custom…* for your own number.
* **Tie-breakers** decide between setups that are equal on the goal (for the
  First STK goals: the same range). *Default* is the built-in order: First STK
  goals go handling then less recoil for one-shots and less recoil then
  handling when it takes more than one shot; other goals go to more damage per
  mag. *Custom* is your own: picking it opens a small drop-down list (the panel
  around it doesn't change); tick any of **less recoil** (distance from aim),
  **better handling**, **more damage / mag**, **less climb**, **less spread**
  and move them up or down. The order always shows on a line under *Default |
  Custom* — *Default* shows the built-in order for the chosen goal, *Custom*
  yours (click it to change the list). A line too long for the box ends in
  "…"; hover it for the whole list. Fewer attachments always comes last, and with a
  custom order an attachment only stays in a setup if it helps the goal or one
  of the ticked tie-breakers — e.g. *Closest to aim point* with *better
  handling* ticked adds a sprint laser or a faster optic on top of the most
  accurate setup. The same order is used by the every-gun export. Whenever
  handling breaks ties, attachments that only change handling (a red laser's
  sprint speed, a blue laser's aim speed) are searched as their own options.
  Recoil differences count down to 0.0001 studs, as in the accuracy goal.
* **Copy from range** copies range, aim point, stance, sight, fire mode,
  recoil control, input, shots per mag, click rate, health and FPS from the
  Setup panel (the export's scenario has the same button, which copies all of
  those but shots per mag).

Results come in three lists: *Lowest spread* (shown first), *Lowest climb* and
*Best overall* (your goal; shown first for the first STK goals). **Equip** puts a setup on the gun. *Every attachment on
its own* (under the list) shows how each attachment changes the
score, climb and spread compared with an empty slot. **B** opens the finder.

### How the search works

1. For each slot, every attachment is compiled and attachments with identical
   shooting stats are grouped. Anything that changes nothing about shooting
   (most sights, lights, lasers) is the same as an empty slot and is never
   simulated separately.
2. If there are at most 3 000 distinct combinations, every one is simulated.
3. Otherwise each option is scored on its own, every combination of the best
   six per slot is simulated (up to 3 000) — once for the goal and once each
   for the options with the least spread and the least climb (up to 1 500
   each) — and then the five best setups of each list are refined by swapping
   each slot for every option in turn, keeping any swap that helps, until
   nothing improves. Finally every one-slot swap around the ten leading setups
   of each list is tried, repeated until those ten stop changing. That catches
   attachments that only pay off together (for example a barrel that suits a
   conversion kit, or a muzzle that's poor on its own but great with one grip).
4. The top setups are re-run with many more mag dumps for the final ranking.
   Setups that only add attachments without improving the score are moved
   down, and ties are broken by the tie-breakers (by default damage per mag),
   then by fewer attachments.
   At least five setups are always listed.

**How close step 3 gets to trying everything.** Most guns have far more than 3 000
distinct combinations (220 of 302 live guns; the SA58 SPR has 69 120, and up to
381 480 when handling breaks ties). Simulating every one of them takes 3–130× as
long: the Saiga-12's First STK search would take about 13 minutes on 12 cores
instead of 6 seconds. So step 3 was checked against a search that does try every
combination (`cargo run --release -p recoilsim-core --example searchcli -- <gun>
<goal> 1000000000`). On 15 guns (AK12, M4A1, MK11, SA58 SPR, SCAR-H, MP7, MAC10,
M249 SAW, Type 88, Golden HK51B and AK-47 on spread or TTK; Remington 870, SPAS-12,
Saiga-12 and Intervention on First STK torso), both searches picked the same
best setup, and the same leading setups below it. The one exception is the Golden
HK51B, where every setup with Emerald Beam scores exactly 0: only the order of
those equal setups differed.

**Goal descriptions:** hover a goal in the goal list (finder or export) to see what it ranks by; hovering the closed list shows the chosen one.

**First STK range goals.** *First STK range (torso)*, *(head)* and *(limb)*
rank setups by the fewest shots to kill (STK) aiming at that part at the gun's
best range — then by how much range that shot count holds over. The result
reads e.g. *3-shot: 118.8* (an AK47 three-shots the torso out to 118.8
studs) or *2-shot: any range*. Fewer shots always win: a setup that drops the
head STK from 2 to 1 beats any amount of extra 2-shot range. Several bullets
are counted from the damage curve, the hitbox multiplier and the 2 s bullet
lifetime; a **one-shot** also needs the first shot to land. **Pellet guns**
are simulated for any number of shots: every pellet counts for the part it
really hits (aiming at the torso, pellets on the head or limbs do head or
limb damage, misses do none), each shot a fresh pattern, and the shots have
to kill at least 80 % of the time (50 % / 95 % selectable). *(limb)* aims at
the middle of the legs.

Every damage curve works: a normal fall-off kills from point blank out to a
range (*1-shot: 95.7*), a damage sweet spot only between two ranges (the
M107's torso: *1-shot: 80.0–250.0*), rising damage from a range on (the KAC
SRR, a bolo round: *1-shot: 197.3+*), and some do several (the AWS on
subsonic: *0–40.0, 130.0+*). **Shotguns** (pellet guns) are ranked by how far
it holds from point blank, so a bolo round that only kills far out doesn't
replace buckshot. **Every other gun** is ranked by the total length of range
(a 50–150 sweet spot counts 100; measured out to 2000 studs, so a band that
runs on to the end counts more the closer it starts). The M107 takes the
Precision Barrel's 100–300 (200) over adding SLAP (150–336, only 186), and the
Timberwolf the .408 (40.7–194.3) over the .308 conversion's plain 0–90. Equal
totals go to the one that reaches farthest. Equal ranges are ranked by the
**average range** — pellet spread often decides how far a shot reliably
kills, and then a barrel that stretches the damage fall-off (e.g. a
suppressor) still pays off on average — then by **handling** (the average
change in aim / unaim speed, walk speed hip and aimed, sprint speed,
sprint-to-fire speed and equip speed vs the bare gun; differences under 0.1 %
are ties), then by recoil (average distance from the aim point). For a
**setup that needs more than one shot** (single bullet or pellets) the last two swap: less
recoil first, then handling, because a several-shot kill needs the
follow-up shots to land. *vs #1*
shows the extra shots when a setup needs more, else the range difference.
For these goals *Best overall* is shown first, and the results add handling
and the **average one-shot range** aiming at the head, torso and legs (where
one shot can kill there; 2000+ = any range). The *Gun stats* tab shows the
same averages for the setup on the range.

All three goals are always in the list. The finder picks one automatically:
*First STK range (torso)* for guns that can one-shot the torso — or
*First STK range (limb)* when a single-bullet gun's limb multiplier is
higher than its torso one. Pellet guns always get the torso goal (their
pellets spread onto the limbs anyway) and only when every pellet on the
torso kills — the Origin 12 (0.7× torso: 8 × 14 = 78) can't, so it gets
spread; aimed at the torso it's a *2-shot*.
Every other gun gets spread (*Closest to aim point*). "Can
one-shot" means on its own (shotguns, most snipers, the big revolvers…) or
with what's equipped on the range (for the finder's gun) or locked in the
finder, so equipping or locking e.g. the SKS buckshot or a magnum
conversion selects it. The goal is decided before the search starts: a
conversion the search itself tries doesn't change it (with First STK as the
goal, a conversion that saves a shot simply wins). A goal you pick yourself
stays until the gun or that answer changes. The every-gun export ranks
one-shot guns the same way by default (*One-shot guns: First STK range*,
on the torso, or the limbs for single-bullet guns where they're stronger;
the part used is shown next to the range, e.g. *1-shot: 70.2 (torso)*) and
fills the First STK range column from that search.

**Export full screen:** like the finder, the Export window has a full-screen
toggle (top right, or press F).

**Search progress:** the bar shows the current step, how far through that
step it is (e.g. *Testing 243 combinations of the strongest options (120 /
243)*), and how many setups have been simulated in total. The total keeps
growing past a step's count, because the search has several steps: each
attachment on its own, the combination pools (one per list), refining one
slot at a time, checking every swap around the best setups, removing
attachments that do nothing, and the final re-run of the top setups with
more mag dumps.

**Same number of shots for every setup:** the finder fires the bare gun's
magazine with every setup (for every goal except damage per mag / DPS, where
the magazine size really matters). A smaller magazine can't look like less
recoil just because its pattern stops sooner: the M107's 5-round magazine
scores the same as the stock 10 and is dropped as doing nothing. The
per-magazine numbers in the results (kills / mag, damage / mag, TTK, shots to
kill) still use each setup's real magazine, so they stay true to the gun.

**Bullet drop is held over:** the finder assumes you aim for bullet drop at
the chosen range, so drop never counts as recoil. Slower ammo (e.g. hollow
point) can't look like it reduces climb just because its bullets drop more,
while bullet speed still counts where it really matters: travel time, and so
time to kill.

**Three rankings:** each list gets its own search refinement
and its own final re-run, so the best low-spread setup isn't just the best
combined setup re-sorted.

**Climb vs spread:** every attachment in the per-slot table shows its effect
split into *climb* (how far the recoil drags the average pattern from the aim
point before any recoil control: how much you have to pull against, which a
player can learn) and *spread* (random kick around that pattern, which no one
can learn). Climb is measured before recoil control on purpose: after a
perfect pull it would be about zero for every gun and only rank sampling noise. Some attachments trade one
for the other: e.g. Remove Stock makes the gun dip harder on every shot, which
cancels part of the camera climb but adds random kick. At 0 % recoil control
that nets out as "less recoil"; at 100 % it's worse than Full Stock. Set
*Recoil control* to how well you (or your players) control recoil.

The *Stop* button cancels the search and stops its workers at once.

Search stages use 200 mag dumps per setup with the same random numbers for
every setup; finalists get 3 000. Because every setup in a stage fires the
exact same random mag dumps, two setups only score differently if their stats
really differ, so small recoil changes are ranked correctly. Differences
smaller than the last digit shown (0.0001 studs, 0.01 ms) count as ties: some
attachments change things that only touch a single frame of a magazine (e.g. a
laser that speeds up recovery after 0.1 s on a gun firing every 0.067–0.083 s)
and must never rank above an empty slot.

Before the final ranking every listed setup is stripped of passenger
attachments: anything whose removal doesn't make the setup worse by at least
that resolution is taken off, so a result never lists e.g. a ballistics
tracker or a laser that does nothing next to the attachments that matter.

The results table shows each
setup's difference to #1 measured on those shared mag dumps, with the noise of
that difference (grey = within noise). The simulations run in background web workers
(see *The hosted version* for how many), so the range stays responsive. On test
guns the finder's pick matched (within noise) a brute-force search over every
distinct combination.

An attachment can be real and still never show up: for example the DCL 120
cuts the AK-47's *rotational* recoil impulse by 5 %, but the gun-rotation
spring is fast and settles within a few frames, so its effect on where bullets
land is about 0.005 studs at 50 studs (inside the noise), while the camera
climb, which is what moves the pattern, is untouched.

**Closest to aim point** measures, for every bullet, the distance from the
aim point on the target plane (bullets that fly off count as 25 studs), and
averages it. Unlike "% on target", it still separates setups when every
bullet lands on the body, so tight, centred patterns win.

Every search, in the finder and in the every-gun export, uses up to 3 000 combinations,
200 mags per setup and 3 000 for the finalists (the smaller "standard" and "quick" depths were
removed once the Rust engine made the full search fast).

## Export (Google Sheets / Excel / CSV)

**Export** in the top bar builds a table, shows a preview, and then:

* **Copy for Google Sheets** puts it on the clipboard as tab-separated text:
  click cell A1 in a sheet and paste (Ctrl+V). Percentages paste as numbers.
* **Excel (.xlsx)** downloads a real workbook (bold frozen header, filters,
  number formats). Google Sheets opens it with *File → Import → Upload*.
* **CSV** downloads the table as comma-separated text.
* **Click a column header** in the preview to sort by it (again to reverse, a
  third time to undo); copying and saving keep the order you see.
* Guns are listed in **unlock-rank order** within their class (like the game's
  menu) with an *Unlock rank* column next to the gun's name; attachments
  everywhere are listed in **kills-to-unlock** order, with the kills shown.

What you can export:

| Table | Options |
|---|---|
| **Best setups · your guns** | A toggle list of guns (all by default; click a class to toggle all of it, *Pick guns* to choose single guns, or search), goal (the finder's goals plus **First STK range (auto: limb or torso)**: every setup is scored aiming at the limbs and at the torso and keeps the better of the two (fewer shots, then more range), so RIP slugs count on the limbs and .50 BMG slugs on the torso of the same gun; the goal column names the part, e.g. *2-shot: 50.5 (limb)*), which lists (lowest spread / lowest climb / best overall; only *best overall* by default, and fewer lists search faster), slot cards with the same **Exclude** / **Lock** buttons as the finder (a lock applies to every gun that can use that attachment; exclusions start from the same default joke list, with gun-specific entries such as the M231's Heavy Buffer; *Reset all* works the same way), setups per gun (a preset, *All* or your own number), tie-breakers (shared with the finder), and the scenario (including game FPS, input and bullet drop) (range, aim point, stance, sight, fire-mode preference, recoil control, enemy health). Runs the finder on each gun in the background; the preview fills in as guns finish, it shows the time left, *Stop* keeps what's done, and everything done so far can be exported at any time. Columns: class, unlock rank, gun, list (only when you export several lists), # (only with several setups per gun), the five slots, spread, climb, the goal value, **First STK range (limb / torso / head)** (one column each, the finder's First STK logic: the fewest shots to kill that part and the range it holds over, e.g. *2-shot: 87.9*), **handling vs the bare gun** (every gun), the **average one-shot range** aiming at the limbs / torso / head (only for setups that fire pellets — shotguns or a buckshot conversion), average distance from the aim point, TTK, **On target (n st)** (n = the scenario range), headshot rate, kills per mag, and the fire mode actually used. Anything a row doesn't have reads **N/A** (an empty attachment slot stays blank). |
| **Best setups · one gun** | The latest finder results for the range's gun (or, if it has none, the last gun you searched): which lists (best overall by default), how many setups, and an optional second sheet (Excel) with every attachment's effect on its own. |
| **Gun stats · every gun** | Classes, your own list of ranges, enemy health, and column groups: basics, fire rates, damage & multipliers, damage at each range, shots to kill (head / torso / limb) at each range, bullet speed & penetration, handling. Instant. Optionally adds **simulated accuracy** for every gun (hit rate, headshots, distance from aim, climb, spread, TTK, kills and damage per mag) for a scenario (including FPS and bullet drop) and number of mags you choose. |
| **Damage by range** | For the current setup, either the **shots-to-kill breakpoints** (default: one row per body part and range band where shots to kill stays the same, with the damage at each end; the last band's *To* reads *inf*) or damage and shots to kill every *n* studs, up to a range you choose. |
| **Simulation results** | The current result and every saved pattern side by side. |
| **Imported sheet** | *Import sheet…* opens a CSV / TSV or Excel file exported from here (or any sheet with a header row) to sort, copy or save it again. |

A search in the finder and an every-gun export can run at the same time; they
share the background workers.

## Updating the game data

RecoilSim keeps two versions of the game's guns and attachments:

* **Live game** in `data/game_data.json.gz` + `data/models.json.gz`, refreshed
  with **UpdateProd.bat** from the live game's place;
* **Test place** in `data/test/`, refreshed with **UpdateTest.bat** from the
  test place (the production content with the place's `TestContent` laid over
  it: reworked guns and attachments replace the live ones, test-only guns and
  attachments are added).

Pick which one the range uses with the **Live / Test** switch next to the gun.
Switching reloads the page and keeps your setup (finder / export results are
left out, since they belong to the other version). The choice is remembered in
`data/source.json`. Hover the switch to see when each one's data is from.

**Diff** (or **D**), right of the switch, writes the changelog from the live game
to the test place in the layout the community uses, ready to copy or save:
guns by class, their own attachments under them, attachments several guns share
at the end. It compares what the guns come out to, so a conversion is listed with
its resulting numbers, and only for what the conversion itself changes. How much
recoil changed comes from simulated sprays (climb: how far the average pattern
drifts; spread: the random part); *Recoil numbers* adds every raw value. It knows
what's in the data only: code, maps and sounds aren't compared.

**Diff diff** compares an older changelog (pasted, or a .txt; one from here or one
written by hand in the same layout) with the current one: what the test place changed
since then. Numbers go old test place -> new; changes that were taken out again say
"back to live".

To refresh either one:

1. Open the place in Roblox Studio (Edit mode is fine): the live game's place
   for UpdateProd.bat, the test place for UpdateTest.bat.
2. Double-click **UpdateProd.bat** or **UpdateTest.bat**. It copies the exporter
   script to your clipboard and waits.
3. In Studio: **View → Command Bar**, click it, press **Ctrl+V** and **Enter**.
4. The .bat window says *Done* when the data is saved. A running RecoilSim
   loads it by itself the next time the page loads (refresh the tab).

RecoilSim doesn't need to be running for this. The exporter only reads the
place; it switches `HttpService.HttpEnabled` on just long enough to send the
data to `127.0.0.1` and then sets it back. If the clipboard doesn't work, the
filled-in script is also saved as `tools/_export_prod.lua` /
`tools/_export_test.lua`.

The game's place files no longer contain its client modules, so the exporter
rebuilds the attachment-set logic itself (`SetFunctions`: sets merged in
`attachmentSetOrder`, each set's and gun's `modify` / `modifyall` /
`modifyallexcept` / `modifylist` operations, `"remove"`, the `_named` lists of
`AttachmentDataSets`). Checked against an earlier export made with the game's own
modules: every attachment list matches; 298 of 299 guns' stats are identical (the
other is a bullet colour), and 8 attachment entries carry a repeated setter that
doesn't change any result.

Run one Update window at a time (each replaces what's on the clipboard), and check
the date on the Live / Test switch (hover it) afterwards. An export from the wrong place is refused.

## Kill ranges

**Kill ranges** in the top bar (or **K**) opens `kill.html` in a window (**F** for full screen): how far any mix of head,
torso and limb hits still kills, for every gun and setup. You choose the columns (1 to
5-shot presets or your own), live game or test place data, enemy health, sight, how
spread counts, the short list and each of its rules, what's included, and the filters.
The address bar holds all of it, so *Copy link* shares exactly that table, and **Try**
opens a row on the range. Single bullets are exact (from the damage curve); pellets are
simulated and can be up to about 10 % off for setups with few projectiles.
The engine works the tables out in the browser the first time the page opens after an
update (about 5 seconds per data set; the local app keeps them next to the data, the site
has them ready-made).

## The hosted version

The bottom of its ? help shows how many people are on it and the total visits
(`web/hosted/visitors.js`, hosted build only). The site has no server, so these come
from free public services: a counter (abacus.jasoncameron.dev, one hit per browser
session) and a public MQTT broker (broker.emqx.io, where open pages announce a random
ID). Nothing else is sent. They can be wrong or missing if a service is down, and
anyone could fake them.

`python tools/publish_site.py` builds `dist/` and publishes it to the `gh-pages` branch
of PFRecoilSim (nothing else is touched). There is no server: the Rust engine runs in the
visitor's browser as WebAssembly (`web/engine/`, nothing loaded from other sites), so
nothing they do leaves their computer. The local app is the same page on the same
engine. Live / test data is each visitor's own choice (`?data=test` links to
the test place). Searches score setups in helper workers side by side: as many as the
computer has cores but 2 and GB of memory but 1, at most 6 (each engine takes about
240 MB; they start with the first search and close after 90 s idle). `?workers=N` sets
how many, `?workers=0` none. This holds for the local app too.

## Folder layout

```
RecoilSim/
  RecoilSim.bat            double-click launcher (Windows)
  UpdateProd.bat           refresh the live game's data from Studio
  UpdateTest.bat           refresh the test place's data from Studio
  run.py                   launcher (any OS)
  requirements.txt         numpy, for the developer tools only (golden.py, tests)
  README.md, CHANGELOG.md  this guide; what changed, newest first
  Cargo.toml, Cargo.lock   the Rust workspace (rustfmt.toml: its formatting)
  crates/
    recoilsim-core/        the engine: everything the page asks, in Rust. Each file says
                           which Python module it ports (docs/RUST_PLAN.md has the plan)
      src/
        lib.rs             the list of modules
        api.rs             every request the page sends the engine (webapi.py)
        value.rs           Lua-style tables (lua.py)
        modifiers.rs       the attachment stat-modifier pipeline (modifiers.py)
        gamedata.rs        loads data, compiles gun + attachments (gamedata.py)
        models.rs          gun + attachment models, where bullets leave the gun (models.py)
        recoil.rs          a compiled recoil table, read like simulate.py reads it
        springs.rs         the game's damped springs in closed form (springs.py)
        plan.rs            when each shot fires, frame by frame (simulate.py)
        simulate.rs        firing, recoil, spread, ballistics, hitboxes (simulate.py)
        analysis.rs        stats, kill times, heatmaps from the raw shots (analysis.py)
        evaluate.rs        scores one setup for the search (optimizer.py)
        search.rs          the best-setup search (optimizer.py)
        batch.rs           every-gun tables and export jobs (export.py)
        sheets.rs          .csv / .xlsx out, and a sheet read back in (export.py)
        killprofiles.rs    what the Kill ranges page needs per setup (killprofiles.py)
        diff.rs            the changelog between two data sets (diff.py)
        edit.rs            the Gun stats and Recoil tabs' edits (statdefs.py,
                           stat_edit.py, recoil_edit.py)
        statlua.rs         the game's gun stats text format (stat_lua.py)
        recoil_fit.rs      the recoil designer's fitting (recoil_fit.py)
        rng.rs             numpy's random numbers, bit for bit (PCG64 + SeedSequence)
        np.rs              numpy's sums, rounded the way numpy rounds them
        pyround.rs         Python's round(x, n), exactly
      tests/               golden_sim.rs: every gun against the Python engine's results;
                           numpy_rng.rs: the random numbers against numpy's own
      examples/            bench.rs times the engine; searchcli.rs runs a search natively
                           on every core; tierlist.rs scores every gun for docs/tierlist/
    recoilsim-wasm/        the engine for the browser (WebAssembly)
      src/lib.rs           what the page and its workers call
      check_node.js        holds the built engine to the golden files, in Node
      answer_node.js       writes the site's ready-made answers
    golden/                what the Python engine answers, for the Rust tests to match
                           (not in git: `python tools/golden.py sim` writes it)
  recoilsim/               the Python engine: the reference the Rust one is checked
                           against (tools/golden.py, tests/). The app runs only server.py
    lua.py                 Lua-table helpers (1-based arrays, mixed tables)
    modifiers.py           port of the attachment stat-modifier pipeline
    gamedata.py            loads data, compiles gun + attachments, recoil edits
    recoil_edit.py         editable recoil tables and the game's recoil text format
    statdefs.py            what every gun stat is called and which way is better
    stat_edit.py           edited gun stats: checking them, putting them in
    stat_lua.py            the game's gun stats text format (export / import), blank stats
    diff.py                the changelog between two data sets
    version.py             which RecoilSim this is (bottom of the ? help)
    recoil_fit.py          the recoil designer's fitting (pattern + spread -> recoil)
    springs.py             analytic spring maths (vectorised)
    simulate.py            firing pipeline, ballistics, hitboxes, damage
    analysis.py            stats, kill times, recoil-control path, heatmaps
    optimizer.py           best-setup search
    export.py              tables for Sheets / Excel / CSV and the every-gun export jobs
    killprofiles.py        what the Kill ranges page needs to know about every setup
    models.py              assembles gun + attachment models like the game
    webapi.py              the Python engine's JSON API (golden files, tests)
    server.py              the local app's web server: serves the page, switches live /
                           test data, keeps the kill tables and changelog (stdlib only)
  web/                     the range UI (no internet needed)
    index.html, style.css  layout and look
    renderer.js            WebGL renderer for the range and gun models
    core.js                shared state, helpers, storage, popovers
    range.js               the 3D range, firing replay, hold-to-fire, read-out
    panels.js              Setup and Analysis panels (pattern, results, gun stats)
    recoil.js              the Recoil tab (view / edit / export / import recoil)
    designer.js            the recoil designer
    gunstats.js            the Gun stats tab's editable list of every stat
    diff.js                the Diff window: shows the engine's changelog (live -> test)
                           and compares it with an older one pasted in (Diff diff)
    session.js             exporting / importing a session (Settings)
    finder.js              best setup finder
    export.js              export dialog
    main.js                start-up and wiring
    killrange.js, kill.*   the Kill ranges window; kill-worker.js filters its tables
    engine/                the built Rust engine (tools/build_wasm.py writes it)
    hosted/                the engine in workers (engine-worker.js), the page's requests
                           to it and the site's ready-made answers (hosted.js), the
                           site's visitor count (visitors.js)
  data/game_data.json.gz   exported guns and attachments (live game)
  data/models.json.gz      exported gun, attachment and sight models (live game)
  data/test/               the same two files for the test place
  data/source.json         which version the range uses (the Live / Test switch)
  tools/
    update.py              what the Update .bat files run: fills in the exporter,
                           waits for Studio and writes the data files
    StudioExporter.lua     the exporter pasted into Studio's Command Bar
    CheckSave.lua          checks a saved copy of the test place has usable gun data
    compact_export.py      shrinks a raw export into the two data files
    golden.py              writes crates/golden/ from the Python engine
    build_wasm.py          builds the engine, checks it in Node, copies it to web/engine
    build_site.py          builds the site (dist/); publish_site.py publishes it
  tests/                   test_sim.py: the Python engine against reference results from
                           Studio (fixtures/)
  docs/                    RUST_PLAN.md: the Rust rewrite, what each part ports and how
                           fast it is; rust-prototype/: the first speed tests
    tierlist/              the tier list: every gun at its best setup, scored on kills per
                           life (index.html; setups.csv; README.md says how to run it again)
```
