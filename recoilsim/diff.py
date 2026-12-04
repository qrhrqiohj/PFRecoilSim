"""Changelog between two versions of the game's data (live -> test place), laid out
the way the Phantom Forces community writes its test place changelogs.

changelog(old, new) -> {"old", "new", "sections": [{"title", "entries": [{"name",
"lines": [[tag, text], ...]}]}], "misc": [[tag, text], ...]}. A line's tag is ""
(always shown), "recoil" (every raw recoil number) or "visual" (looks and animation
only); the page puts the text together (web/diff.js) so those can be switched.
"""
from __future__ import annotations

import copy
import json
import math
import re

import numpy as np

from .gamedata import CLASS_ORDER, SLOTS, GameData
from .recoil_edit import canonical
from .simulate import SimSettings, firemode_label, simulate
from .statdefs import ANIMS, NOT_STATS, SIGHT, STATS, anim_seconds

UP, DOWN, SAME, STAR, CONV = "🟢", "🔴", "⚪", "⭐", "⇒⇒⇒ 🔵"
SUPER = "🔒SUPERTESTER ONLY🔒"  # in the test place only super testers get it (the supertest flag)


def tags(name, new=False, sup=False):
    """A heading with its NEW / SUPERTESTER ONLY tags."""
    t = [x for x, on in ((f"{STAR}NEW{STAR}", new), (SUPER, sup)) if on]
    return f"{name}\t\t\t{' '.join(t)}" if t else name
COLUMN = 56  # where the (old -> new) part starts, with 8-wide tabs
SECTION_ORDER = ("ASSAULT RIFLE", "BATTLE RIFLE", "CARBINE", "DMR", "LMG", "PDW", "SHOTGUN", "SNIPER RIFLE",
                 "PISTOLS", "MACHINE PISTOLS", "REVOLVERS", "OTHER")
SECTION_NAMES = {"ASSAULT RIFLE": "ASSAULT RIFLES", "BATTLE RIFLE": "BATTLE RIFLES", "CARBINE": "CARBINES", "DMR": "DMRs",
                 "LMG": "LMGs", "PDW": "PDWs", "SHOTGUN": "SHOTGUNS", "SNIPER RIFLE": "SNIPER RIFLES"}
# the order the community lists stats in
ORDER = ["recoil", "damage", "ranges", "multhead", "multtorso", "multlimb", "pelletcount", "firerate", "heatfireratemin", "heat",
         "firecap", "burstfirerate", "aimedfirerate", "penetrationdepth", "bulletspeed", "tacticalreload", "magsize", "sparerounds",
         "suppression", "spread", "centerspread", "walkspeed", "aimwalk", "equipspeed", "unequipspeed", "equiptime", "unequiptime",
         "aimspeed", "unaimspeed", "sprintspeed", "unsprintspeed"]
_RANK = {k: i for i, k in enumerate(ORDER)}


def num(v):
    if isinstance(v, bool):
        return "yes" if v else "no"
    if isinstance(v, (int, float)):
        d = 4 if abs(v) < 1 else 3 if abs(v) < 10 else 2 if abs(v) < 100 else 1
        s = f"{v + math.copysign(1e-9, v):.{d}f}".rstrip("0").rstrip(".") or "0"
        return "0" if s in ("-0", "") else s
    return "none" if v is None else str(v)


def mult(v):
    s = num(round(float(v), 3))
    return f"x{s if '.' in s else s + '.0'}"


def sec(v):
    return f"{v + 1e-9:.2f}s"


def is_num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def show(kind, v):
    if v is None:
        return "none"
    if kind == "mult" and is_num(v):
        return mult(v)
    if kind == "sec" and is_num(v):
        return sec(v)
    if isinstance(v, list):
        return " / ".join(num(x) for x in v) or "none"
    return num(v)


def width(s):
    """Columns a line takes with 8-wide tabs; the emoji are two wide."""
    w = 0
    for ch in s:
        if ch == "\t":
            w = (w // 8 + 1) * 8
        elif ch != "️":
            w += 2 if ch in "🟢🔴⚪⭐🔵📢❗" else 1
    return w


def line(mark, text, detail="", indent=0):
    s = "\t" * indent + f"{mark} {text}"
    if detail:
        s += "\t"
        while width(s) < COLUMN:
            s += "\t"
        s += f"({detail})"
    return s


class Change:
    """One changed stat: which, better / worse / neither, and how to say it."""

    def __init__(self, key, good, text, detail=""):
        self.key, self.good, self.text, self.detail = key, good, text, detail

    def render(self, indent=0):
        return ["", line(UP if self.good > 0 else DOWN if self.good < 0 else SAME, self.text, self.detail, indent)]


def ordered(changes):
    """Neutral, better, worse; stats in the usual order within each."""
    return sorted(changes, key=lambda c: (0 if c.good == 0 else 1 if c.good > 0 else 2, _RANK.get(c.key.split(":")[0], 99)))


def verb(up, now=False):
    if now:
        return "Increases" if up else "Decreases"
    return "Increased" if up else "Decreased"


# ------------------------------------------------------------------ damage
def points(graph):
    """Damage profile as the community numbers it: range0 is where the first damage
    stops, so a point at 0 studs with the same damage isn't one of them."""
    pts = [(float(p["damage"]), float(p.get("distance") or 0)) for p in graph or []
           if isinstance(p, dict) and p.get("damage") is not None]
    if len(pts) > 1 and pts[0][1] == 0 and pts[1][0] == pts[0][0]:
        pts = pts[1:]
    return [(round(d, 4), round(r, 4)) for d, r in pts]


def profile(pts):
    return f"{'-'.join(num(d) for d, _ in pts)} dmg @ {'-'.join(num(r) for _, r in pts)} studs"


def range_good(pts, i):
    """Is a longer range better at this point? Not where the damage goes up from here
    to the next point (or got here by going up)."""
    if i + 1 < len(pts) and pts[i + 1][0] != pts[i][0]:
        return 1 if pts[i + 1][0] < pts[i][0] else -1
    if i > 0 and pts[i - 1][0] != pts[i][0]:
        return 1 if pts[i][0] < pts[i - 1][0] else -1
    return 1


def damage_changes(a, b, now=False):
    a, b = points(a), points(b)
    if a == b or not a or not b:
        return []
    out = []
    if len(a) != len(b):
        word = "Changes" if now else "Simplified" if len(b) < len(a) else "Extended"
        out.append(Change("damage", 0, f"{word} damage profile!", f"{profile(a)} -> {profile(b)}"))
        # the two ends, where both profiles are plain falling ones
        if len(a) > 1 and len(b) > 1 and all(p[i][0] >= p[i + 1][0] for p in (a, b) for i in range(len(p) - 1)):
            rows = [("damage0", a[0][0], b[0][0]), ("damage1" if len(b) == 2 else "minimum damage", a[-1][0], b[-1][0]),
                    ("range1" if len(b) == 2 else "minimum damage range", a[-1][1], b[-1][1])]
            out += [Change("damage", 1 if y > x else -1, f"{verb(y > x, now)} {n}!", f"{num(x)} -> {num(y)}") for n, x, y in rows if x != y]
        return out
    for i in range(len(a)):
        if a[i][0] != b[i][0]:
            out.append(Change("damage", 1 if b[i][0] > a[i][0] else -1, f"{verb(b[i][0] > a[i][0], now)} damage{i}!", f"{num(a[i][0])} -> {num(b[i][0])}"))
    moved = [i for i in range(len(a)) if a[i][1] != b[i][1]]
    good = [(1 if b[i][1] > a[i][1] else -1) * range_good(b, i) for i in moved]
    if len(a) > 2 and len(moved) > 1 and len(set(good)) == 1 and len({b[i][1] > a[i][1] for i in moved}) == 1:
        def seq(p):
            return "-".join(num(r) for _, r in ([(0, 0.0)] + p if p[0][1] else p))
        out.append(Change("ranges", good[0], f"{verb(b[moved[0]][1] > a[moved[0]][1], now)} ranges!", f"{seq(a)} -> {seq(b)}"))
    else:
        out += [Change("ranges", g, f"{verb(b[i][1] > a[i][1], now)} range{i}!", f"{num(a[i][1])} -> {num(b[i][1])}") for i, g in zip(moved, good)]
    return out


# ------------------------------------------------------------------ plain stats
def as_list(v):
    return v if isinstance(v, list) else [] if v is None else [v]


def modes_text(v):
    return " / ".join(firemode_label(m) for m in as_list(v)) or "none"


def stat_changes(a, b, now=False):
    """Changes between two compiled stat tables (recoil and looks aside)."""
    out = damage_changes(a.get("damageGraph"), b.get("damageGraph"), now)
    done = {"damageGraph", "heatfireratekick", "heatfireratemin", "heatfireratecap", "heatfirerateignorelist", "heatfireratespeed",
            "heatfireratedamping", "firerate", "aimwalkspeedmult"}

    def add(key, label, x, y, d, text):
        out.append(Change(key, (1 if y > x else -1) * d, f"{verb(y > x, now)} {label}!", text))

    # fire rate: one number, or one per fire mode
    fa, fb = as_list(a.get("firerate")), as_list(b.get("firerate"))
    modes = [firemode_label(m) for m in as_list(b.get("firemodes") or [True])]
    ka, kb = a.get("heatfireratekick"), b.get("heatfireratekick")
    for i in range(max(len(fa), len(fb))):
        x = fa[i] if i < len(fa) else (fa[0] if fa else None)
        y = fb[i] if i < len(fb) else (fb[0] if fb else None)
        if x is None or y is None or abs(x - y) < 1e-6 or (i and (i >= len(modes) or len(fb) == 1)):
            continue
        lab = ("maximum fire rate" if (ka or 0) < 0 and (kb or 0) < 0 else "fire rate") if i == 0 else f"{modes[i].lower()} fire rate"
        add("firerate", lab, x, y, 1, f"{num(x)} -> {num(y)} RPM")
    if ka and not kb:
        out.append(Change("heat", 1 if ka < 0 else -1, f"No longer has a fire rate ramp{'down' if ka < 0 else 'up'}!"))
    elif kb and not ka:
        lim = b.get("heatfireratemin") if kb < 0 else b.get("heatfireratecap")
        out.append(Change("heat", -1 if kb < 0 else 1, f"Now has a fire rate ramp{'down' if kb < 0 else 'up'}!",
                          f"to {num(lim)} RPM" if lim else ""))
    elif ka != kb:
        out.append(Change("heat", 1 if kb > ka else -1, f"{verb(abs(kb) > abs(ka), now)} fire rate ramp{'down' if kb < 0 else 'up'} per shot!", f"{num(ka)} -> {num(kb)}"))
    if ka and kb:
        done -= {"heatfireratemin", "heatfireratecap", "heatfireratespeed", "heatfireratedamping", "heatfirerateignorelist"}
    # what a player actually walks at while aiming
    wa = (a.get("walkspeed") or 0) * (a.get("aimwalkspeedmult") or 0)
    wb = (b.get("walkspeed") or 0) * (b.get("aimwalkspeedmult") or 0)
    if wa and wb and abs(wa - wb) > 1e-6:
        add("aimwalk", "aiming walkspeed", wa, wb, 1, f"{num(round(wa, 2))} -> {num(round(wb, 2))}")
    for k, (label, kind, d, _g) in STATS.items():
        x, y = a.get(k), b.get(k)
        if k in done or x == y:
            continue
        if kind == "bool" and not x and not y:
            continue  # off and not set are the same thing
        if k in ("spread", "centerspread") and (not x or not y):
            if x or y:
                out.append(Change(k, 1, f"{'Removes' if now else 'No longer has'} {label}!", f"{num(x)} -> none") if x else
                           Change(k, -1, f"{'Adds' if now else 'Bullets now have'} random {label}!", f"none -> {num(y)}"))
        elif is_num(x) and is_num(y):
            if abs(x - y) < 1e-9:
                continue
            lab = "burst firerate cap" if k == "firecap" and any(m.startswith("BURST") for m in modes) else label
            if kind == "rpm" and k != "firecap":
                add(k, lab, x, y, d, f"{num(x)} -> {num(y)} RPM")
            else:
                f = kind if show(kind, x) != show(kind, y) else "num"
                add(k, lab, x, y, d, f"{show(f, x)} -> {show(f, y)}")
        elif kind == "modes":
            out.append(Change(k, 0, f"{'Changes' if now else 'Changed'} fire modes!", f"{modes_text(x)} -> {modes_text(y)}"))
        elif kind == "bool":
            out.append(Change(k, d if y else -d, f"{'Now' if y else 'No longer'}: {label}!"))
        else:
            out.append(Change(k, 0, f"{'Changes' if now else 'Changed'} {label}!", f"{show(kind, x)} -> {show(kind, y)}"))
    return out


def visual_keys(a, b):
    empty = (None, [], False)
    return sorted(k for k in set(a) | set(b) if k not in STATS and k not in NOT_STATS and a.get(k) != b.get(k)
                  and not (a.get(k) in empty and b.get(k) in empty))


# ------------------------------------------------------------------ animations
def reload_times(an, stats=None):
    """[tactical, empty] reload seconds; an alternate reload ("drum") plays its own animations."""
    stats = stats or {}
    pick = lambda alt, n: an.get(f"{alt}{n}") if alt and f"{alt}{n}" in an else an.get(n)
    return [anim_seconds(pick(stats.get("altreload") or "", "tacticalreload")),
            anim_seconds(pick(stats.get("altreloadlong") or "", "reload"))]


def reload_change(ra, rb, now=False):
    def two(r):
        return "/".join(dict.fromkeys(sec(x) for x in r if x is not None)) or "none"
    if two(ra) == two(rb) or not any(x is not None for x in ra) or not any(x is not None for x in rb):
        return []
    d = [y - x for x, y in zip(ra, rb) if x is not None and y is not None]
    mixed = any(v > 0.004 for v in d) and any(v < -0.004 for v in d)
    big = max(d, key=abs) if d else 0
    word = ("Changes" if now else "Changed") if mixed else verb(big > 0, now)
    return [Change("tacticalreload", 0 if mixed else -1 if big > 0 else 1, f"{word} reload time!", f"{two(ra)} -> {two(rb)}")]


def cfg_changes(x, y, now=False):
    """stat_changes between two compiled setups, plus the reload time an alternate reload (a drum) changes."""
    out = stat_changes(x.stats, y.stats, now)
    alt = lambda c: (c.stats.get("altreload"), c.stats.get("altreloadlong"))
    if alt(x) != alt(y):  # the same reload animations otherwise: anim_changes says what they did
        r = reload_change(reload_times(x.anims or {}, x.stats), reload_times(y.anims or {}, y.stats), now)
        if r:  # the times say it ("drum": 1.97s/2.39s -> 3.94s/4.48s); one as long just says it's another animation
            out = [c for c in out if c.key not in ("altreload", "altreloadlong")] + r
    return out


def anim_changes(a, b):
    """Reload and cycling times -> (changes, names of other changed animations)."""
    out, other = reload_change(reload_times(a), reload_times(b)), []
    for n in sorted(set(a) | set(b)):
        x, y = a.get(n), b.get(n)
        if n in ("tacticalreload", "reload") or x == y:
            continue
        m = re.fullmatch(r"(\w+?)(tacticalreload|reload)", n)
        label = ANIMS.get(n) or (f"{m[1]} reload time ({'tactical' if m[2] == 'tacticalreload' else 'empty'})" if m else None)
        x, y = anim_seconds(x), anim_seconds(y)
        if label and x is not None and y is not None and abs(x - y) > 0.004:
            out.append(Change("tacticalreload:" + n, -1 if y > x else 1, f"{verb(y > x)} {label}!", f"{sec(x)} -> {sec(y)}"))
        else:
            other.append(n)
    return out, other


# ------------------------------------------------------------------ recoil
def _spray(cfg, aiming):
    """A spray's climb (how far the average pattern drifts from aim) and spread (the
    random scatter around it), in studs at 50."""
    cfg = copy.copy(cfg)
    cfg.stats = {k: v for k, v in cfg.stats.items() if k not in ("spread", "centerspread", "pelletcount")}  # the recoil alone
    st = SimSettings(distance=50, aiming=aiming, runs=400, seed=20261, gravity=False, shots=min(20, max(1, int(cfg.stats.get("magsize") or 1))))
    r = simulate(cfg, st)
    p = r.impacts.reshape(r.impacts.shape[0], -1, 2) - np.array([0.0, r.target_cy])
    mid = np.nanmean(p, axis=0)
    rms = lambda v: float(np.sqrt(np.nanmean((v * v).sum(axis=-1))))
    return rms(mid), rms(p - mid)


def recoil_changes(ca, cb, now=False):
    """How the recoil differs, from simulated sprays of both (with everything but the
    recoil taken from the new version, so fire rate changes don't count)."""
    a, b = canonical(ca.recoil), canonical(cb.recoil)
    if a == b:
        return []
    groups = [g for g in a if a[g] != b[g]]
    aimed = any(g.startswith("aim") for g in groups)
    ca = copy.copy(ca)
    ca.stats, ca.pose, ca.anims = {**cb.stats, "recoil": ca.stats.get("recoil")}, cb.pose, cb.anims
    rel = {}
    for k, x, y in zip(("climb", "spread"), _spray(ca, aimed), _spray(cb, aimed)):
        # under a twentieth of a stud both ways: nothing anyone could notice
        rel[k] = 0.0 if max(x, y) < 0.05 else (y - x) / max(x, 0.05)
        if abs(rel[k]) < 0.015:
            rel[k] = 0.0
    pre = "" if aimed else "hipfire "
    if not any(rel.values()):
        what = "visual recoil" if all(re.search("Translation|CameraHead", g) for g in groups) else f"{pre}recoil"
        return [Change("recoil", 0, f"{'Adjusts' if now else 'Adjusted'} {what}!")]

    def say(what, r):
        size = "Slightly " if abs(r) < 0.12 else "Significantly " if abs(r) >= 0.35 else ""
        v = verb(r > 0, now)
        det = ", ".join(f"{k} {rel[k]:+.0%}" for k in rel if rel[k] and what in ("recoil", f"recoil {k}"))
        return Change("recoil", -1 if r > 0 else 1, f"{size}{v.lower() if size else v} {pre}{what}!", det)
    c, sp = rel["climb"], rel["spread"]
    if c and sp and (c > 0) == (sp > 0):
        return [say("recoil", max(c, sp, key=abs))]
    return [say(f"recoil {k}", r) for k, r in rel.items() if r]


PARTS = {"CameraBody": "camera", "Rotation": "rotation", "Translation": "translation", "CameraHead": "head camera"}
COLS = ("damping", "speed", "mean", "variance")


def recoil_lines(ca, cb, indent):
    """Every changed recoil number."""
    a, b = canonical(ca.recoil), canonical(cb.recoil)
    out = []
    for g in a:
        rec = g.endswith("Recovery")
        base = g[:-8] if rec else g
        name = f"{'aim' if base.startswith('aim') else 'hip'} {PARTS[base[3:]]}{' recovery' if rec else ''}"
        for ax in ("x", "y", "z"):
            x, y = a[g][ax], b[g][ax]
            if x == y:
                continue
            if rec:
                if x["delay"] != y["delay"]:
                    out.append(f"{name} {ax} delay: {num(x['delay'])} -> {num(y['delay'])}")
                x, y = x["layers"], y["layers"]
            for i in range(max(len(x), len(y))):
                p, q = (x[i] if i < len(x) else None), (y[i] if i < len(y) else None)
                if p is None or q is None:
                    out.append(f"{name} {ax}{i + 1}: {'added' if p is None else 'removed'} ({' / '.join(num(v) for v in (q or p))})")
                elif p != q:
                    out.append(f"{name} {ax}{i + 1}: " + ", ".join(f"{COLS[j]} {num(p[j])} -> {num(q[j])}" for j in range(len(p)) if p[j] != q[j]))
    return [["recoil", "\t" * indent + "· " + t] for t in out]


# ------------------------------------------------------------------ attachments
def mod_items(mods):
    """Attachment modifiers as {(type, path, extras): net value}; repeats combine as in game."""
    out = {}
    for t, lst in (mods or {}).items():
        for m in lst if isinstance(lst, list) else []:
            if not isinstance(m, dict):
                continue
            path = m.get("indexPath")
            path = tuple(tuple(p) if isinstance(p, list) else p for p in path) if isinstance(path, list) else (path,)
            extra = tuple((k, json.dumps(m[k], sort_keys=True)) for k in ("valueIndex", "indexList", "insertIndex", "removeIndex", "overrideIndex") if k in m)
            key, v = (t, path, extra), m.get("value")
            if t in ("relativeMultipliers", "tableRelativeMultipliers", "tableInserters", "tableRemovers", "adders"):
                out.setdefault(key, []).append(v)
            elif key in out and "Multipliers" in t and is_num(v) and is_num(out[key]):
                out[key] *= v
            else:
                out[key] = v
    for k, v in list(out.items()):
        if "elativeMultipliers" in k[0]:
            vs = [x for x in v if is_num(x)]
            out[k] = (1 + sum(x for x in vs if x > 0)) / (1 - sum(x for x in vs if x <= 0))
    return out


def pct(m):
    return "none" if m is None else f"{(m - 1) * 100:+.3g}%"


def shared_recoil(rec):
    """What an attachment several guns share does to their recoil, worded like a gun's
    recoil line. Read from its raw numbers ([damping, speed, mean, variance] per spring):
    the mean is the kick that makes the climb, the variance the spread; a smaller
    multiplier on them is less recoil. Damping, speed and recovery can go either way."""
    tup = lambda v: v if isinstance(v, tuple) else (v,)
    visual = lambda g: re.search("Translation|CameraHead", g)
    groups = [g for path, *_ in rec for g in tup(path[0])]
    if all(visual(g) for g in groups):
        return Change("recoil", 0, "Adjusts visual recoil!")
    aimed = any(g.startswith("aim") and not visual(g) for g in groups)
    pre = "" if aimed else "hipfire "
    moved, unknown = [], False  # (climb / spread, before, now): multipliers (1 = none), or set values
    for path, x, y, mul in rec:
        gs = [g for g in tup(path[0]) if not visual(g) and g.startswith("aim" if aimed else "hip")]
        if not gs:
            continue
        cols = tup(path[-1]) if len(path) >= 4 else ()
        if mul:
            p, q, setter = 1 if x is None else x, 1 if y is None else y, False
        elif is_num(x) and is_num(y) and x:
            p, q, setter = abs(x), abs(y), True
        else:
            p = None
        if p is None or p <= 0 or q < 0 or any(g.endswith("Recovery") for g in gs) or not cols or any(c not in (3, 4) for c in cols):
            unknown = True
            continue
        moved += [("climb" if c == 3 else "spread", p, q, setter) for c in cols if abs(q - p) > 1e-9]
    if unknown:
        return Change("recoil", 0, f"Adjusts {pre}recoil!")
    good, text = recoil_wording([(k, p, q) for k, p, q, _s in moved], pre, any(s for *_x, s in moved))
    return Change("recoil", good, text)


def recoil_wording(moved, pre="", plain=False):
    """[(climb / spread, before, now)] of an attachment's recoil multipliers (1 = none) ->
    (good, text), said against what it did before: "Now decreases recoil climb!",
    "Decreases recoil climb slightly more!", "No longer decreases recoil spread!".
    plain: set values, not multipliers (just which way the recoil went)."""
    ups = [q / p - 1 for _k, p, q in moved]
    if not ups or (any(v > 0 for v in ups) and any(v < 0 for v in ups)):
        return 0, f"Adjusts {pre}recoil!"
    up = ups[0] > 0
    kinds = list(dict.fromkeys(k for k, _p, _q in moved))
    what = f"{pre}recoil" if len(kinds) > 1 else f"{pre}recoil {kinds[0]}"
    big = max(abs(v) for v in ups)
    good = -1 if up else 1
    if plain:
        size = "Slightly " if big < 0.12 else "Significantly " if big >= 0.35 else ""
        v = verb(up, True)
        return good, f"{size}{v.lower() if size else v} {what}!"
    if all(abs(p - 1) < 1e-9 for _k, p, _q in moved):
        return good, f"Now {verb(up, True).lower()} {what}!"
    if all(abs(q - 1) < 1e-9 for _k, _p, q in moved):
        return good, f"No longer {verb(not up, True).lower()} {what}!"
    same = [(p > 1) == (q > 1) and abs(p - 1) > 1e-9 and abs(q - 1) > 1e-9 for _k, p, q in moved]
    sides = {p > 1 for _k, p, _q in moved}
    if all(same) and len(sides) == 1:
        more = all(abs(q - 1) > abs(p - 1) for _k, p, q in moved)
        less = all(abs(q - 1) < abs(p - 1) for _k, p, q in moved)
        if more or less:
            size = "slightly " if big < 0.12 else "a lot " if big >= 0.35 else ""
            return good, f"{verb(sides.pop(), True)} {what} {size}{'more' if more else 'less'}!"
    size = "Slightly " if big < 0.12 else "Significantly " if big >= 0.35 else ""
    v = verb(up, True)
    return good, f"{size}{v.lower() if size else v} {what}!"


def shared_lines(old, new):
    """Changes to an attachment several guns use: by what it does, not by gun."""
    a, b = mod_items((old or {}).get("mods")), mod_items((new or {}).get("mods"))
    out, raw, vis, rec = [], [], [], []
    for k in dict.fromkeys(list(a) + list(b)):
        x, y = a.get(k), b.get(k)
        if x == y or (is_num(x) and is_num(y) and abs(x - y) < 1e-9):
            continue
        t, path, extra = k
        mul = "ultipliers" in t
        keys = path[0] if isinstance(path[0], tuple) else (path[0],)
        if "recoil" in keys:
            rec.append((path[1:], x, y, mul))
            continue
        for key in keys:
            if key == "damageGraph":
                col = dict(extra).get("valueIndex", '"damage"').strip('"')
                label, d = {"distance": "range", "damage": "damage"}.get(col, "damage profile"), 1
            elif key in STATS:
                label, _kind, d, _g = STATS[key]
            else:
                vis.append(str(key))
                continue
            if mul:
                p, q = 1 if x is None else x, 1 if y is None else y
                if x is None:
                    text, det = f"Now {verb(q > 1, True).lower()} {label}!", pct(q)
                elif y is None or abs(q - 1) < 1e-9:
                    text, det = f"No longer {verb(p > 1, True).lower()} {label}!", f"{pct(p)} -> none"
                elif (p > 1) == (q > 1):
                    what = "change" if not d else "bonus" if (q > 1) == (d > 0) else "penalty"
                    text, det = f"{verb(abs(q - 1) > abs(p - 1))} {label} {what}!", f"{pct(p)} -> {pct(q)}"
                else:
                    text, det = f"Now {verb(q > 1, True).lower()} {label}!", f"{pct(p)} -> {pct(q)}"
                out.append(Change(key, (1 if q > p else -1) * d, text, det))
            elif is_num(x) and is_num(y):
                out.append(Change(key, (1 if y > x else -1) * d, f"{verb(y > x)} {label}!", f"{num(x)} -> {num(y)}"))
            elif key in ("spread", "centerspread") and (is_num(x) or is_num(y)) and not (x and y):
                # coloured like a gun's (stat_changes): random spread added is worse, gone is better
                out.append(Change(key, 1, f"No longer adds random {label}!", f"{num(x)} -> none") if x else
                           Change(key, -1, f"Now adds random {label}!", f"none -> {num(y)}"))
            else:
                sh = lambda v: num(v) if not isinstance(v, (dict, list)) else json.dumps(v)[:60]
                out.append(Change(key, 0, f"Changed {label}!", f"{sh(x)} -> {sh(y)}"))
    if rec:
        out.append(shared_recoil(rec))
        raw = shared_recoil_lines(rec)
    lines = [c.render() for c in ordered(out)]
    if vis:
        lines.append(["visual", line(SAME, f"Updated looks / sight! [{', '.join(dict.fromkeys(vis))}]")])
    return lines + raw


def recoil_part(g):
    """"aimCameraBodyRecovery" -> "aim camera recovery", as recoil_lines names them."""
    rec = g.endswith("Recovery")
    base = g[:-8] if rec else g
    part = PARTS.get(base[3:]) if base[:3] in ("aim", "hip") else None
    return f"{base[:3]} {part}{' recovery' if rec else ''}" if part else g


def shared_recoil_lines(rec):
    """An attachment's raw recoil multipliers, one line per spring like a gun's
    ("· aim camera x1: mean -10.7% -> -16.7%, variance none -> +5%")."""
    import itertools
    cells = {}
    for path, x, y, mul in rec:
        parts = [p if isinstance(p, tuple) else (p,) for p in path]
        for g, ax, i, c in itertools.product(*parts) if len(parts) == 4 else ():
            cells.setdefault((g, ax, i), {}).setdefault(c, []).append((x, y, mul))
        if len(parts) != 4:  # not one number of one spring: as the game has it
            where = ".".join("+".join(map(str, p)) for p in parts)
            cells.setdefault((where, None, None), {}).setdefault(None, []).append((x, y, mul))
    from .recoil_edit import GROUPS
    order = {g: n for n, g in enumerate(x for g in GROUPS for x in (g, g + "Recovery"))}
    out = []
    for (g, ax, i), cols in sorted(cells.items(), key=lambda kv: (order.get(kv[0][0], 99), str(kv[0][1]), kv[0][2] or 0)):
        said = []
        for c in sorted(cols, key=lambda c: (not isinstance(c, int), str(c) if not isinstance(c, int) else "", c if isinstance(c, int) else 0)):
            vs = cols[c]
            if all(m for *_, m in vs):  # multipliers on one number multiply
                net = lambda k: None if all(v[k] is None for v in vs) else math.prod(1 if v[k] is None else v[k] for v in vs)
                a, b = net(0), net(1)
                if a == b or (a is not None and b is not None and abs(a - b) < 1e-9):
                    continue
                f = pct
            else:
                a, b = vs[-1][0], vs[-1][1]
                f = lambda v: "none" if v is None else json.dumps(v)[:60]
            name = COLS[c - 1] if isinstance(c, int) and 1 <= c <= len(COLS) else "" if c is None else str(c)
            said.append(f"{name + ' ' if name else ''}{f(a)} -> {f(b)}")
        if said:
            where = g if ax is None else f"{recoil_part(g)} {ax}{i}"
            out.append(["recoil", f"\t· {where}: {', '.join(said)}"])
    return out


def one_line(t):
    return re.sub(r"\s+", " ", t or "").strip()


class Diff:
    def __init__(self, old: GameData, new: GameData):
        self.a, self.b = old, new
        # the new guns with the old attachments: tells what's the attachment's doing from what's
        # the gun's (h: all old; h2: only what's set per gun is old, for attachments several guns share)
        weapons = {w: ({**d, "attachments": old._raw_weapons[w]["attachments"]} if w in old._raw_weapons else d)
                   for w, d in new._raw_weapons.items()}
        self.h = GameData(raw={"weapons": weapons, "attachments": old._raw_attachments, "unlock": {}})
        self.h2 = GameData(raw={"weapons": weapons, "attachments": new._raw_attachments, "unlock": {}})
        self.users = {}
        for gd in (old, new):
            for w, d in gd._raw_weapons.items():
                for s in d["attachments"].values():
                    for n in s:
                        self.users.setdefault(n, {})[w] = 1
        self.misc = []

    def own(self, n):
        return len(self.users.get(n, ())) == 1

    def kills(self, n):
        """Kills an attachment several guns use needs by default, before and now."""
        return None if self.own(n) else (self.a._att_kills.get(n), self.b._att_kills.get(n))

    @staticmethod
    def gun_name(gd, w):
        return gd._raw_weapons[w]["data"].get("displayname") or w

    @staticmethod
    def att_name(gd, w, n):
        for s in SLOTS:
            e = gd._raw_weapons[w]["attachments"].get(s, {}).get(n)
            if isinstance(e, dict) and e.get("displayname"):
                return e["displayname"]
        return (gd._raw_attachments.get(n) or {}).get("displayname") or n

    # -------------------------------------------------------------- one attachment on one gun
    def new_attachment(self, w, slot, n):
        """What an attachment that's new in the game does on the new gun."""
        c0, c1 = self.b.compile(w, {}), self.b.compile(w, {slot: n})
        ch = cfg_changes(c0, c1, now=True) + recoil_changes(c0, c1, now=True)
        info = one_line((self.b._raw_attachments.get(n) or {}).get("info"))
        out = [["", tags(f"{CONV} {self.att_name(self.b, w, n).upper()}", True, self.b.is_test_attachment(w, slot, n))]]
        if info:
            out.append(["", line(SAME, info, indent=1)])
        out.append(["", line(SAME, f"{self.b.kill_req(w, slot, n)} kill requirement!", indent=1)])
        return out + [c.render(1) for c in ordered(ch)] + recoil_lines(c0, c1, 2)

    def attachment(self, w, slot, n):
        """Changes to an attachment, as they come out on this gun -> (lines, looks keys)."""
        a0, la = self.a.compile(w, {}), self.a.compile(w, {slot: n})
        b0, lb, lh = self.b.compile(w, {}), self.b.compile(w, {slot: n}), (self.h if self.own(n) else self.h2).compile(w, {slot: n})
        # what the attachment itself changes (rather than the gun under it), and what it changed / changes at all
        fam = lambda c: "damage" if c.key == "ranges" else c.key
        mine = {fam(c) for c in cfg_changes(lh, lb)}
        was, does = ({fam(c) for c in cfg_changes(x, y)} for x, y in ((a0, la), (b0, lb)))
        said = set()
        ch = []
        for c in cfg_changes(la, lb):
            if fam(c) not in mine:
                continue
            said.add(fam(c))
            word, _, rest = c.text.partition(" ")
            if word in ("Increased", "Decreased", "Changed"):
                if fam(c) not in was:
                    c.text = f"Now {word[:-1].lower()}s {rest}"
                elif fam(c) not in does:
                    c.text = f"No longer changes {rest}"
            ch.append(c)
        # it makes up for a change of the gun's, so the result is the same as before
        for c in cfg_changes(b0, lb, now=True):
            if fam(c) in mine - said - was:
                c.text = f"Now {c.text[0].lower()}{c.text[1:]}"
                ch.append(c)
        raw = []
        if canonical(lh.recoil) != canonical(lb.recoil):
            ch += recoil_changes(lh, lb)
            raw = recoil_lines(lh, lb, 2)
        return [c.render(1) for c in ordered(ch)] + raw, visual_keys(lh.stats, lb.stats)

    # -------------------------------------------------------------- one gun
    def gun(self, w):
        A, B = self.a._raw_weapons[w], self.b._raw_weapons[w]
        ca, cb = self.a.compile(w, {}), self.b.compile(w, {})
        head, looks, changes, blocks = [], [], [], []
        say = lambda t, *d: head.append(["", line(SAME, t, *d)])
        na, nb = self.gun_name(self.a, w), self.gun_name(self.b, w)
        if na != nb:
            say(f'Formerly named "{na}"')
            self.misc.append(["", line(SAME, f'{na} has been renamed to "{nb}"')])
        if A["class"] != B["class"]:
            say(f"Moved to {B['class'].lower()}!", f"{A['class'].lower()} -> {B['class'].lower()}")
        ra, rb = self.a.unlock_rank(w), self.b.unlock_rank(w)
        if ra is not None and rb is not None and ra != rb:
            changes.append(Change("rank", 1 if rb < ra else -1, f"{verb(rb > ra)} rank unlock!", f"{ra} -> {rb}"))
        elif ra != rb:
            say("Changed rank unlock!", f"{num(ra)} -> {num(rb)}")
        changes += cfg_changes(ca, cb)
        an, other = anim_changes(A.get("anims") or {}, B.get("anims") or {})
        changes += an + recoil_changes(ca, cb)
        if A["data"].get("description") != B["data"].get("description"):
            looks.append("Updated description!")
        # attachments
        added, removed, mounts, kills = {}, [], [], {}
        seen = set()  # one attachment in several slots (a rangefinder, a laser) is listed once
        for slot in SLOTS:
            x, y = A["attachments"].get(slot) or {}, B["attachments"].get(slot) or {}
            plus, minus = [n for n in y if n not in x], [n for n in x if n not in y]
            # one swapped for another: the new one goes in only this slot and the old one leaves only it
            # (a rangefinder added in Underbarrel and Other isn't a swap for the stock taken out of Other)
            moved = lambda n, P, Q: [s for s in SLOTS if n in (P["attachments"].get(s) or {}) and n not in (Q["attachments"].get(s) or {})]
            if (len(plus) == len(minus) == 1 and slot != "Ammo"
                    and moved(plus[0], B, A) == [slot] and moved(minus[0], A, B) == [slot]):
                say(f"Replaced {self.att_name(self.a, w, minus[0])} with {self.att_name(self.b, w, plus[0])}!")
                plus, minus = [], []
            for n in plus:
                if ("new", n) in seen:
                    continue
                seen.add(("new", n))
                if n not in self.a._raw_attachments and self.own(n):
                    blocks += self.new_attachment(w, slot, n)
                else:
                    # every slot it goes in now, and whether only super testers get it
                    slots = [s for s in SLOTS if n in (B["attachments"].get(s) or {}) and n not in (A["attachments"].get(s) or {})]
                    added[self.att_name(self.b, w, n)] = (slots, any(self.b.is_test_attachment(w, s, n) for s in slots))
            removed += [self.att_name(self.a, w, n) for n in minus]
            for n in y:
                if n not in x or ("kept", n) in seen:
                    continue
                seen.add(("kept", n))
                g0, g1 = self.a._raw_attachments.get(n) or {}, self.b._raw_attachments.get(n) or {}
                e0, e1 = x[n], y[n]
                name = self.att_name(self.b, w, n)
                k0, k1 = self.a.kill_req(w, slot, n), self.b.kill_req(w, slot, n)
                if k0 != k1 and (k0, k1) != self.kills(n):
                    kills.setdefault((k0, k1), []).append(name)
                own = self.own(n)
                body = None
                if e0.get("mods") != e1.get("mods") or (own and g0.get("mods") != g1.get("mods")):
                    body, vk = self.attachment(w, slot, n)
                if body:
                    blocks += [["", tags(f"{CONV} {name.upper()}", sup=self.b.is_test_attachment(w, slot, n))]] + body
                elif e0 != e1 or (own and g0 != g1):
                    mounts.append(name)
        removed, mounts = (list(dict.fromkeys(v)) for v in (removed, mounts))
        for n, (slots, sup) in added.items():
            changes.append(Change("added", 1, f"Added {n} attachment!", ", ".join(slots) + ("; supertester only" if sup else "")))
        if len(removed) > 6:
            changes.append(Change("removed", -1, f"Removed {len(removed)} attachments: {', '.join(removed)}"))
        else:
            changes += [Change("removed", -1, f'Removed "{n}"') for n in removed]
        for (k0, k1), names in kills.items():
            changes.append(Change("kills", 1 if k1 < k0 else -1, f"{verb(k1 > k0)} kill requirement of {', '.join(names)}!", f"{k0} -> {k1}"))
        # which attachments can't go together
        conf = lambda d: {tuple(p) for p in d["data"].get("attachmentConflict") or [] if isinstance(p, list) and len(p) == 2}
        for p in sorted(conf(B) - conf(A)):
            say(f"{self.att_name(self.b, w, p[0])} and {self.att_name(self.b, w, p[1])} can no longer be used together!")
        for p in sorted(conf(A) - conf(B)):
            say(f"{self.att_name(self.a, w, p[0])} and {self.att_name(self.a, w, p[1])} can now be used together!")
        vis = visual_keys(ca.stats, cb.stats)
        if vis:
            looks.append(f"Updated model / looks! [{', '.join(vis)}]")
        if other:
            looks.append(f"Updated animations! [{', '.join(other)}]")
        if mounts:
            names = list(dict.fromkeys(mounts))
            looks.append(f"Adjusted how {len(names)} attachments look or mount!" if len(names) > 8 else f"Adjusted how attachments look or mount! [{', '.join(names)}]")
        return (head + [["visual", line(SAME, t)] for t in looks] + [c.render() for c in ordered(changes)]
                + recoil_lines(ca, cb, 1) + blocks)

    def new_gun(self, w):
        gd, d = self.b, self.b._raw_weapons[w]
        s, an = gd.compile(w, {}).stats, d.get("anims") or {}
        out = [["", f"{STAR} New gun!"]]
        if d["data"].get("description"):
            out.append(["", line(SAME, one_line(d["data"]["description"]))])
        if gd.unlock_rank(w) is not None:
            out.append(["", line(SAME, f"Unlocks at rank {gd.unlock_rank(w)}!")])
        rows = [("Damage", profile(points(s.get("damageGraph")))),
                ("Multipliers", f"head {mult(s.get('multhead') or 1)}, torso {mult(s.get('multtorso') or 1)}, limb {mult(s.get('multlimb') or 1)}"),
                ("Fire modes", modes_text(s.get("firemodes") or [True])),
                ("Fire rate", " / ".join(num(v) for v in as_list(s.get("firerate"))) + " RPM"),
                ("Ammo", f"{s.get('ammotype')}, {num(s.get('magsize'))} + {num(s.get('sparerounds'))}"),
                ("Reload time", "/".join(dict.fromkeys(sec(anim_seconds(an[n])) for n in ("tacticalreload", "reload") if n in an)))]
        for k in ("pelletcount", "spread", "centerspread", "penetrationdepth", "suppression", "bulletspeed", "walkspeed", "aimspeed",
                  "unaimspeed", "equipspeed", "unequipspeed", "sprintspeed", "unsprintspeed"):
            if s.get(k) not in (None, False):
                rows.append((STATS[k][0].capitalize(), num(s[k])))
        for k, v in rows:
            if v:
                t = f"{SAME} {k}:"
                out.append(["", t + "\t" * max(1, math.ceil((32 - width(t)) / 8)) + v])
        seen = set()
        for slot in SLOTS:
            es, tuned = d["attachments"].get(slot) or {}, {}
            for n, e in es.items():
                if n in seen:
                    continue
                seen.add(n)
                if n not in self.a._raw_attachments and self.own(n):
                    out += self.new_attachment(w, slot, n)
                elif isinstance(e, dict) and e.get("mods"):
                    body = self.tuned_attachment(w, slot, n)
                    if body:
                        tuned.setdefault(tuple(map(tuple, body)), []).append(n)
            # many doing the same (every optic takes the MK18 MJOLNIR's hip spread away): one block
            for body, ns in tuned.items():
                body = [list(l) for l in body]
                if len(ns) > 3:
                    what = {"Optics": "optic"}.get(slot, f"{slot.lower()} attachment")
                    head = f"ANY {what}" if len(ns) == len(es) else f"{len(ns)} {what}s"
                    out += [["", f"{CONV} {head.upper()}"]] + body
                else:
                    for n in ns:
                        out += [["", tags(f"{CONV} {self.att_name(self.b, w, n).upper()}", sup=self.b.is_test_attachment(w, slot, n))]] + body
        return out

    def tuned_attachment(self, w, slot, n):
        """A shared attachment the new gun sets up for itself (a drum for its extended magazine): what that does on it."""
        # only the stats the gun's own settings for it touch (not how sights look, nor what the
        # attachment does on every gun)
        mods = self.b._raw_weapons[w]["attachments"][slot][n].get("mods") or {}
        keys = {m["indexPath"][0] for ms in mods.values() for m in ms if m.get("indexPath")}
        sight = {k for k, v in STATS.items() if v[3] == SIGHT}
        # another firing animation counts only by the fire rate it sets (the SSG-410's Chainsaw Grip
        # bolts with "aim", as long as its own: nothing to say)
        want = {k for k in keys if k in STATS and k not in sight and k != "onfireanim"}
        if keys & {"altreload", "altreloadlong"}:
            want.add("tacticalreload")
        if "onfireanim" in keys:
            want.add("firerate")
        if keys & {"damageGraph", "ranges"}:
            want |= {"damage", "ranges"}
        c0, c1 = self.b.compile(w, {}), self.b.compile(w, {slot: n})
        ch = [c for c in cfg_changes(c0, c1, now=True) if c.key in want]
        raw = []
        if "recoil" in keys and canonical(c0.recoil) != canonical(c1.recoil):
            ch += recoil_changes(c0, c1, now=True)
            raw = recoil_lines(c0, c1, 2)
        return [c.render(1) for c in ordered(ch)] + raw if ch else []

    # -------------------------------------------------------------- everything
    def touched(self, w):
        A, B = self.a._raw_weapons[w], self.b._raw_weapons[w]
        if A != B or self.a.unlock_rank(w) != self.b.unlock_rank(w):
            return True
        for slot, es in B["attachments"].items():
            for n in es:
                if self.own(n) and self.a._raw_attachments.get(n) != self.b._raw_attachments.get(n):
                    return True
                if n in (A["attachments"].get(slot) or {}) and (self.a.kill_req(w, slot, n), self.b.kill_req(w, slot, n)) not in (
                        self.kills(n), (self.b.kill_req(w, slot, n),) * 2):
                    return True
        return False

    def run(self):
        by_class = {}
        for w in sorted(set(self.a._raw_weapons) | set(self.b._raw_weapons)):
            gd = self.b if w in self.b._raw_weapons else self.a
            name = self.gun_name(gd, w).upper()
            sup = w in self.b._raw_weapons and self.b.is_test_weapon(w)
            if w not in self.a._raw_weapons:
                ls, name = self.new_gun(w), tags(name, True, sup)
            elif w not in self.b._raw_weapons:
                ls = [["", line(DOWN, "Removed from the game!")]]
            else:
                ls = self.gun(w) if self.touched(w) else []
            if ls and w in self.a._raw_weapons:
                name = tags(name, sup=sup)
            if ls:
                by_class.setdefault(gd._raw_weapons[w]["class"], []).append((gd.rank_key(w), name, ls))
        order = list(SECTION_ORDER) + [c for c in CLASS_ORDER if c not in SECTION_ORDER]
        sections = [{"title": SECTION_NAMES.get(c, c),
                     "entries": [{"name": n, "lines": ls} for _k, n, ls in sorted(by_class[c], key=lambda e: e[0])]}
                    for c in sorted(by_class, key=lambda c: (order.index(c) if c in order else len(order), c))]
        atts = [e for e in map(self.shared_attachment, set(self.a._raw_attachments) | set(self.b._raw_attachments)) if e]
        if atts:
            sections.append({"title": "ATTACHMENTS", "entries": sorted(atts, key=lambda e: e["name"])})
        return {"sections": sections, "misc": self.misc, "old": {"date": self.a.meta.get("exportedAt")}, "new": {"date": self.b.meta.get("exportedAt")}}

    def shared_attachment(self, n):
        x, y = self.a._raw_attachments.get(n), self.b._raw_attachments.get(n)
        us = list(self.users.get(n, ()))
        k0, k1 = self.a._att_kills.get(n), self.b._att_kills.get(n)
        moved = x is not None and y is not None and k0 is not None and k1 is not None and k0 != k1
        if (x == y and not moved) or not us or self.own(n):  # one gun's own attachment is listed with the gun
            return None
        names = [self.gun_name(self.b if w in self.b._raw_weapons else self.a, w) for w in us]
        title = ((y or x).get("displayname") or n).upper() + (f" ({' / '.join(names)})" if len(names) <= 4 else "")
        if y is None:
            return {"name": title, "lines": [["", line(DOWN, "Removed from the game!")]]}
        ls = []
        f1 = (y or {}).get("fields") or {}
        sup = bool(f1.get("supertest") or f1.get("admin"))
        if x is None:
            ls.append(["", line(UP, "Added!")])
            x = {}
        else:
            if (x.get("displayname") or n) != (y.get("displayname") or n):
                ls.append(["", line(SAME, f'Formerly named "{x.get("displayname") or n}"')])
            if x.get("category") != y.get("category"):
                ls.append(["", line(SAME, "Changed category!", f"{num(x.get('category'))} -> {num(y.get('category'))}")])
            if x.get("info") != y.get("info"):
                ls.append(["visual", line(SAME, "Updated description!")])
            if x.get("fields") != y.get("fields"):
                ls.append(["visual", line(SAME, "Adjusted model / mounting!")])
        if moved:
            ls.append(["", line(UP if k1 < k0 else DOWN, f"{verb(k1 > k0)} kill requirement!", f"{k0} -> {k1}")])
        ls += shared_lines(x, y)
        raw = [l for l in ls if l[0] == "recoil"]
        ls = [l for l in ls if l[0] != "recoil"]
        ls.sort(key=lambda l: [SAME, UP, DOWN].index(l[1][0]))
        return {"name": tags(title, x == {}, sup), "lines": ls + raw} if ls else None


def changelog(old: GameData, new: GameData):
    return Diff(old, new).run()


def changelog_for_sources():
    """Live game -> test place, from the data files."""
    from .gamedata import source_paths
    paths = [source_paths(s)[0] for s in ("prod", "test")]
    for p, what, bat in zip(paths, ("live", "test place"), ("UpdateProd.bat", "UpdateTest.bat")):
        if not p.exists():
            raise ValueError(f"There's no {what} data yet. Run {bat} first.")
    return changelog(GameData(paths[0]), GameData(paths[1]))
