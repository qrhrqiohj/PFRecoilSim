"""Which guns the tier list scores: every gun in the live data (test guns left out), plus every
attachment that turns a gun into a different gun, scored as its own entry with that attachment
locked on. Writes docs/tierlist/variants.json.

    python docs/tierlist/variants.py

An attachment is its own gun when it is:
* in the game's "Conversions" category (new calibre / ammo family, e.g. 6.5 Grendel, .50 BMG);
* a BARS barrel (AK-12 / AK103 / AK105 into the AK-107 / 109 family);
* outside the ammo slot and changes the calibre or pellet count (the Can Cannon's barrels);
* outside the ammo slot and adds full-auto to a gun without it (Gyrojet, FIVE-0, HCAR open bolt),
  or a marksman barrel that makes an automatic semi-only (the MK12 SPR's).
Ordinary ammo (hollow point, armour piercing, slugs ...), burst / semi trigger groups and the like
are just part of a setup, so the search picks them when they help. A gun's other variant
attachments are left out of each entry, so the standard gun can't quietly become a conversion.
"""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent))
from recoilsim.gamedata import GameData  # noqa: E402

CORE = ["ammotype", "pelletcount", "firemodes"]


def auto(stats):
    return any(x is True for x in (stats.get("firemodes") or []))


def main():
    gd = GameData()
    W, A = gd._raw_weapons, gd._raw_attachments
    out = []
    for wn in gd.weapon_names():
        if gd.is_test_weapon(wn):
            continue
        base = gd.compile(wn, {}).stats
        found = []
        for slot, atts in W[wn]["attachments"].items():
            for an in atts:
                if gd.is_test_attachment(wn, slot, an):
                    continue
                cat = (A.get(an) or {}).get("category")
                why = None
                if cat == "Conversions":
                    why = "conversion"
                elif "BARS Barrel" in an:
                    why = "bars"
                elif slot != "Ammo":
                    try:
                        st = gd.compile(wn, {slot: an}).stats
                    except Exception:
                        continue
                    if st.get("ammotype") != base.get("ammotype") or st.get("pelletcount") != base.get("pelletcount"):
                        why = "calibre"
                    elif (auto(st) and not auto(base)) or (an == "Long Barrel (DMR)" and auto(base) and not auto(st)):
                        why = "fire mode"
                if why:
                    disp = (A.get(an) or {}).get("displayname") or an
                    found.append((slot, an, disp))
        name = W[wn]["data"].get("displayname") or W[wn]["data"].get("name") or wn
        allv = [[s, a] for s, a, _ in found]
        out.append({"id": wn, "weapon": wn, "class": W[wn]["class"], "name": name, "lock": None, "exclude": allv})
        for s, a, disp in found:
            out.append({"id": f"{wn} | {disp}", "weapon": wn, "class": W[wn]["class"], "name": f"{name} ({disp})",
                        "lock": [s, a], "exclude": [x for x in allv if x != [s, a]]})
    (HERE / "variants.json").write_text(json.dumps(out, indent=0))
    print(f"{len(out)} entries, {sum(1 for o in out if not o['lock'])} guns")


if __name__ == "__main__":
    main()
