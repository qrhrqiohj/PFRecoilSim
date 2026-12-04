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
        print(f"wrote {path.relative_to(ROOT)} ({len(out)} cases{', ' + str(len(failed)) + ' failed' if failed else ''})")
        for x in failed[:10]:
            print("  failed:", x)


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("rng", "all"):
        write_rng()
    if what in ("sim", "all"):
        write_sim()
