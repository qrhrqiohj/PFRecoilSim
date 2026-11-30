"""Gun stats in the game's own text format (the weapon editor's export):

    gunData.magsize = 14
    gunData.firemodes = {"BINARY", 2}
    gunData.mainoffset = cf(0.65, -1, -1.3)*angles(0*deg, 0*deg, 0*deg)

Values inside RecoilSim are the game data's JSON form ({"__cf": [...]}, {"__v3": [...]}).
"""
from __future__ import annotations

import math
import re

from .stat_edit import LIMITS, clean, editable
from .statdefs import NOT_STATS, OTHER, STATS

# the order the game's export has them in; anything else follows
ORDER = """type suppression shelloffset shelldirection firesoundid firepitch firevolume magsize sparerounds chamber firerate variablefirerate firemodes boltlock
weldexception firecap forcecap aimedfirerate burstfirerate pelletcount spread centerspread crosssize crossexpansion crossspeed
crossdamper hipfirespread hipfirestability hipfirespreadrecover damageGraph multhead multtorso multlimb bulletspeed
penetrationdepth aimwalkspeedmult walkspeed zoom walkswayamphipmult walkswayampaimmult walkswayrothipmult walkswayrotaimmult
idleswaycyclespeed idleswayamphipmult idleswayampaimmult simpleswayparameters mainoffset aimoffset sprintoffset equipoffset
proneoffset larmoffset larmaimoffset larmsprintoffset larmequip rarmoffset rarmaimoffset rarmsprintoffset rarmequip boltoffset bolttime aimspeed unaimspeed sprintspeed unsprintspeed magnifyspeed unmagnifyspeed equipspeed unequipspeed equiptime
unequiptime ammotype""".split()


# The game's importer refuses stats without these, and RecoilSim's data only has them from
# the next update on (tools/compact_export.py, EDITOR_KEYS). Until then these stand in: the
# FIVE-0's. They only change arms, sound and sway.
STAND_IN = """
gunData.firesoundid = "rbxassetid://17286162019"
gunData.firepitch = 1
gunData.firevolume = 1
gunData.simpleswayparameters = {
	posDamping = v3(0.75, 0.55, 0.75);
	posSpeed = v3(10, 10, 20);
	angDamping = v3(0.75, 0.75, 0.75);
	angSpeed = v3(13, 13, 13);
	posImpToPosImpMult = 1;
	posImpToAngImpMult = 1;
	angImpToPosImpMult = 1;
	angImpToAngImpMult = 1;
	posVelToPosTargMult = 1;
	posVelToAngTargMult = 1;
	angVelToPosTargMult = 1;
	angVelToAngTargMult = 1;
}
gunData.larmoffset = cf(-0.45, -0.25, -0.4)*angles(110*deg, -5*deg, 25*deg)
gunData.larmaimoffset = cf(-0.32, -0.15, -0.41)*angles(103*deg, -1*deg, 17*deg)
gunData.larmsprintoffset = cf(-0.43, -0.18, -0.3)*angles(110*deg, -6*deg, 21*deg)
gunData.larmequip = cf(-0.2, -0.3, 0.4)*angles(90*deg, 0*deg, 10*deg)
gunData.rarmoffset = cf(0.18, -0.25, 0.9)*angles(95*deg, 0*deg, -5*deg)
gunData.rarmaimoffset = cf(0.3, -0.3, 0.6)*angles(103*deg, 0*deg, -16*deg)
gunData.rarmsprintoffset = cf(-0.05, -0.15, 0.84)*angles(95*deg, -1*deg, 4*deg)
gunData.rarmequip = cf(0.1, -0.3, 0.8)*angles(90*deg, 0*deg, 0*deg)
"""


# ------------------------------------------------------------------ writing
def _n(v):
    if isinstance(v, float) and math.isinf(v):
        return "math.huge" if v > 0 else "-math.huge"
    return f"{v:.10g}" if not float(v).is_integer() else str(int(v))


def _angle(rad):
    d = round(math.degrees(rad), 2)
    return f"{_n(0 if d == 0 else d)}*deg"


def _lua(v, ind=0):
    if v is None or v == "__nil":
        return "nil"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return _n(v)
    if isinstance(v, str):
        return '"' + v.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'
    pad = "\t" * (ind + 1)
    if isinstance(v, list):
        if all(not isinstance(x, (list, dict)) for x in v):
            return "{" + ", ".join(_lua(x) for x in v) + "}"
        return "{\n" + "".join(f"{pad}{_inline(x, ind + 1)};\n" for x in v) + "\t" * ind + "}"
    if not v or v.get("__empty"):
        return "{}"
    if "__cf" in v:
        x, y, z, r00, r01, r02, _r10, _r11, r12, _r20, _r21, r22 = v["__cf"]
        rx, ry, rz = math.atan2(-r12, r22), math.asin(max(-1.0, min(1.0, r02))), math.atan2(-r01, r00)
        if max(abs(p - q) for p, q in zip(_angles(rx, ry, rz)[3:], v["__cf"][3:])) > 1e-3:
            return f"cf({', '.join(map(_n, v['__cf']))})"  # not a rotation: can't be written as angles
        return f"cf({_n(x)}, {_n(y)}, {_n(z)})*angles({_angle(rx)}, {_angle(ry)}, {_angle(rz)})"
    for k, f in (("__v3", "v3"), ("__v2", "v2"), ("__c3", "Color3.new")):
        if k in v:
            return f"{f}({', '.join(_n(round(x, 6)) for x in v[k])})"
    return "{\n" + "".join(f"{pad}{_key(k)} = {_lua(x, ind + 1)};\n" for k, x in v.items() if not _func(x)) + "\t" * ind + "}"


def _func(x):
    return isinstance(x, dict) and "__func" in x


def _key(k):
    if re.fullmatch(r"#-?\d+", k):
        return f"[{k[1:]}]"
    return k if re.fullmatch(r"[A-Za-z_]\w*", k) else f'[{_lua(k)}]'


def _inline(v, ind):
    """A small table on one line, like the damage graph's points."""
    if isinstance(v, dict) and v and all(not isinstance(x, (dict, list)) for x in v.values()):
        keys = sorted(v, key=lambda k: (k != "distance", k))
        return "{" + "; ".join(f"{_key(k)} = {_lua(v[k])}" for k in keys) + "}"
    return _lua(v, ind)


def to_lua(gd, weapon, extra=None):
    """The gun's stats (with its edits, before attachments) as text, and which of the
    values in it only stand in for the gun's own. `extra`: values RecoilSim doesn't use
    that came in with imported stats; they go back out as they were."""
    raw = gd._raw_weapons[weapon]
    extra = {k: v for k, v in (extra or {}).items() if isinstance(k, str) and re.fullmatch(r"[A-Za-z_]\w*", k)
             and k not in raw["data"] and k not in STATS} if isinstance(extra, dict) else {}
    known = {**(raw.get("editor") or {}), **extra}
    fill = {k: v for k, v in from_lua(STAND_IN)[0].items() if k not in known}
    vals = {**raw["data"], **fill, **known}
    for k, v in (gd.stat_overrides.get(weapon) or {}).items():
        if not k.startswith("@"):
            vals[k] = v
    keys = [k for k in ORDER if k in vals] + sorted(k for k in vals if k not in ORDER)
    return "\n".join(f"gunData.{k} = {_lua(vals[k])}" for k in keys
                     if k not in NOT_STATS and vals[k] is not None and not _func(vals[k])) + "\n", list(fill)


# ------------------------------------------------------------------ reading
_TOKEN = re.compile(r"""\s+|--\[\[.*?\]\]|--[^\n]*
 |(?P<str>"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|\[\[.*?\]\])
 |(?P<num>0[xX][0-9a-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)
 |(?P<name>[A-Za-z_]\w*)|(?P<op>\.\.\.|\.\.|==|~=|<=|>=|.)""", re.S | re.X)


class _Bad(ValueError):
    pass


class _CF(list):
    pass


def _mul(a, b):
    ra, rb = a[3:], b[3:]
    p = [a[i] + sum(ra[3 * i + k] * b[k] for k in range(3)) for i in range(3)]
    return _CF(p + [sum(ra[3 * i + k] * rb[3 * k + j] for k in range(3)) for i in range(3) for j in range(3)])


def _angles(x, y, z):
    cx, sx, cy, sy, cz, sz = math.cos(x), math.sin(x), math.cos(y), math.sin(y), math.cos(z), math.sin(z)
    return _CF([0, 0, 0, cy * cz, -cy * sz, sy, cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy,
                sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy])


_CONST = {"deg": math.pi / 180, "pi": math.pi, "math.pi": math.pi, "math.huge": math.inf, "huge": math.inf,
          "true": True, "false": False, "nil": None, "CFrame.identity": _CF([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])}


class _Reader:
    def __init__(self, text):
        self.t = []
        for m in _TOKEN.finditer(text):
            if m.lastgroup:
                self.t.append((m.lastgroup, m[m.lastgroup]))
        self.t += [("end", "")] * 4
        self.i = 0

    def peek(self, v):
        return self.t[self.i][1] == v and self.t[self.i][0] in ("op", "name")

    def take(self, v):
        if not self.peek(v):
            raise _Bad(f"expected {v} near {self.t[self.i][1] or 'the end'}")
        self.i += 1

    def expr(self):
        a = self.term()
        while self.peek("+") or self.peek("-"):
            op, b = self.t[self.i][1], None
            self.i += 1
            b = self.term()
            if isinstance(a, _CF) and isinstance(b, dict) and "__v3" in b:
                a = _CF([a[k] + (b["__v3"][k] if op == "+" else -b["__v3"][k]) for k in range(3)] + a[3:])
            else:
                a = self.num(a) + (self.num(b) if op == "+" else -self.num(b))
        return a

    def term(self):
        a = self.unary()
        while self.peek("*") or self.peek("/"):
            op = self.t[self.i][1]
            self.i += 1
            b = self.unary()
            if op == "*" and isinstance(a, _CF) and isinstance(b, _CF):
                a = _mul(a, b)
            elif op == "*":
                a = self.num(a) * self.num(b)
            else:
                if not self.num(b):
                    raise _Bad("division by zero")
                a = self.num(a) / self.num(b)
        return a

    @staticmethod
    def num(v):
        if isinstance(v, bool) or not isinstance(v, (int, float)):
            raise _Bad("expected a number")
        return v

    def unary(self):
        if self.peek("-"):
            self.i += 1
            return -self.num(self.unary())
        return self.atom()

    def args(self):
        self.take("(")
        out = []
        while not self.peek(")"):
            out.append(self.expr())
            if not self.peek(")"):
                self.take(",")
        self.take(")")
        return out

    def atom(self):
        kind, v = self.t[self.i]
        if kind == "num":
            self.i += 1
            return int(v, 16) if v[:2] in ("0x", "0X") else int(v) if v.isdigit() else float(v)
        if kind == "str":
            self.i += 1
            if v[0] == "[":
                return v[2:-2]
            return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m[1], m[1]), v[1:-1])
        if v == "(" and kind == "op":
            self.i += 1
            a = self.expr()
            self.take(")")
            return a
        if v == "{" and kind == "op":
            return self.table()
        if kind != "name":
            raise _Bad(f"unexpected {v or 'end'}")
        self.i += 1
        while self.peek(".") and self.t[self.i + 1][0] == "name":
            v += "." + self.t[self.i + 1][1]
            self.i += 2
        if not self.peek("("):
            if v in _CONST:
                c = _CONST[v]
                return _CF(c) if isinstance(c, _CF) else c
            raise _Bad(f"{v} isn't known here")
        a = self.args()
        if v == "math.rad" and len(a) == 1:
            return math.radians(self.num(a[0]))
        a = [self.num(x) for x in a]
        if v in ("cf", "CFrame.new"):
            if len(a) == 12:
                return _CF(a)
            if len(a) in (0, 3):
                return _CF((a or [0, 0, 0]) + [1, 0, 0, 0, 1, 0, 0, 0, 1])
        if v in ("angles", "CFrame.Angles", "CFrame.fromEulerAnglesXYZ", "CFrame.fromEulerAngles") and len(a) == 3:
            return _angles(*a)
        for names, key, n in ((("v3", "Vector3.new"), "__v3", 3), (("v2", "Vector2.new"), "__v2", 2), (("Color3.new",), "__c3", 3)):
            if v in names and len(a) <= n:
                return {key: a + [0] * (n - len(a))}
        if v in ("Color3.fromRGB", "rgb") and len(a) == 3:
            return {"__c3": [x / 255 for x in a]}
        raise _Bad(f"{v}(...) isn't known here")

    def table(self):
        self.take("{")
        arr, keyed = [], {}
        while not self.peek("}"):
            if self.peek("["):
                self.i += 1
                k = self.expr()
                self.take("]")
                self.take("=")
                v = self.expr()
                keyed[f"#{int(k)}" if isinstance(k, (int, float)) and not isinstance(k, bool) else str(k)] = v
            elif self.t[self.i][0] == "name" and self.t[self.i + 1] == ("op", "="):
                k = self.t[self.i][1]
                self.i += 2
                keyed[k] = self.expr()
            else:
                arr.append(self.expr())
            if not self.peek("}"):
                if not (self.peek(",") or self.peek(";")):
                    raise _Bad("expected , or ; in a table")
                self.i += 1
        self.take("}")
        if not keyed:
            return arr if arr else {"__empty": True}
        # [1] = ..., [2] = ... is a list like any other
        keyed = {**{f"#{i + 1}": v for i, v in enumerate(arr)}, **keyed}
        if set(keyed) == {f"#{i + 1}" for i in range(len(keyed))}:
            return [keyed[f"#{i + 1}"] for i in range(len(keyed))]
        return keyed


def _json(v):
    if isinstance(v, _CF):
        return {"__cf": [round(x, 5) + 0.0 for x in v]}
    if isinstance(v, dict):
        return {k: _json(x) for k, x in v.items()}
    if isinstance(v, list):
        return [_json(x) for x in v]
    return v


def _same(a, b, tol=1e-6):
    """Equal but for how the text rounds (angles to a hundredth of a degree)."""
    if isinstance(a, bool) or isinstance(b, bool):
        return a is b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(a - b) <= tol * max(1.0, abs(a))
    if isinstance(a, dict) and isinstance(b, dict):
        return set(a) == set(b) and all(_same(a[k], b[k], 5e-4 if k in ("__cf", "__v3", "__c3") else tol) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(_same(x, y, tol) for x, y in zip(a, b))
    return a == b


def from_lua(text):
    """{stat: value}, names that couldn't be read, and whether recoil was in there."""
    r = _Reader(str(text)[:400000])
    out, bad, recoil = {}, [], False
    while r.t[r.i][0] != "end":
        # gunData.name = ...   or   gunData["name"] = ...
        a = r.t[r.i:r.i + 5]
        a += [("end", "")] * (5 - len(a))
        name = None
        if a[0] == ("name", "gunData") and a[1] == ("op", ".") and a[2][0] == "name":
            name, at = a[2][1], r.i + 3
        elif a[0] == ("name", "gunData") and a[1] == ("op", "[") and a[2][0] == "str" and a[3] == ("op", "]"):
            name, at = a[2][1][1:-1], r.i + 4
        if name == "recoil":
            recoil = True
        if name is None or name == "recoil" or r.t[at] != ("op", "="):
            r.i += 1
            continue
        r.i = at + 1
        try:
            out[name] = _json(r.expr())
        except (_Bad, OverflowError, RecursionError):
            bad.append(name)
    return out, bad, recoil


def read(gd, weapon, text):
    """Text -> {"set": {stat: checked value}, "same": stats that are the game's own,
    "ignored": ones RecoilSim doesn't use, "extra": those with
    their values (for exporting them again), "bad": ["name: why"], "recoil": bool}."""
    vals, unread, recoil = from_lua(text)
    if not vals and not unread:
        raise ValueError("no gunData.<stat> = ... lines found" + (" (recoil goes in the Recoil tab)" if recoil else ""))
    data = gd._raw_weapons[weapon]["data"]
    res = {"set": {}, "same": [], "ignored": [], "extra": {}, "bad": [f"{n}: couldn't be read" for n in unread], "recoil": recoil}
    for k, v in vals.items():
        if not editable(gd, weapon, k):
            res["ignored"].append(k)
            if k not in NOT_STATS and v is not None:
                res["extra"][k] = v
            continue
        game = data.get(k)
        if _same(v, game) or (v is None and game is None) or (isinstance(game, list) and not game and v == {"__empty": True}):
            res["same"].append(k)
            continue
        try:
            res["set"][k] = clean(k, v, game)
        except ValueError as e:
            res["bad"].append(f"{k}: {e}")
    return res


def blank(gd, weapon):
    """An edit that empties the gun: numbers as low as the simulator takes them,
    multipliers 1, everything optional off. Looks, positions and animations stay."""
    data = gd._raw_weapons[weapon]["data"]
    out = {}
    for k, (_label, kind, _d, group) in STATS.items():
        v = data.get(k)
        if v is None or group == OTHER:
            continue
        low = LIMITS.get(k, (0, 0))[0]
        new = {"graph": [{"damage": 0, "distance": 0}], "modes": [True], "rates": low, "mult": 1, "text": "", "bool": False,
               "list": None, "num": low, "rpm": None, "sec": 0}[kind]
        if k in ("pelletcount", "spread", "centerspread", "xbias", "ybias", "autoburst") or k.startswith("heatfirerate"):
            new = None
        if k == "chamber":
            new = False if isinstance(v, bool) else 0
        try:
            new = clean(k, new, v)
        except ValueError:
            continue
        if new != v or isinstance(new, bool) != isinstance(v, bool):
            out[k] = new
    return out
