"""Dump one setup's simulation inputs (as the Python engine sees them) for the JS prototype,
plus the Python engine's own timing and climb / spread for the same setup."""
import json
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]  # the RecoilSim folder
sys.path.insert(0, str(ROOT))
import numpy as np

from recoilsim.gamedata import GameData
from recoilsim.models import ModelLibrary
from recoilsim.optimizer import pattern_parts
from recoilsim.simulate import AXES, SimSettings, RecoilSpringGroup, _delay, _layers, plan_shots, simulate

weapon, out = sys.argv[1], sys.argv[2]
atts = json.loads(sys.argv[3]) if len(sys.argv) > 3 else {}
gd = GameData(str(ROOT / "data" / "game_data.json.gz"))
gd.use_models(ModelLibrary(str(ROOT / "data" / "models.json.gz")))
cfg = gd.compile(weapon, atts)
st = SimSettings(distance=50, aiming=True, runs=200, seed=1, gravity=False,
                 shots=int(cfg.stats.get("magsize") or 0) or None)
plan = plan_shots(cfg, st)


def group(prefix):
    g = RecoilSpringGroup(cfg.recoil, prefix, True, 1)
    rec = []
    for ax in AXES:
        if isinstance(g.rec, dict) and ax in g.rec:
            rows = [[float(r[0]), float(r[1])] for r in _layers(g.rec, ax) if len(r) >= 2]
            rec.append({"delay": _delay(g.rec, ax), "rows": rows})
        else:
            rec.append(None)
    fire_d, fire_s = g.spr.d.copy(), g.spr.s.copy()
    return {"n": g.n, "d": fire_d.tolist(), "s": fire_s.tolist(), "mean": g.mean.tolist(), "var": g.var.tolist(),
            "has": g.has.astype(int).tolist(), "rec": rec}


fp = (cfg.pose or {}).get("aim")
s = cfg.stats
case = {
    "weapon": weapon, "fps": st.fps, "distance": st.distance,
    "sample_times": plan.sample_times, "impulse_times": plan.impulse_times,
    "groups": [group("CameraBody"), group("Rotation"), group("Translation")],
    "mult": 1.0, "pellets": int(s.get("pelletcount") or 1), "spread": float(s.get("spread") or 0),
    "centerspread": float(s.get("centerspread") or 0), "speed": float(s.get("bulletspeed") or 2000),
    "baccel": float(s.get("bulletaccel") or 0),
    "pose": {k: np.asarray(v, float).tolist() for k, v in fp.items()} if fp else None,
}
json.dump(case, open(out, "w"))

simulate(cfg, st)
for runs in (200, 3000):
    st.runs = runs
    N = 10 if runs == 200 else 3
    t = time.perf_counter()
    for i in range(N):
        st.seed = i
        res = simulate(cfg, st)
    dt = (time.perf_counter() - t) / N
    p = pattern_parts(res)
    print(f"python {weapon} runs={runs}: {dt * 1000:.1f} ms/setup  climb={p['climb']:.4f} spread={p['spread']:.4f}  shots={len(plan.sample_times)}")
