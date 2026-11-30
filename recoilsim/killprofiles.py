"""Everything the Kill ranges page needs to know about every gun setup, worked out
once per data set: damage curve, part multipliers, projectiles, spread, where the
shot leaves the gun, fire modes and rates. The page (web/kill-worker.js) then
answers any question - any mix of head / torso / limb hits, health, spread rules -
without simulating recoil.

A setup is a combination of attachments that change any of that. Attachments whose
effect on it is exactly the same are merged (the others' names are kept).
"""
from __future__ import annotations

import gzip
import hashlib
import itertools
import json
import threading
from pathlib import Path

import numpy as np

from .gamedata import SLOTS, GameData, class_key, source_paths
from .models import ModelLibrary
from .optimizer import default_excludes_for
from .simulate import firemode_label

VERSION = 1
# first index of every modifier that can change a setup's kill range, spread or fire rate
KEYS = {"damageGraph", "multhead", "multtorso", "multlimb", "pelletcount", "firemodes", "bulletspeed", "bulletaccel",
        "spread", "centerspread", "choke", "xbias", "ybias", "firerate", "burstfirerate", "firecap",
        "variablefirerate", "displayname"}
SUPPRESSOR, JOKE, ADMIN, VARIATION = 1, 2, 4, 8


def _graph(s):
    g = s.get("damageGraph") or []
    g = sorted(g.values() if isinstance(g, dict) else g, key=lambda p: p["distance"])
    return [round(float(p["distance"]), 6) for p in g], [round(float(p["damage"]), 6) for p in g]


def _modes(s):
    f = s.get("firemodes") or [1]
    return f if isinstance(f, list) else [f]


def _spread(s):
    """(x spread, y spread, centre spread), as simulate() uses them."""
    sp = float(s.get("spread") or 0)
    ch = s.get("choke")
    return (sp * float((s.get("xbias") or 1) if ch else 1), sp * float((s.get("ybias") or 1) if ch else 1),
            max(0.0, float(s.get("centerspread") or 0)))


def _damage(s):
    return (tuple(_graph(s)[1]), s.get("multhead") or 1, s.get("multtorso") or 1, s.get("multlimb") or 1,
            int(s.get("pelletcount") or 1), tuple(map(str, _modes(s))))


def _reach(s):
    return tuple(_graph(s)[0]), s.get("bulletspeed"), _spread(s)


def fire_info(st):
    """([mode labels], rates text, highest rpm), one rate per mode in the same order."""
    fr, pairs = st.get("firerate"), []
    for i, fm in enumerate(_modes(st)):
        n = int(fm) if isinstance(fm, (int, float)) and not isinstance(fm, bool) else 0
        rate = fr[min(i, len(fr) - 1)] if isinstance(fr, list) and fr else fr
        if n > 1 and not isinstance(fr, list) and st.get("burstfirerate"):
            rate = st["burstfirerate"]
        note = ""
        if isinstance(rate, (int, float)) and rate > 5000 and st.get("firecap"):
            # several barrels at once (stored as a near-instant burst): the fire cap is how often you can shoot
            rate, note = st["firecap"], f" ({n if n > 1 else 2} at once)"
        pair = (firemode_label(fm), int(round(rate)) if isinstance(rate, (int, float)) else None, note)
        if pair not in pairs:
            pairs.append(pair)
    texts = [f"{r}{n}" for _m, r, n in pairs if r is not None]
    return ([m for m, _r, _n in pairs], (texts[0] if len(set(texts)) == 1 else " / ".join(texts)) if texts else "",
            max((r for _m, r, _n in pairs if r is not None), default=0))


def _pose(cfg, stance):
    """First shot: where bullets start (camera space) and the firing frame, as simulate() has them."""
    p = (cfg.pose or {}).get(stance)
    if not p:
        return (0.0, 0.0, 0.0) + tuple(np.eye(3).ravel())
    ra, rf = np.array(p["Ra"]), np.array(p["Rf"])
    o = np.array(p["P"]) + ra @ np.array(p["w"])
    return tuple(round(float(v), 6) for v in np.concatenate([o, (ra @ rf).ravel()]))


class _Table:
    def __init__(self):
        self.items, self.index = [], {}

    def add(self, v):
        k = json.dumps(v)
        if k not in self.index:
            self.index[k] = len(self.items)
            self.items.append(v)
        return self.index[k]


def _relevant(mods):
    out = []
    for mtype, lst in (mods or {}).items():
        for m in (lst if isinstance(lst, list) else lst.values() if isinstance(lst, dict) else []):
            path = m.get("indexPath") if isinstance(m, dict) else None
            if not (isinstance(path, list) and path):
                continue
            first = path[0] if isinstance(path[0], list) else [path[0]]  # one key, or a list of them
            if any(isinstance(k, str) and k in KEYS for k in first):
                out.append([mtype, m])
    return out


def build(source, progress=None):
    gpath, mpath = source_paths(source)
    gd = GameData(gpath)
    gdm = GameData(gpath)
    gdm.use_models(ModelLibrary(mpath))
    graphs, poses, names, modes, rates = _Table(), _Table(), _Table(), _Table(), _Table()
    guns = []
    for wn in sorted(gd.weapon_names(), key=lambda w: (class_key(gd.weapon_entry(w)["class"]), gd.rank_key(w))):
        entry = gd.weapon_entry(wn)
        base = gd.compile(wn, {}).stats
        if not base.get("damageGraph"):
            continue
        excl = default_excludes_for(gd, wn)
        opts = gd.attachment_options(wn)
        d0, r0 = _damage(base), _reach(base)
        raw = gd._raw_weapons[wn].get("attachments") or {}
        slots, undecided = {}, []

        def consider(sl, o, against=None):
            a = {**(against or {}), sl: o["name"]}
            s = gd.compile(wn, a).stats
            b = gd.compile(wn, against).stats if against else base
            return _damage(s) != _damage(b), _reach(s) != _reach(b), s

        for sl in SLOTS:
            slots[sl] = {}
            for o in opts.get(sl) or []:
                rel = _relevant((gd._raw_attachments.get(o["name"]) or {}).get("mods")) + \
                    _relevant(((raw.get(sl) or {}).get(o["name"]) or {}).get("mods"))
                if not rel:
                    continue
                dm, rc, s = consider(sl, o)
                flags = (SUPPRESSOR if o["category"] == "Suppressors" else 0) | (ADMIN if o["test"] else 0) | \
                    (JOKE if o["name"] in (excl.get(sl) or []) and not o["test"] else 0)
                key = json.dumps([rel, flags, o["category"] in ("Ammo", "Conversions"), s.get("displayname")], sort_keys=True)
                if not (dm or rc):
                    undecided.append((sl, o, flags, key))
                    continue
                if dm or (o["category"] in ("Ammo", "Conversions") and rc):
                    flags |= VARIATION
                slots[sl].setdefault(key, []).append((o, flags))
        # does nothing on the bare gun, but may with a conversion or ammo type
        for sl, o, flags, key in undecided:
            for sl2 in SLOTS:
                if sl2 == sl:
                    continue
                hit = next((c for grp in slots[sl2].values() for c, f in grp[:1] if f & VARIATION
                            and any(consider(sl, o, {sl2: c["name"]})[:2])), None)
                if hit:
                    slots[sl].setdefault(key, []).append((o, flags))
                    break
        atts = [[[g[0][0]["name"], g[0][0]["displayname"], g[0][0]["category"], g[0][1], [x["displayname"] for x, _f in g[1:]], [x["name"] for x, _f in g[1:]]]
                 for g in slots[sl].values()] for sl in SLOTS]
        setups = []
        for pick in itertools.product(*[range(-1, len(a)) for a in atts]):
            on = {sl: atts[i][p][0] for i, (sl, p) in enumerate(zip(SLOTS, pick)) if p >= 0}
            cfg = gd.compile(wn, on)
            s = cfg.stats
            sx, sy, sc = _spread(s)
            pel = int(s.get("pelletcount") or 1)
            pa = ph = -1
            if pel > 1 or sx or sy or sc:
                cm = gdm.compile(wn, on)
                pa, ph = poses.add(_pose(cm, "aim")), poses.add(_pose(cm, "hip"))
            lab, rtxt, rmax = fire_info(s)
            setups.append([*pick, graphs.add(_graph(s)), s.get("multhead") or 1, s.get("multtorso") or 1, s.get("multlimb") or 1,
                           pel, round(float(s.get("bulletspeed") or 2000), 3), round(sx, 8), round(sy, 8), round(sc, 8), pa, ph,
                           names.add(s.get("displayname") or wn), modes.add(lab), rates.add([rtxt, rmax])])
        r = gd.unlock_rank(wn)
        here = {n for sl in atts for a in sl for n in [a[0], *a[5]]}
        bad = [p for p in gd.conflicts(wn) if here.issuperset(p)]  # attachments that can't go together
        guns.append({"w": wn, "c": entry["class"], "r": r, "t": str(entry["data"].get("type") or "").upper(),
                     "x": int(gd.is_test_weapon(wn)), "a": atts, "s": setups, **({"q": bad} if bad else {})})
        gd._compile_cache.clear()
        gdm._compile_cache.clear()
        if progress:
            progress(len(guns), wn)
    return {"v": VERSION, "source": source, "date": (gd.meta.get("exportedAt") or "")[:10], "slots": list(SLOTS),
            "graphs": graphs.items, "poses": poses.items, "names": names.items, "modes": modes.items, "rates": rates.items,
            "guns": guns}


_lock = threading.Lock()


def _stamp(source):
    h = hashlib.sha1(str(VERSION).encode())
    for p in source_paths(source):
        h.update(p.read_bytes())
    for m in ("killprofiles", "gamedata", "modifiers", "models"):
        h.update(Path(__file__).with_name(f"{m}.py").read_bytes())
    return h.hexdigest()


def ensure(source, quiet=False) -> bytes:
    """The gzipped profiles of a data set, built when missing or out of date."""
    gpath, _ = source_paths(source)
    f, st = gpath.with_name("kill_profiles.json.gz"), gpath.with_name("kill_profiles.stamp")
    with _lock:
        stamp = _stamp(source)
        if f.exists() and st.exists() and st.read_text() == stamp:
            return f.read_bytes()
        if not quiet:
            print(f"[RecoilSim] Working out the kill profiles of the {source} data (about a minute, once per update)...", flush=True)
        data = gzip.compress(json.dumps(build(source), separators=(",", ":")).encode(), 9, mtime=0)
        tmp = f.with_suffix(".tmp")
        tmp.write_bytes(data)
        tmp.replace(f)
        st.write_text(stamp)
        return data
