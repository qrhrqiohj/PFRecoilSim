"""What every gun stat is called, how it's shown, and which way is better: used by the
Gun stats tab (view / edit) and the live / test changelog (diff.py).

One row per stat: key -> (label, kind, direction, group)
  label      lower case, as the changelog says it ("Increased <label>!")
  kind       num, mult (x1.4), rpm, sec, bool, text, modes, rates, graph, list
  direction  1 more is better, -1 less is better, 0 neither (shown as a neutral change)
  group      heading in the Gun stats tab
"""
from __future__ import annotations

DAMAGE, FIRING, AMMO, ACC, HANDLING, MOVE, SWAY, SIGHT, RELOAD, OTHER = (
    "Damage", "Firing", "Magazine & bullets", "Spread & hip fire", "Handling", "Movement", "Sway & stability",
    "Sight & zoom", "Reload & animation", "Everything else")
GROUPS = (DAMAGE, FIRING, AMMO, ACC, HANDLING, MOVE, SWAY, SIGHT, RELOAD, OTHER)

STATS = {
    "damageGraph": ("damage profile", "graph", 1, DAMAGE),
    "multhead": ("head multi", "mult", 1, DAMAGE),
    "multtorso": ("torso multi", "mult", 1, DAMAGE),
    "multlimb": ("limb multi", "mult", 1, DAMAGE),
    "pelletcount": ("pellet count", "num", 1, DAMAGE),
    "penetrationdepth": ("penetration", "num", 1, DAMAGE),
    "suppression": ("suppression", "num", 1, DAMAGE),

    "firerate": ("fire rate", "rates", 1, FIRING),
    "firemodes": ("fire modes", "modes", 0, FIRING),
    "variablefirerate": ("separate fire rate per mode", "bool", 0, FIRING),
    "aimedfirerate": ("aimed fire rate", "rpm", 1, FIRING),
    "burstfirerate": ("burst fire rate", "rpm", 1, FIRING),
    "firecap": ("fire rate cap", "rpm", 1, FIRING),
    "forcecap": ("forced fire rate cap", "bool", 0, FIRING),
    "burstlock": ("burst lock", "bool", 0, FIRING),
    "burstcam": ("burst cam", "bool", 0, FIRING),
    "autoburst": ("auto burst length", "num", 0, FIRING),
    "heatfireratekick": ("fire rate ramp per shot", "num", 0, FIRING),
    "heatfireratemin": ("minimum fire rate", "rpm", 1, FIRING),
    "heatfireratecap": ("maximum ramped fire rate", "rpm", 1, FIRING),
    "heatfireratespeed": ("fire rate ramp speed", "num", 0, FIRING),
    "heatfireratedamping": ("fire rate ramp damping", "num", 0, FIRING),
    "heatfirerateignorelist": ("modes without fire rate ramp", "list", 0, FIRING),
    "firedelay": ("fire delay", "sec", -1, FIRING),
    "doubleactiondelay": ("double action delay", "sec", -1, FIRING),
    "recoildelay": ("recoil delay", "sec", 0, FIRING),
    "firemodestability": ("stability per fire mode", "list", 1, FIRING),
    "loosefiring": ("loose firing", "bool", 0, FIRING),
    "doublebarrel": ("double barrel", "bool", 0, FIRING),
    "requirechamber": ("cycles between shots", "bool", 0, FIRING),
    "straightpull": ("straight pull", "bool", 1, FIRING),

    "ammotype": ("ammo type", "text", 0, AMMO),
    "magsize": ("magazine size", "num", 1, AMMO),
    "sparerounds": ("ammo reserve", "num", 1, AMMO),
    "chamber": ("chambered rounds", "list", 0, AMMO),
    "bulletspeed": ("muzzle velocity", "num", 1, AMMO),
    "bulletaccel": ("bullet acceleration", "num", 0, AMMO),
    "minexitvelocity": ("minimum exit velocity", "num", 0, AMMO),
    "hideflash": ("hidden muzzle flash", "bool", 1, AMMO),
    "pingsize0": ("minimum radar ping size", "num", -1, AMMO),
    "pingsize1": ("maximum radar ping size", "num", -1, AMMO),

    "spread": ("spread", "num", -1, ACC),
    "centerspread": ("center spread", "num", -1, ACC),
    "choke": ("choke", "bool", 0, ACC),
    "xbias": ("horizontal spread shape", "num", 0, ACC),
    "ybias": ("vertical spread shape", "num", 0, ACC),
    "hipfirespread": ("hipfire spread", "num", -1, ACC),
    "hipfirespreadrecover": ("hipfire spread recovery", "num", 1, ACC),
    "hipfirestability": ("hipfire stability", "num", 1, ACC),
    "crosssize": ("crosshair size", "num", -1, ACC),
    "crossexpansion": ("crosshair expansion", "num", -1, ACC),
    "crossspeed": ("crosshair speed", "num", 1, ACC),
    "crossdamper": ("crosshair damping", "num", 0, ACC),

    "aimspeed": ("aiming speed", "num", 1, HANDLING),
    "unaimspeed": ("unaiming speed", "num", 1, HANDLING),
    "equipspeed": ("equip speed", "num", 1, HANDLING),
    "unequipspeed": ("unequip speed", "num", 1, HANDLING),
    "equiptime": ("equip time", "sec", -1, HANDLING),
    "unequiptime": ("unequip time", "sec", -1, HANDLING),
    "equipdamping": ("equip damping", "num", 0, HANDLING),
    "unequipdamping": ("unequip damping", "num", 0, HANDLING),
    "sprintspeed": ("sprint transition speed", "num", 1, HANDLING),
    "unsprintspeed": ("unsprint transition speed", "num", 1, HANDLING),
    "sprintdamping": ("sprint damping", "num", 0, HANDLING),
    "unsprintdamping": ("unsprint damping", "num", 0, HANDLING),
    "magnifyspeed": ("zoom in speed", "num", 1, HANDLING),
    "unmagnifyspeed": ("zoom out speed", "num", 1, HANDLING),
    "pullout": ("pull-out animation", "bool", 0, HANDLING),
    "singlepullout": ("single pull-out", "bool", 0, HANDLING),
    "zoompullout": ("zooms out while cycling", "bool", 0, HANDLING),

    "walkspeed": ("walkspeed", "num", 1, MOVE),
    "aimwalkspeedmult": ("aiming walkspeed multi", "mult", 1, MOVE),
    "altaimwalkspeedmult": ("alternate aiming walkspeed multi", "mult", 1, MOVE),

    "idleswayamphipmult": ("idle sway (hip)", "mult", -1, SWAY),
    "idleswayampaimmult": ("idle sway (aimed)", "mult", -1, SWAY),
    "idleswaycyclespeed": ("idle sway speed", "num", -1, SWAY),
    "walkswayamphipmult": ("walking sway (hip)", "mult", -1, SWAY),
    "walkswayampaimmult": ("walking sway (aimed)", "mult", -1, SWAY),
    "walkswayrothipmult": ("walking sway rotation (hip)", "mult", -1, SWAY),
    "walkswayrotaimmult": ("walking sway rotation (aimed)", "mult", -1, SWAY),
    "swayamp": ("scope sway", "num", -1, SWAY),
    "swayspeed": ("scope sway speed", "num", -1, SWAY),
    "steadyspeed": ("steady speed", "num", 0, SWAY),
    "breathspeed": ("breath use", "num", -1, SWAY),
    "recoverspeed": ("breath recovery", "num", 1, SWAY),
    "standswayampmult": ("standing scope sway", "mult", -1, SWAY),
    "standswayspeedmult": ("standing scope sway speed", "mult", -1, SWAY),
    "standsteadyspeed": ("standing steady speed", "num", 0, SWAY),
    "hasnoscopebonus": ("no-scope bonus", "bool", 1, SWAY),
    "aimkickmult": ("aimed kick multi", "mult", 0, SWAY),
    "aimswingmod": ("aimed swing multi", "mult", 0, SWAY),

    "zoom": ("zoom", "mult", 0, SIGHT),
    "prezoom": ("zoom before the scope", "mult", 0, SIGHT),
    "altzoom": ("alternate sight zoom", "mult", 0, SIGHT),
    "blackscope": ("black scope", "bool", 0, SIGHT),
    "scopesize": ("scope size", "num", 0, SIGHT),
    "aimzdist": ("sight distance", "num", 0, SIGHT),
    "centermark": ("center mark", "bool", 0, SIGHT),
    "altcentermark": ("alternate center mark", "bool", 0, SIGHT),
    "restrictedads": ("restricted aiming", "bool", -1, SIGHT),

    "bolttime": ("bolt time", "sec", 0, RELOAD),
    "boltlock": ("bolt locks open", "bool", 0, RELOAD),
    "magfeed": ("magazine fed", "bool", 0, RELOAD),
    "uniquereload": ("unique reload", "bool", 0, RELOAD),
    "forcereload": ("forced reload", "bool", 0, RELOAD),
    "forceonfire": ("forced firing animation", "bool", 0, RELOAD),
    "onfirearmstay": ("arms stay while firing", "bool", 0, RELOAD),
    "onfireanim": ("firing animation", "text", 0, RELOAD),
    "altreload": ("alternate reload", "text", 0, RELOAD),
    "altreloadlong": ("alternate long reload", "text", 0, RELOAD),
    "caselessammo": ("caseless ammo", "bool", 0, RELOAD),
    "chambered": ("starts chambered", "bool", 0, RELOAD),
}

# not shown as stats: the Recoil tab's table, names, what the changelog words on its own
NOT_STATS = {"recoil", "name", "displayname", "description", "attachmentConflict"}
# animations whose length is a stat of its own (the changelog and the Gun stats tab)
ANIMS = {
    "tacticalreload": "tactical reload time", "reload": "empty reload time", "onfire": "cycling time",
    "initstage": "reload start time", "reloadstage": "reload time per round", "endstage": "reload end time",
    "pullbolt": "bolt pull time", "selector": "fire mode switch time",
}


def anim_seconds(a):
    """How long one of the game's animations takes: its steps at its speed, and the return."""
    if not a:
        return None
    return a.get("ds", 0) * (a.get("ts") or 0.5) + (0.5 if a.get("rt") is None else a["rt"])
