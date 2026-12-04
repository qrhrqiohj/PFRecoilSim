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


# whole searches (OptimizeJob), the finder's way: its default exclusions, settings and depths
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
]


def search_cases(gd):
    from recoilsim.optimizer import OptimizeJob, default_excludes_for
    from recoilsim.webapi import _clean
    out = []
    for w, metric, depth, extra in SEARCH_CASES:
        if w not in gd._raw_weapons:
            continue
        req = {"weapon": w, "metric": metric, "settings": {"distance": 50, "health": 100, "aiming": True}, "locked": {},
               "exclude": default_excludes_for(gd, w), "depth": depth, "top_n": 10, **extra}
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


def edit_cases(gd):
    """Searches on guns edited in the Recoil and Gun stats tabs."""
    import copy
    if "AK12" not in gd._raw_weapons:
        return []
    rec = copy.deepcopy(gd.base_recoil("AK12"))
    for g in rec.values():  # every kick layer 30 % stronger
        for ax in g.values():
            if isinstance(ax, list):
                for row in ax:
                    row[2:] = [x * 1.3 for x in row[2:]]
    stats = {"firerate": 750, "magsize": 40, "hipfirespread": 0.05}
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


def api_cases(app):
    from recoilsim import webapi
    out = []
    # and every gun's info (/api/weapon: name, fire modes, attachments, conflicts, one-shot damage...)
    for path, body in API_CASES + [("/api/weapon", {"name": w}) for w in app.gd.weapon_names()]:
        if (body.get("weapon") or body.get("name")) not in app.gd._raw_weapons:
            continue
        code, payload = webapi.handle(app, "POST", path, {}, json.dumps(body).encode())[:2]
        out.append({"path": path, "body": body, "code": code, "result": payload})
    return out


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
    (SIM_OUT / "engine_hash.txt").write_text(engine_hash() + "\n", encoding="utf-8", newline="\n")


def engine_hash():
    """A hash of the Python engine's code: the golden files are its answers, so tools/build_site.py
    only ships the Rust engine if they were made from the code it ships (else they could agree with
    each other and both differ from what the site's Python does)."""
    import hashlib
    h = hashlib.sha1()
    for f in sorted((ROOT / "recoilsim").glob("*.py")):
        h.update(f.name.encode() + b"\0" + f.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    return h.hexdigest()


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("rng", "all"):
        write_rng()
    if what in ("sim", "all"):
        write_sim()
