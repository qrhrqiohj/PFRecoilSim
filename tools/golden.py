"""Golden test data for the Rust engine (crates/): what the Python engine, the reference,
gives for the same inputs. The Rust tests compare against these files.

    python tools/golden.py rng     numpy's random numbers  -> crates/recoilsim-core/tests/data/numpy_rng.json
    python tools/golden.py sim     setups through the engine -> crates/golden/  (not in git: depends on the data)
    python tools/golden.py         both

numpy's algorithms never change for a seed (they're part of its stability promise), so the
random numbers are kept in git. The simulation cases depend on the game data and the engine,
so they're made fresh: run this again after updating data or changing recoilsim/.
"""
from __future__ import annotations

import gzip
import json
import struct
import sys
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
RNG_OUT = ROOT / "crates" / "recoilsim-core" / "tests" / "data" / "numpy_rng.json"
SIM_OUT = ROOT / "crates" / "golden"

# seeds: one 32-bit word, two words, three words; 7919 is the camera-head stream's offset
SEEDS = [0, 1, 2, 5, 99, 7919, 7920, 123456789, 2**32 - 1, 2**32 + 3, 2**64 + 12345, 2**70 + 99]


def bits(x: float) -> str:
    """A double's exact bit pattern, as a decimal string (JSON numbers can't hold every u64)."""
    return str(struct.unpack("<Q", struct.pack("<d", float(x)))[0])


def rng_cases():
    out = []
    for seed in SEEDS:
        c = {"seed": str(seed)}
        c["raw"] = [str(int(v)) for v in np.random.default_rng(seed).bit_generator.random_raw(8)]
        c["random"] = [bits(v) for v in np.random.default_rng(seed).random(8)]
        c["integers_100000"] = [int(v) for v in np.random.default_rng(seed).integers(0, 100000, size=9)]
        c["integers_3000"] = [int(v) for v in np.random.default_rng(seed).integers(0, 3000, size=9)]
        # 32-bit draws come in halves of one 64-bit output: a double in between must not
        # use up the waiting half; a range of one value draws nothing
        r = np.random.default_rng(seed)
        mixed = [["int", int(v)] for v in r.integers(0, 100000, size=3)]
        mixed += [["double", bits(v)] for v in r.random(2)]
        mixed += [["int1", int(v)] for v in r.integers(0, 1, size=2)]
        mixed += [["int", int(v)] for v in r.integers(0, 100000, size=2)]
        mixed += [["double", bits(v)] for v in r.random(1)]
        c["mixed"] = mixed
        out.append(c)
    return out


def write_rng():
    RNG_OUT.parent.mkdir(parents=True, exist_ok=True)
    data = {"numpy": np.__version__, "cases": rng_cases()}
    RNG_OUT.write_text(json.dumps(data, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {RNG_OUT.relative_to(ROOT)} ({len(data['cases'])} seeds)")


# ----------------------------------------------------------------------------- simulation cases
def _plain(v):
    """Compiled stats / recoil / anims as plain JSON (numpy values and tuples included)."""
    if isinstance(v, dict):
        return {str(k): _plain(x) for k, x in v.items()}
    if isinstance(v, (list, tuple)):
        return [_plain(x) for x in v]
    if isinstance(v, np.ndarray):
        return _plain(v.tolist())
    if isinstance(v, (np.floating, np.integer, np.bool_)):
        return v.item()
    if isinstance(v, float) and not np.isfinite(v):
        return None if np.isnan(v) else ("inf" if v > 0 else "-inf")
    return v


def _floats(a):
    """An array of doubles, exactly: shape + bit patterns (nan / inf included)."""
    a = np.ascontiguousarray(np.asarray(a, dtype=np.float64))
    return {"shape": list(a.shape), "bits": [str(b) for b in a.view(np.uint64).ravel().tolist()]}


def sim_cases(gd):
    """Every gun bare (aimed, 50 studs) plus variations that take other paths through the engine."""
    from recoilsim.simulate import SimSettings
    cases = []
    for w in gd.weapon_names():
        cases.append({"id": f"bare/{w}", "weapon": w, "attachments": {}, "settings": {}})
    more = [
        ("hip/AK12", "AK12", {}, {"aiming": False}),
        ("crouch-controller/AK12", "AK12", {}, {"stance": "crouch", "controller": True}),
        ("drop/INTERVENTION", "INTERVENTION", {}, {"gravity": True, "distance": 300}),
        ("atts/AK12", "AK12", {"Barrel": "Compensator", "Underbarrel": "Vertical Grip"}, {}),
        ("burst/M16A3", "M16A3", {}, {"firemode_index": 1}),
        ("shotgun-hip/REMINGTON 870", "REMINGTON 870", {}, {"aiming": False, "distance": 10}),
        ("track/AK12", "AK12", {}, {"record_track": True, "runs": 1}),
    ]
    for cid, w, atts, st in more:
        if w in gd._raw_weapons:
            cases.append({"id": cid, "weapon": w, "attachments": atts, "settings": st})
    for c in cases:
        c["settings"] = {"distance": 50.0, "aiming": True, "runs": 3, "seed": 1234, "gravity": False, **c["settings"]}
    return cases, SimSettings


def run_case(gd, case, SimSettings):
    from recoilsim.simulate import plan_shots, simulate
    cfg = gd.compile(case["weapon"], case["attachments"])
    st = SimSettings(**case["settings"])
    plan = plan_shots(cfg, st)
    res = simulate(cfg, st)
    return {
        **case,
        "compiled": {"stats": _plain(cfg.stats), "recoil": _plain(cfg.recoil), "anims": _plain(cfg.anims),
                     "pose": _plain(cfg.pose)},
        "plan": {"fire_times": _plain(plan.fire_times), "sample_times": _plain(plan.sample_times),
                 "impulse_times": _plain(plan.impulse_times), "firerates": _plain(plan.firerates), "label": plan.label},
        "result": {"impacts": _floats(res.impacts), "parts": res.parts.tolist(), "damage": _floats(res.damage),
                   "travel_time": _floats(res.travel_time), "track": _plain(res.track),
                   "target_cy": res.target_cy},
    }


def compile_cases(gd):
    """Every gun with every single attachment: the stats that differ from the bare gun."""
    from recoilsim.gamedata import SLOTS
    out = []
    for w in gd.weapon_names():
        bare = _plain(gd.compile(w, {}).stats)
        for slot in SLOTS:
            for a in (gd.weapon_entry(w)["attachments"].get(slot) or {}):
                try:
                    st = _plain(gd.compile(w, {slot: a}).stats)
                except Exception as e:  # noqa: BLE001
                    out.append({"weapon": w, "slot": slot, "att": a, "error": str(e)})
                    continue
                diff = {k: v for k, v in st.items() if bare.get(k) != v}
                gone = [k for k in bare if k not in st]
                out.append({"weapon": w, "slot": slot, "att": a, "diff": diff, "gone": gone})
    return out


# (weapon, attachments, settings, metric, runs, seed, want_summary): every goal, recoil
# control, pellets, hip fire, a forced magazine, the First STK goals and their bootstrap
EVAL_CASES = [
    ("AK12", {}, {}, "accuracy", 200, 11, False),
    ("AK12", {"Barrel": "Compensator"}, {"compensation": 60}, "accuracy", 200, 11, True),
    ("AK12", {}, {"aiming": False, "distance": 30}, "ttk", 150, 12, True),
    ("M4A1", {}, {"health": 100}, "damage", 120, 13, True),
    ("M4A1", {}, {}, "dps", 120, 13, False),
    ("M4A1", {}, {"aim_point": "head"}, "headshots", 120, 14, True),
    ("MP5K", {}, {"distance": 80, "drop": True}, "hits", 120, 15, False),
    ("REMINGTON 870", {}, {"distance": 10}, "stk_torso", 300, 16, True),
    ("REMINGTON 870", {}, {}, "stk_auto", 300, 16, False),
    ("INTERVENTION", {}, {}, "stk_torso", 300, 17, True),
    ("INTERVENTION", {}, {}, "stk_head", 300, 17, False),
    ("AK12", {}, {}, "stk_head", 200, 18, True),
    ("M16A3", {}, {"firemode_index": 1}, "accuracy", 150, 19, True),
    ("AK47", {"Ammo": "Armor Piercing"}, {"shots": 10}, "ttk", 150, 20, True),
]


# whole searches (OptimizeJob), the finder's way: its default exclusions and settings. Most are
# smaller than the site's (every search there is the full size) so these files are quick to make;
# the search's logic is the same at any size
QUICK = {"exhaustive_max": 300, "max_combos": 300, "runs_search": 80, "runs_final": 500,
         "keep_per_slot": 3, "refine_starts": 2, "expand_top": 0}
STANDARD = {"exhaustive_max": 1200, "max_combos": 1200, "runs_search": 150, "runs_final": 1500,
            "keep_per_slot": 5, "refine_starts": 3, "expand_top": 5}
FULL = {}
SEARCH_CASES = [
    ("AK12", "accuracy", "quick", {}),
    ("REMINGTON 870", "stk_torso", "quick", {}),
    ("M4A1", "ttk", "quick", {"tiebreak": ["recoil", "handling"], "locked": {"Optics": ""}}),
    ("INTERVENTION", "stk_head", "quick", {}),
    ("MP5K", "damage", "quick", {"lists": ["combined"], "settings": {"distance": 30, "health": 100, "aiming": False}}),
    ("SL-8", "accuracy", "quick", {}),
    ("KS-23M", "stk_limb", "quick", {"skip_restricted": True}),
    ("GSH-18", "hits", "quick", {"skip_restricted": False, "locked": {"Barrel": "Compensator"}}),
    ("AK12", "accuracy", "standard", {}),
    ("AK12", "accuracy", "full", {}),
]
SIZES = {"quick": QUICK, "standard": STANDARD, "full": FULL}


def search_cases(gd):
    from recoilsim.optimizer import OptimizeJob, default_excludes_for
    from recoilsim.webapi import _clean
    out = []
    cases = list(SEARCH_CASES)
    if "AK12" in gd._raw_weapons:  # an edited gun: every setup is scored with the edits
        rec, stats = _edits(gd)
        cases.append(("AK12", "accuracy", "quick", {"settings": {"distance": 50, "health": 100, "aiming": True,
                                                                  "recoil_overrides": {"AK12": rec}, "stat_overrides": {"AK12": stats}}}))
    for w, metric, depth, extra in cases:
        if w not in gd._raw_weapons:
            continue
        req = {"weapon": w, "metric": metric, "settings": {"distance": 50, "health": 100, "aiming": True}, "locked": {},
               "exclude": default_excludes_for(gd, w), "top_n": 10, **SIZES[depth], **extra}
        if "Barrel" in req["locked"] and req["locked"]["Barrel"] not in (gd.weapon_entry(w)["attachments"].get("Barrel") or {}):
            req["locked"] = {}
        job = OptimizeJob(gd, req)
        job._run()
        st = job.status()
        out.append({"request": req, "error": st["error"], "evaluated": st["evaluated"], "result": _plain(_clean(st["result"]))})
        print(f"  search {w} {metric} {depth}: {st['evaluated']} setups, {st['elapsed']} s", flush=True)
    return out


def group_cases(gd):
    """Every gun's attachments grouped by identical shooting (optimizer.slot_groups_for)."""
    from recoilsim.gamedata import SLOTS
    from recoilsim.optimizer import HANDLING_KEYS, slot_groups_for
    out = []
    for w in gd.weapon_names():
        for handling in (False, True):
            g = slot_groups_for(gd, w, {}, SLOTS, None, HANDLING_KEYS if handling else ())
            out.append({"weapon": w, "handling": handling,
                        "groups": {s: [{"rep": x["rep"], "members": x["members"], "no_effect": x["no_effect"]} for x in g[s]] for s in SLOTS}})
    return out


def _edits(gd):
    """An edited AK12 (Recoil and Gun stats tabs): every kick layer 30 % stronger, faster and bigger."""
    import copy
    rec = copy.deepcopy(gd.base_recoil("AK12"))
    for g in rec.values():
        for ax in g.values():
            if isinstance(ax, list):
                for row in ax:
                    row[2:] = [x * 1.3 for x in row[2:]]
    return rec, {"firerate": 750, "magsize": 40, "hipfirespread": 0.05}


def edit_cases(gd):
    """Evaluations on guns edited in the Recoil and Gun stats tabs."""
    if "AK12" not in gd._raw_weapons:
        return []
    rec, stats = _edits(gd)
    return [
        ("AK12", {}, {"recoil_overrides": {"AK12": rec}}, "accuracy", 150, 21, True),
        ("AK12", {"Barrel": "Compensator"}, {"stat_overrides": {"AK12": stats}}, "ttk", 150, 22, True),
        ("AK12", {}, {"recoil_overrides": {"AK12": rec}, "stat_overrides": {"AK12": stats}, "aiming": False}, "accuracy", 150, 23, False),
    ]


def eval_cases(gd):
    from recoilsim.optimizer import evaluate
    out = []
    for w, atts, settings, metric, runs, seed, ws in EVAL_CASES + edit_cases(gd):
        if w not in gd._raw_weapons:
            continue
        atts = {s: a for s, a in atts.items() if a in (gd.weapon_entry(w)["attachments"].get(s) or {})}
        score, se, third, summ, per_run, parts = evaluate(gd, w, atts, settings, metric, runs, seed, ws)
        k = None
        if per_run is not None and getattr(per_run, "dtype", None) == bool:
            k, per_run = per_run, None
        edits = gd.edits_json()
        gd.set_edits({})
        out.append({"weapon": w, "attachments": atts, "settings": settings, "metric": metric, "runs": runs,
                    "seed": seed, "want_summary": ws, "edits": edits,
                    "result": {"score": score, "stderr": se, "third": third, "summary": _plain(summ),
                               "per_run": _plain(per_run),
                               "K": None if k is None else {"shape": list(k.shape), "ones": int(k.sum()),
                                                            "rows": [int(x) for x in k.sum(axis=1)]},
                               "parts": _plain(parts)}})
    return out


# the page's own requests (webapi), through the Python engine
API_CASES = [
    ("/api/stats", {"weapon": "AK12", "attachments": {}, "distance": 50, "health": 100, "aiming": True}),
    ("/api/stats", {"weapon": "REMINGTON 870", "attachments": {}, "distance": 20, "health": 100, "aiming": False}),
    ("/api/stats", {"weapon": "INTERVENTION", "attachments": {}, "distance": 120, "health": 100, "aiming": True}),
    ("/api/simulate", {"weapon": "AK12", "attachments": {}, "runs": 300, "return_runs": 1,
                       "settings": {"distance": 50, "seed": 5, "aiming": True}}),
    ("/api/simulate", {"weapon": "AK12", "attachments": {"Barrel": "Compensator"}, "runs": 200, "return_runs": 2,
                       "settings": {"distance": 60, "seed": 6, "aiming": False, "compensation": 50}}),
    ("/api/simulate", {"weapon": "M4A1", "attachments": {}, "runs": 1, "track": True,
                       "settings": {"distance": 50, "seed": 7, "compensation": 40}}),
    ("/api/simulate", {"weapon": "REMINGTON 870", "attachments": {}, "runs": 100,
                       "settings": {"distance": 15, "seed": 8}}),
    ("/api/simulate", {"weapon": "M16A3", "attachments": {}, "runs": 1, "track": True,
                       "settings": {"distance": 50, "seed": 9, "trigger_holds": [[0, 0.3], [0.5, None]], "track_end": 2}}),
    ("/api/oneshot_info", {"weapon": "REMINGTON 870", "attachments": {}}),
    # the finder's option groups (handling counts), with and without locked slots
    ("/api/attachment_groups", {"weapon": "AK12"}),
    ("/api/attachment_groups", {"weapon": "AK12", "locked": {"Barrel": "Compensator", "Optics": ""}}),
    ("/api/attachment_groups", {"weapon": "REMINGTON 870", "locked": {"Other": None}}),
    ("/api/attachment_groups", {"weapon": "MP5K", "locked": {"Underbarrel": "Vertical Grip", "Ammo": ""}}),
    ("/api/attachment_groups", {"weapon": "NTW-20", "locked": {}}),
]


def model_cases(gd):
    """/api/model for every gun: bare, and every slot filled two different ways (options picked
    round-robin, so every kind of attachment model comes up across the guns)."""
    from recoilsim.gamedata import SLOTS
    out = []
    for i, w in enumerate(gd.weapon_names()):
        opts = gd.attachment_options(w)
        out.append(("/api/model", {"weapon": w, "attachments": {}}))
        for k in (0, 1):
            atts = {s: opts[s][(i * 7 + k * 3 + j) % len(opts[s])]["name"] for j, s in enumerate(SLOTS) if opts[s]}
            out.append(("/api/model", {"weapon": w, "attachments": atts}))
    return out


def api_cases(app):
    from recoilsim import webapi
    out = []
    # and every gun's info (/api/weapon: name, fire modes, attachments, conflicts, one-shot damage...)
    # and its 3D model (/api/model) bare and with two full sets of attachments
    for path, body in API_CASES + [("/api/weapon", {"name": w}) for w in app.gd.weapon_names()] + model_cases(app.gd):
        if (body.get("weapon") or body.get("name")) not in app.gd._raw_weapons:
            continue
        code, payload = webapi.handle(app, "POST", path, {}, json.dumps(body).encode())[:2]
        out.append({"path": path, "body": body, "code": code, "result": payload})
    return out


STAT_TEXT = """-- a stats export someone changed by hand
gunData.magsize = 45
gunData.firerate = {600, 900}
gunData.firemodes = {"BINARY", 2, true}
gunData.mainoffset = CFrame.new(0.5, -1, -1.2) * CFrame.Angles(math.rad(5), 0, 0)
gunData.aimoffset = cf(0.1, 0.2, 0.3, 1, 0, 0, 0, 1, 0, 0, 0, 1) + v3(1, 1, 1)
gunData.foo = v3(1, 2)
gunData["bar"] = {a = 1; [2] = "x", [3.7] = true}
gunData.multhead = 1/0
gunData.walkspeed = 0x10
gunData.spread = .5e1
--[[ a block
comment ]]
gunData.name = "x"
gunData.damageGraph = {{damage = 40, distance = 0}, {distance = 100, damage = 30}}
gunData.zoom = -math.huge
gunData.aimspeed = foo
gunData.hipfirespread = (0.1 + 0.2) * 2
gunData.sparerounds = 1e999
gunData.crosssize = 'single'
gunData.color = Color3.fromRGB(255, 128, 0)
gunData.str = [[long
string]]
gunData.esc = "a\\"b\\n"
gunData.list = {1, 2.5, "three", false}
gunData.nested = {inner = {deep = {1, 2}}, [1] = 5}
gunData.empty = {}
gunData.neg = -(-3)
gunData.recoil = {}
gunData.multtorso = 2 - 0.5 * 2
gunData.firecap = 1e3
"""

PARSE_TEXTS = [
    ("empty", ""),
    ("recoil only", "gunData.recoil = {camera = {}}"),
    ("nothing", "local x = 5\nprint(x)"),
    ("mixed", STAT_TEXT),
    ("unterminated", 'gunData.magsize = 30\ngunData.description = "oops\ngunData.firerate = 700'),
    ("bad table", "gunData.firemodes = {true 3}\ngunData.magsize = 31"),
    ("dup", "gunData.magsize = 10\ngunData.magsize = 20\ngunData.magsize = ("),
    ("limits", "gunData.firerate = 0\ngunData.magsize = 30.6\ngunData.pelletcount = 200\ngunData.multlimb = 1"),
]


def editor_cases(gd):
    """The Recoil and Gun stats tabs for every gun (their text forms both ways, the blank gun),
    and the page's requests on edited guns. Every case carries its edits: webapi keeps the last
    request's edits otherwise."""
    from recoilsim.recoil_edit import sanitize, to_lua
    from recoilsim.stat_lua import to_lua as stat_to_lua
    out = []
    add = lambda path, body, note="", settings=None: out.append((path, {**body, "settings": settings or {}}, note))
    names = gd.weapon_names()
    for w in names:
        add("/api/gunstats", {"weapon": w, "attachments": {}})
        add("/api/gunstats/lua", {"weapon": w})
        add("/api/gunstats/parse", {"weapon": w, "text": stat_to_lua(gd, w)[0]}, "round trip")
        add("/api/gunstats/blank", {"weapon": w})
        add("/api/recoil", {"weapon": w})
        rec = gd.base_recoil(w)
        add("/api/recoil/lua", {"recoil": rec}, w)
        add("/api/recoil/parse", {"text": to_lua(sanitize(rec))}, w)
    # every gun with attachments on (round-robin, like the model cases)
    from recoilsim.gamedata import SLOTS
    for i, w in enumerate(names):
        opts = gd.attachment_options(w)
        atts = {s: opts[s][(i * 5 + j) % len(opts[s])]["name"] for j, s in enumerate(SLOTS) if opts[s]}
        add("/api/gunstats", {"weapon": w, "attachments": atts}, "attachments")
    # edits
    for w in [x for x in ("AK12", "M4A1", "REMINGTON 870", "INTERVENTION", "MP5K", "NTW-20") if x in gd._raw_weapons]:
        anims = sorted(gd._raw_weapons[w].get("anims") or {})
        rec = gd.base_recoil(w)
        for g in rec.values():
            for ax in g.values():
                if isinstance(ax, list):
                    for row in ax:
                        row[2:] = [x * 1.3 for x in row[2:]]
        cf = {"__cf": [0.5, -1, -1.2, 2, 0, 0, 0, 1, 0, 0, 0, 1]}
        stats = {"firerate": 750, "magsize": 40, "hipfirespread": 0.05, "multhead": 2.5, "mainoffset": cf,
                 "damageGraph": [{"damage": 50, "distance": 0}, {"damage": 20, "distance": 150}],
                 "firemodes": [True, 3, 1], "walkspeed": 18, "description": "edited", "zoom": 2}
        if anims:
            stats["@" + anims[0]] = 1.75
            stats["@" + anims[-1]] = 0.06
        blank = __import__("recoilsim.stat_lua", fromlist=["blank"]).blank(gd, w)
        both = {"recoil_overrides": {w: rec}, "stat_overrides": {w: stats}}
        for path, body in (("/api/gunstats", {"attachments": {}}), ("/api/gunstats/lua", {"extra": {"newthing": 5, "magsize": 9, "bad key": 1}}),
                           ("/api/gunstats/blank", {}), ("/api/weapon", {"name": w}), ("/api/oneshot_info", {"attachments": {}}),
                           ("/api/stats", {"attachments": {}, "distance": 40, "health": 100, "aiming": True}),
                           ("/api/simulate", {"attachments": {}, "runs": 150, "return_runs": 1, "settings": {}}),
                           ("/api/model", {"attachments": {}})):
            b = {"weapon": w, **body}
            sets = dict(both, **({"distance": 40, "seed": 11} if path == "/api/simulate" else {}))
            add(path, b, "edited", sets)
            if path in ("/api/gunstats", "/api/gunstats/lua", "/api/stats", "/api/weapon"):
                add(path, b, "blank", {"stat_overrides": {w: blank}})
        for name, text in PARSE_TEXTS:
            add("/api/gunstats/parse", {"weapon": w, "text": text}, name)
        game_anim = "@" + anims[0] if anims else "@reload"
        for key, value in (("firerate", 0), ("firerate", "abc"), ("firerate", [600, 800]), ("magsize", 30.6),
                           ("damageGraph", [{"damage": 30, "distance": 50}, {"damage": 40, "distance": 0}]),
                           ("damageGraph", []), ("damageGraph", [5]), ("firemodes", [True, 3, "BURST"]), ("firemodes", [0]),
                           (game_anim, 0.01), (game_anim, 2), ("suppression", 1), ("suppression", True),
                           ("mainoffset", {"__cf": [0] * 12}), ("mainoffset", 5), ("description", "x" * 130),
                           ("magsize", None), ("pelletcount", None), ("unknownkey", 5), ("chamber", True),
                           ("aimspeed", 0.001), ("zoom", 1e9), ("multhead", True), ("firerate", 600.0)):
            add("/api/gunstats/check", {"weapon": w, "key": key, "value": value}, f"{key}={value!r}"[:60])
    # recoil text errors and odd input
    add("/api/recoil/parse", {"text": ""}, "empty")
    add("/api/recoil/parse", {"text": "gunData.recoil.camera = {x = {{1, 2, 3, 4}}}"}, "partial")
    add("/api/recoil/lua", {"recoil": {"camera": {"x": [[1, 2, 3]]}}}, "short layer")
    add("/api/recoil/lua", {"recoil": {"camera": {"x": "no"}}}, "not a list")
    add("/api/recoil/lua", {"recoil": [1]}, "not a table")
    add("/api/recoil/lua", {"recoil": {"cameraRecovery": {"y": {"layers": [[1, 2]], "delay": 0.25}}}}, "recovery only")
    return out


def write_editor(sources=("prod", "test")):
    from recoilsim import webapi
    for src in sources:
        webapi.read_source = lambda: src
        app = webapi.App()
        if app.source != src:
            continue
        cases = []
        for path, body, note in editor_cases(app.gd):
            code, payload = webapi.handle(app, "POST", path, {}, json.dumps(body).encode())[:2]
            cases.append({"path": path, "body": body, "note": note, "code": code, "result": payload})
        with gzip.open(SIM_OUT / f"editor_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": cases}, f, separators=(",", ":"))
        print(f"wrote crates/golden/editor_{src}.json.gz ({len(cases)} editor requests)")


CSV_TEXTS = [
    ("plain.csv", "Gun,Damage,Hit rate,Note\r\nAK12,33.5,45.2%,fine\r\nM4A1,30,40%,\r\n\r\nMP5K,22.25,12.5%,\"quoted, comma\"\r\n"),
    ("tabs.tsv", "\ufeffName\tKills\tRatio\nA\t1\t0.5\nB\t2\t1e3\nC\t\t.25\n"),
    ("semi.txt", "a;b;c\n1;2;3\n4;x;6\n"),
    ("quotes.csv", 'h1,h2\n"multi\nline","say ""hi"""\n"open,"x\n"tail"y,z\n'),
    ("ragged.CSV", "x,y\n1\n2,3,4,5\n,,\n"),
    ("unterminated.csv", 'a,b\n1,"never closed\n'),
    ("empty.csv", "\n\n  \n"),
    ("only header.csv", "just,a,header\n"),
    ("cr.csv", "a,b\r1,2\r"),
    ("signs.csv", "n,p\n+5,-1.50%\n-0.5,+2%\n1E5,3.%\n"),
]


def xlsx_by_hand():
    """An .xlsx as Excel writes it (shared strings, booleans, a formula's text, rich text, a
    prefixed namespace), not RecoilSim's own."""
    import io
    import zipfile
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    shared = (f'<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{main}" count="4">'
              '<si><t>Gun</t></si><si><t xml:space="preserve"> Rank </t></si>'
              '<si><r><t>Rich</t></r><r><t> text &amp; more</t></r></si><si><t>AK12</t></si></sst>')
    sheet = (f'<?xml version="1.0" encoding="UTF-8"?><x:worksheet xmlns:x="{main}"><x:sheetData>'
             '<x:row r="1"><x:c r="A1" t="s"><x:v>0</x:v></x:c><x:c r="B1" t="s"><x:v>1</x:v></x:c><x:c r="D1" t="s"><x:v>2</x:v></x:c></x:row>'
             '<x:row r="2"><x:c r="A2" t="s"><x:v>3</x:v></x:c><x:c r="B2"><x:v>12</x:v></x:c><x:c r="C2" t="b"><x:v>1</x:v></x:c>'
             '<x:c r="D2" t="str"><x:f>A1</x:f><x:v>3.50</x:v></x:c></x:row>'
             '<x:row r="3"><x:c r="A3" t="inlineStr"><x:is><x:t>M4 &lt;A1&gt;</x:t></x:is></x:c><x:c r="B3"><x:v>1.5E2</x:v></x:c></x:row>'
             '<x:row r="4"><x:c r="AA4"><x:v>7</x:v></x:c></x:row>'
             '<x:row r="5"></x:row></x:sheetData></x:worksheet>')
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/sharedStrings.xml", shared)
        z.writestr("xl/worksheets/sheet2.xml", "<worksheet/>")
        z.writestr("xl/worksheets/sheet1.xml", sheet)
    return buf.getvalue()


def unzip_text(data):
    import io
    import zipfile
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        return {n: z.read(n).decode("utf-8") for n in z.namelist()}


def export_cases(app):
    """/api/export/stats, /api/export/file (CSV and .xlsx), /api/import_sheet, /api/catalog,
    /api/attachments_all and every-gun batch jobs (small searches), as webapi.py answers them."""
    import base64
    from recoilsim import webapi
    from recoilsim.export import BatchJob
    from recoilsim.optimizer import OptimizeJob
    out = []
    host = ("source", "sources", "source_locked", "version")
    for path in ("/api/catalog", "/api/attachments_all"):
        code, payload = webapi.handle(app, "GET", path, {}, b"")[:2]
        out.append({"kind": "get", "path": path, "code": code, "result": {k: v for k, v in payload.items() if path != "/api/catalog" or k not in host}})
    names = app.gd.weapon_names()
    out.append({"kind": "get", "path": "/api/weapon", "q": {"name": names[0]}, "code": 200,
                "result": webapi.handle(app, "GET", "/api/weapon", {"name": names[0]}, b"")[1]})
    sheets = []
    for body in ({}, {"classes": ["ASSAULT RIFLE", "SHOTGUN"], "distances": [10, 33.3, 80], "health": 150},
                 {"groups": ["basics", "stk"], "distances": [0, 120]}, {"groups": ["damage", "handling", "ballistics", "firing", "ranges"]},
                 {"classes": []}):
        code, payload = webapi.handle(app, "POST", "/api/export/stats", {}, json.dumps(body).encode())[:2]
        out.append({"kind": "post", "path": "/api/export/stats", "body": body, "code": code, "result": payload})
        # the page gets these back through JSON.parse: integers past 2**53 arrive as floats (1e300 stand-ins)
        sheets.append(json.loads(json.dumps(payload), parse_int=lambda t: int(t) if abs(int(t)) < 2 ** 53 else float(t)))
    mixed = {"name": "Mixed: [types]?", "columns": [{"name": "Text", "type": "text", "d": None}, {"name": "Pct0", "type": "pct", "d": 0},
                                                      {"name": "Pct", "type": "pct", "d": None}, {"name": "Num", "type": "num", "d": 3},
                                                      {"name": "Ms", "type": "ms", "d": 0}, {"name": "Int", "type": "int", "d": None},
                                                      {"name": "Bool", "type": "text", "d": None}],
             "rows": [["a, \"b\"\nc", 0.4567, 0.12345, 1.23456, 1234.5, 7, True], [None, None, 1, 2, 3.0, 1e20, False],
                      ["<&>", 1, 0.5, 1e-07, 0.1, -3, ""], ["", 0.0, 1.5e16, 123456789.123, 2.5, 0, None], ["x"]]}
    single = {"name": "one", "columns": [{"name": "Only", "type": "text", "d": None}], "rows": [[""], ["v"], [None]]}
    for body in ({"format": "csv", "name": "gun stats/2026", "sheets": [sheets[1]]}, {"format": "xlsx", "name": "every gun", "sheets": sheets[:2] + [sheets[1]]},
                 {"format": "csv", "sheets": [mixed]}, {"format": "xlsx", "name": "mixed", "sheets": [mixed, single, dict(mixed, name="mixed: [types]?")]},
                 {"format": "csv", "name": "!!!", "sheets": [single]}, {"format": "xlsx", "sheets": []}, {"format": "csv", "sheets": []}):
        r = webapi.handle(app, "POST", "/api/export/file", {}, json.dumps(body).encode())
        case = {"kind": "file", "body": body, "code": r[0]}
        if r[0] == 200:
            case["ctype"], case["headers"] = r[2], r[3]
            case["result"] = r[1].decode("utf-8") if body["format"] == "csv" else unzip_text(r[1])
            # and the file read back in
            name = (body.get("name") or "recoilsim") + "." + body["format"]
            code, payload = webapi.handle(app, "POST", "/api/import_sheet", {"name": name}, r[1])[:2]
            out.append({"kind": "import", "q": {"name": name}, "raw": base64.b64encode(r[1]).decode(), "code": code, "result": payload})
        else:
            case["result"] = r[1]
        out.append(case)
    for name, text in CSV_TEXTS + [("by hand.xlsx", xlsx_by_hand()), ("junk.xlsx", b"PK\x03\x04 not really a zip")]:
        raw = text if isinstance(text, bytes) else text.encode("utf-8")
        code, payload = webapi.handle(app, "POST", "/api/import_sheet", {"name": name}, raw)[:2]
        out.append({"kind": "import", "q": {"name": name}, "raw": base64.b64encode(raw).decode(), "code": code, "result": payload})
    # every-gun jobs on a few guns, with small searches (BatchJob passes no sizes: patched in here)
    guns = [w for w in ("AK12", "REMINGTON 870", "M4A1", "INTERVENTION", "MP5K") if w in app.gd._raw_weapons]
    sizes = {"exhaustive_max": 150, "max_combos": 150, "runs_search": 60, "runs_final": 200, "beam": 4, "polish_rounds": 1}
    orig = OptimizeJob.__init__

    def init(self, gd, req, pool=None):
        orig(self, gd, {**req, **sizes}, pool=pool)
    OptimizeJob.__init__ = init
    try:
        for body in ({"kind": "stats", "weapons": guns, "runs": 60, "settings": {"distance": 40, "health": 100}, "firemode_pref": "semi"},
                     {"kind": "stats", "weapons": guns[:2], "runs": 5, "classes": ["SHOTGUN"], "groups": ["basics"], "distances": [5, 25]},
                     {"kind": "best", "weapons": guns[:3], "metric": "accuracy", "lists": ["combined", "spread"], "per_gun": 2,
                      "settings": {"distance": 50}, "locks": {"Optics": "", "Ammo": "Hollow Point"}},
                     {"kind": "best", "weapons": guns[:2], "metric": "stk_auto", "lists": ["combined"], "per_gun": 1, "settings": {"distance": 30}},
                     {"kind": "best", "weapons": guns[1:3], "metric": "ttk", "per_gun": 1, "lists": ["climb"], "shotguns": "metric",
                      "exclude_tokens": ["", "Compensator"], "settings": {"distance": 60, "aiming": False}}):
            job = BatchJob(app.gd, body)
            job._run()
            st = webapi._clean(job.status(with_table=True))
            out.append({"kind": "batch", "body": {**body, "search_sizes": sizes}, "result": {k: st[k] for k in ("error", "guns_done", "guns_total", "rows", "table")}})
    finally:
        OptimizeJob.__init__ = orig
    return out


def write_export(sources=("prod", "test")):
    from recoilsim import webapi
    for src in sources:
        webapi.read_source = lambda: src
        app = webapi.App()
        if app.source != src:
            continue
        cases = export_cases(app)
        with gzip.open(SIM_OUT / f"export_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": cases}, f, separators=(",", ":"))
        print(f"wrote crates/golden/export_{src}.json.gz ({len(cases)} export requests)")


def recoil_cases(app):
    """/api/recoil/path and /api/recoil/fit (the recoil designer), as webapi.py answers them."""
    import time
    from recoilsim import webapi
    gd = app.gd
    names = gd.weapon_names()
    pick = [w for w in ("AK12", "M4A1", "REMINGTON 870", "MP5K", "INTERVENTION", "M60") if w in gd._raw_weapons] or names[:4]
    gun = pick[0]
    out = []

    def ask(path, body, note):
        t = time.time()
        code, payload = webapi.handle(app, "POST", path, {}, json.dumps(body).encode())[:2]
        out.append({"path": path, "body": body, "note": note, "code": code, "result": payload, "seconds": round(time.time() - t, 3)})
        return payload

    # previews: every gun picked, aiming / hip, with spread, scatter and motion
    for w in pick:
        for aiming in (True, False):
            ask("/api/recoil/path", {"weapon": w, "aiming": aiming, "distance": 50, "sigma": True, "track": True, "runs": 40}, "own")
    base = webapi.handle(app, "POST", "/api/recoil", {}, json.dumps({"weapon": gun}).encode())[1]["recoil"]
    ask("/api/recoil/path", {"weapon": gun, "recoil": base, "shots": 12, "distance": 0.2, "fps": 144, "trigger_rpm": 400}, "short, close, slow")
    ask("/api/recoil/path", {"weapon": gun, "shots": "500", "firemode_index": 1, "controller": True, "runs": "3", "sigma": 1}, "clamped")
    edited = json.loads(json.dumps(base))
    edited["aimCameraBody"]["x"] = [[0.6, 30, 1.2, 0.3], [2.0, 4.0, 0.4, 0.1]]
    edited["aimCameraBodyRecovery"]["x"] = {"layers": [[0.85, 15]], "delay": 0.12}
    ask("/api/recoil/path", {"weapon": gun, "recoil": edited, "sigma": True, "track": True}, "edited")
    ask("/api/recoil/path", {"weapon": gun, "recoil": {"aimCameraBody": "nope"}}, "bad recoil")
    # fits
    climb = [[0, 0]] + [[0.05 * i, 0.4 * i] for i in range(1, 15)]
    zig = [[0, 0]] + [[(0.6 if i % 4 < 2 else -0.6), 0.3 * i] for i in range(1, 12)]
    fits = [
        ({"points": climb}, "auto"),
        ({"points": climb, "feel": "smooth", "layers": 2}, "smooth, 2 layers"),
        ({"points": climb, "variance": 0.3}, "variance"),
        ({"points": zig, "feel": "free", "layers": "3", "smooth": 1.2}, "zig-zag, free"),
        ({"points": [None, [0, 0.5], None, [0.2, 1.4], None, None, [0.1, 2.5], None], "weights": [1, 2, None, 0.5]}, "free shots"),
        ({"points": climb[:10], "spread": [None, [0.05, 0.05], None, [0.2, 0.1]] + [None] * 5 + [[0.4, 0.3]], "layers": 1,
          "recovery": {"damping": 1.2, "speed": 30, "delay": 0.2, "snap": None}}, "spread rings, snap off"),
        ({"points": climb[:8], "locked": {"x": [[0.5, 40, 0.8, 0.1, 0.85, 15]], "y": [[0.5, 40, 0.1]]}, "recovery": {"snap": 0}}, "locked"),
        ({"points": climb[:8], "springs": {"x": [[0.8, 22, 0.85, 15], [2.3, 3.6]], "y": [[1.0, 12, 1.0, 12]]}, "variance": 0.2}, "refit springs"),
        ({"points": climb[:6], "aiming": False, "weapon": pick[2] if len(pick) > 2 else gun, "recovery": {"delay": 0, "snap": 1.5}}, "hip"),
        ({"points": [[0, 0]]}, "one shot"),
        ({"points": [[0, 0], None, None]}, "one placed"),
    ]
    for extra, note in fits:
        ask("/api/recoil/fit", {"weapon": gun, "aiming": True, "distance": 50, "fps": 60, **extra}, note)
    return out


NO_SIMD_SORT = "AVX512_ICL AVX512_CNL AVX512_CLX AVX512_SKX AVX512CD AVX512F AVX2"


def write_recoil(sources=("prod", "test")):
    """The designer's fit sorts arrays full of ties (np.argsort): numpy's AVX2 / AVX-512 sorts
    order ties differently from its plain code, so the answers depend on the CPU. These are
    made with numpy's plain sort (as the site's Pyodide numpy always ran, and as the Rust
    engine sorts): a process of its own with those sorts off."""
    import os
    import subprocess
    if os.environ.get("NPY_DISABLE_CPU_FEATURES") != NO_SIMD_SORT:
        env = {**os.environ, "NPY_DISABLE_CPU_FEATURES": NO_SIMD_SORT}
        subprocess.run([sys.executable, __file__, "recoil", ",".join(sources)], env=env, check=True)
        return
    from recoilsim import webapi
    for src in sources:
        webapi.read_source = lambda: src
        app = webapi.App()
        if app.source != src:
            continue
        cases = recoil_cases(app)
        with gzip.open(SIM_OUT / f"recoil_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": cases}, f, separators=(",", ":"))
        print(f"wrote crates/golden/recoil_{src}.json.gz ({len(cases)} designer requests, {sum(c['seconds'] for c in cases):.0f} s)")


def write_kill(sources=("prod", "test")):
    """The Kill ranges page's tables (killprofiles.build), whole."""
    from recoilsim import killprofiles
    from recoilsim.gamedata import source_paths
    for src in sources:
        if not source_paths(src)[0].exists():
            continue
        t = time.time()
        out = killprofiles.build(src)
        with gzip.open(SIM_OUT / f"kill_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "seconds": round(time.time() - t, 1), "profiles": out}, f, separators=(",", ":"))
        print(f"wrote crates/golden/kill_{src}.json.gz ({len(out['guns'])} guns, {time.time() - t:.1f} s)")


def write_diff():
    """The changelog live -> test place (diff.changelog_for_sources), whole."""
    from recoilsim import diff
    try:
        t = time.time()
        out = diff.changelog_for_sources()
    except ValueError as e:
        print(f"no changelog: {e}")
        return
    with gzip.open(SIM_OUT / "diff.json.gz", "wt", encoding="utf-8") as f:
        json.dump({"seconds": round(time.time() - t, 1), "changelog": out}, f, separators=(",", ":"))
    print(f"wrote crates/golden/diff.json.gz ({sum(len(s['entries']) for s in out['sections'])} entries, {time.time() - t:.1f} s)")


def write_sim(sources=("prod", "test")):
    from recoilsim.gamedata import GameData, source_paths
    from recoilsim.models import ModelLibrary
    SIM_OUT.mkdir(parents=True, exist_ok=True)
    for src in sources:
        data, models = source_paths(src)[:2]
        if not Path(data).exists():
            print(f"no {src} data, skipped")
            continue
        gd = GameData(data)
        gd.use_models(ModelLibrary(models))
        cases, SimSettings = sim_cases(gd)
        out, failed = [], []
        for c in cases:
            try:
                out.append(run_case(gd, c, SimSettings))
            except Exception as e:  # noqa: BLE001  a case the engine can't run is reported, not fatal
                failed.append(f"{c['id']}: {e}")
        path = SIM_OUT / f"sim_{src}.json.gz"
        with gzip.open(path, "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": out}, f, separators=(",", ":"))
        comp = compile_cases(gd)
        with gzip.open(SIM_OUT / f"compile_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": comp}, f, separators=(",", ":"))
        print(f"wrote crates/golden/compile_{src}.json.gz ({len(comp)} gun + attachment pairs)")
        ev = eval_cases(gd)
        with gzip.open(SIM_OUT / f"eval_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": ev}, f, separators=(",", ":"))
        print(f"wrote crates/golden/eval_{src}.json.gz ({len(ev)} search evaluations)")
        gr = group_cases(gd)
        with gzip.open(SIM_OUT / f"groups_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": gr}, f, separators=(",", ":"))
        print(f"wrote crates/golden/groups_{src}.json.gz ({len(gr)} guns x tie-break sets)")
        se = search_cases(gd)
        with gzip.open(SIM_OUT / f"search_{src}.json.gz", "wt", encoding="utf-8") as f:
            json.dump({"source": src, "cases": se}, f, separators=(",", ":"))
        print(f"wrote crates/golden/search_{src}.json.gz ({len(se)} searches)")
        from recoilsim import webapi
        webapi.read_source = lambda: src
        app = webapi.App()
        if app.source == src:
            ap = api_cases(app)
            with gzip.open(SIM_OUT / f"api_{src}.json.gz", "wt", encoding="utf-8") as f:
                json.dump({"source": src, "cases": ap}, f, separators=(",", ":"))
            print(f"wrote crates/golden/api_{src}.json.gz ({len(ap)} page requests)")
        print(f"wrote {path.relative_to(ROOT)} ({len(out)} cases{', ' + str(len(failed)) + ' failed' if failed else ''})")
        for x in failed[:10]:
            print("  failed:", x)
    write_editor(sources)
    write_export(sources)
    write_recoil(sources)
    write_kill(sources)
    write_diff()
    (SIM_OUT / "engine_hash.txt").write_text(engine_hash() + "\n", encoding="utf-8", newline="\n")


# the local app's file server, the build stamp and the release date: not the engine
NOT_ENGINE = {"server.py", "version.py", "__init__.py"}


def engine_hash():
    """A hash of the Python engine's code: the golden files are its answers, so tools/build_site.py
    only ships the Rust engine if they were made from the code it ships (else they could agree with
    each other and both differ from what the site's Python does)."""
    import hashlib
    h = hashlib.sha1()
    for f in sorted((ROOT / "recoilsim").glob("*.py")):
        if f.name in NOT_ENGINE:
            continue
        h.update(f.name.encode() + b"\0" + f.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    return h.hexdigest()


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("rng", "all"):
        write_rng()
    if what in ("sim", "all"):
        write_sim()
    if what == "editor":
        write_editor()
    if what == "export":
        write_export()
    if what == "diff":
        write_diff()
    if what == "kill":
        write_kill(tuple(sys.argv[2].split(",")) if len(sys.argv) > 2 else ("prod", "test"))
    if what == "recoil":
        write_recoil(tuple(sys.argv[2].split(",")) if len(sys.argv) > 2 else ("prod", "test"))
