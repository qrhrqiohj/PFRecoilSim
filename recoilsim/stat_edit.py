"""Editable gun stats (the Gun stats tab).

An edit is {key: value}: the gun's own stat, before attachments (they still apply on
top, as in game). Values are written like the game data's JSON; None takes the stat
away. Keys starting with "@" are animation lengths in seconds ("@reload").
"""
from __future__ import annotations

import math

from .statdefs import ANIMS, GROUPS, NOT_STATS, OTHER, RELOAD, STATS, anim_seconds

# smallest and largest value the simulator can work with (others: anything finite)
LIMITS = {"firerate": (1, 100000), "burstfirerate": (1, 100000), "aimedfirerate": (1, 100000), "firecap": (1, 100000),
          "heatfireratemin": (1, 100000), "heatfireratecap": (1, 100000),
          "magsize": (1, 1000), "sparerounds": (0, 100000), "pelletcount": (1, 100), "bulletspeed": (1, 1000000),
          "penetrationdepth": (0, 10000), "autoburst": (0, 100), "multhead": (0, 1000), "multtorso": (0, 1000), "multlimb": (0, 1000),
          "spread": (0, 10), "centerspread": (0, 10), "hipfirespread": (0, 10), "firedelay": (0, 60), "recoildelay": (0, 60),
          "doubleactiondelay": (0, 60), "aimspeed": (0.01, 10000), "zoom": (0.01, 1000), "walkspeed": (0, 10000)}
WHOLE = {"magsize", "sparerounds", "pelletcount", "autoburst"}


def _number(key, v):
    if isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v):
        raise ValueError("it has to be a number")
    lo, hi = LIMITS.get(key, (-1e9, 1e9))
    if not lo <= v <= hi:
        raise ValueError(f"it has to be between {lo:g} and {hi:g}")
    return int(round(v)) if key in WHOLE else v


def _like(v, game):
    """Is a free-form value built the same way as the game's?"""
    if isinstance(game, dict):
        special = [k for k in ("__cf", "__v3", "__c3", "__v2") if k in game]
        if special:
            k = special[0]
            return isinstance(v, dict) and list(v) == [k] and isinstance(v[k], list) and len(v[k]) == len(game[k]) and all(
                isinstance(x, (int, float)) and not isinstance(x, bool) and math.isfinite(x) for x in v[k])
        return isinstance(v, (dict, list))
    if isinstance(game, list):
        return isinstance(v, list) or v == {"__empty": True}
    if isinstance(game, bool):
        return isinstance(v, (bool, dict))
    if isinstance(game, (int, float)):
        return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)
    return isinstance(v, type(game))


def clean(key, v, game):
    """A checked value for one stat (ValueError says what's wrong with it)."""
    if v is not None and v == game and isinstance(v, bool) == isinstance(game, bool):
        return game  # what the game has is always fine
    if key.startswith("@"):
        if not 0.05 <= _number(key, v) <= 120:
            raise ValueError("it has to be between 0.05 and 120 seconds")
        return float(v)
    if v is None:
        if key in ("damageGraph", "firerate", "firemodes", "magsize", "bulletspeed"):
            raise ValueError("the gun can't do without it")
        return None
    kind = STATS[key][1] if key in STATS else None
    if kind == "graph":
        pts = []
        for p in v if isinstance(v, list) else []:
            if not isinstance(p, dict):
                raise ValueError("every point needs a damage and a range")
            d, r = _number("d", p.get("damage")), _number("r", p.get("distance"))
            if d < 0 or r < 0 or d > 100000 or r > 100000:
                raise ValueError("damage and range have to be between 0 and 100000")
            pts.append({"damage": d, "distance": r})
        if not 1 <= len(pts) <= 30:
            raise ValueError("it needs 1 to 30 points")
        return sorted(pts, key=lambda p: p["distance"])
    if kind == "modes":
        if not isinstance(v, list) or not 1 <= len(v) <= 8:
            raise ValueError("it needs 1 to 8 fire modes")
        for m in v:
            if not (m is True or (isinstance(m, int) and not isinstance(m, bool) and 1 <= m <= 100) or (isinstance(m, str) and 0 < len(m) <= 20)):
                raise ValueError("a mode is AUTO, SEMI, BURST n or the game's name for it")
        return v
    if kind == "rates":
        if isinstance(v, list):
            if not 1 <= len(v) <= 8:
                raise ValueError("it needs 1 to 8 rates")
            return [_number(key, x) for x in v]
        return _number(key, v)
    if kind == "bool":
        if isinstance(v, bool) or (game is not None and _like(v, game)):
            return v
        raise ValueError("it's on or off")
    if kind == "text":
        if not isinstance(v, str) or len(v) > 120:
            raise ValueError("it has to be text")
        return v
    if kind == "list":
        ok = lambda x: isinstance(x, (bool, str)) or (isinstance(x, (int, float)) and math.isfinite(x))
        if (isinstance(v, list) and len(v) <= 16 and all(map(ok, v))) or ok(v):
            return v
        raise ValueError("it has to be a list of values")
    if kind:  # num, mult, rpm, sec
        if isinstance(game, (bool, str)) and type(v) is type(game):
            return v
        return _number(key, v)
    if game is None or not _like(v, game):
        raise ValueError("it has to look like the game's value")
    return v


def game_value(gd, weapon, key):
    w = gd._raw_weapons[weapon]
    return anim_seconds((w.get("anims") or {}).get(key[1:])) if key.startswith("@") else w["data"].get(key)


def editable(gd, weapon, key):
    if not isinstance(key, str) or key in NOT_STATS:
        return False
    w = gd._raw_weapons[weapon]
    return key[1:] in (w.get("anims") or {}) if key.startswith("@") else key in STATS or key in w["data"]


def sanitize(gd, weapon, edit):
    """The usable part of an edit from the page: checked, and only what differs from the game."""
    out = {}
    for k, v in edit.items() if isinstance(edit, dict) else ():
        if not editable(gd, weapon, k):
            continue
        game = game_value(gd, weapon, k)
        try:
            v = clean(k, v, game)
        except ValueError:
            continue
        if v != game or isinstance(v, bool) != isinstance(game, bool):
            out[k] = v
    return out


def apply(base, anims, edit, from_json):
    """(stats, animations) of a gun with an edit put in; the originals stay as they are."""
    base, anims = dict(base), dict(anims or {})
    for k, v in edit.items():
        if k.startswith("@"):
            a = dict(anims[k[1:]])
            rt = 0.5 if a.get("rt") is None else a["rt"]
            if v <= rt + 0.02:  # shorter than its return: that shrinks as well
                rt = a["rt"] = v / 2
            if a.get("ds"):
                a["ts"] = (v - rt) / a["ds"]
            anims[k[1:]] = a
        elif v is None:
            base.pop(k, None)
        else:
            base[k] = from_json(v)
    return base, anims


def table(gd, weapon, attachments):
    """Every stat of a gun for the Gun stats tab: the game's value, the edited one, and
    what it comes to with the attachments on."""
    raw = gd._raw_weapons[weapon]
    edit = gd.stat_overrides.get(weapon) or {}
    cfg, bare = gd.compile(weapon, attachments), gd.compile(weapon, {})
    data = raw["data"]
    rows = {g: [] for g in GROUPS}
    unset = []

    def add(group, key, label, kind, game, value, final, plain):
        rows[group].append({"key": key, "label": label, "kind": kind, "game": game, "value": value, "edited": key in edit,
                            "final": final if final != plain else None, "changed": final != plain})

    for k, (label, kind, _d, group) in STATS.items():
        game, value = data.get(k), edit[k] if k in edit else data.get(k)
        if k == "multlimb" and game is None and k not in edit:
            value = game = 1  # every gun's, unless it says otherwise
        final, plain = cfg.stats.get(k), bare.stats.get(k)
        if game is None and value is None and final is None:
            unset.append({"key": k, "label": label, "kind": kind, "group": group})
            continue
        add(group, k, label, kind, game, value, final, plain)
    for k in sorted(data):
        if k not in STATS and k not in NOT_STATS:
            add(OTHER, k, k, "json", data[k], edit.get(k, data[k]), cfg.stats.get(k), bare.stats.get(k))
    for n, a in sorted((raw.get("anims") or {}).items(), key=lambda x: (x[0] not in ANIMS, list(ANIMS).index(x[0]) if x[0] in ANIMS else 0, x[0])):
        t = anim_seconds(a)
        if t:
            key = "@" + n
            add(RELOAD if n in ANIMS else OTHER, key, ANIMS.get(n) or f"{n} animation", "sec", t, edit.get(key, t), None, None)
    return {"weapon": weapon, "edited": len(edit), "groups": [{"name": g, "rows": rows[g]} for g in GROUPS if rows[g]],
            "unset": unset, "firemodes": cfg.stats.get("firemodes"), "conversion": cfg.displayname if cfg.displayname != bare.displayname else None}

