"""Turns the tier list runs (crates/recoilsim-core/examples/tierlist.rs) into tiers, roles and
robustness numbers, and writes them into docs/tierlist/index.html (page.html with the data in it).

    python docs/tierlist/analyse.py <search.json> <rescore.json>

Also writes docs/tierlist/setups.csv: every gun's best setup and scores.
"""
import csv
import json
import math
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SECONDARY = {"PISTOLS", "MACHINE PISTOLS", "REVOLVERS", "OTHER"}
TIERS = ["S", "A", "B", "C", "D", "F"]


BANDS = [1.75, 0.75, -0.25, -1.25, -2.5]  # robust z-scores where S / A / B / C / D start
SCALE = {}


def scale(rows, key):
    """The median and robust spread (1.4826 x median absolute deviation) of a score over every gun."""
    xs = sorted(r[key] for r in rows)
    med = xs[len(xs) // 2]
    mad = sorted(abs(x - med) for x in xs)[len(xs) // 2] * 1.4826
    SCALE[key] = (med, mad)


def tiers(rows, key="combat"):
    """The same tiers in every list: how far a score sits above or below the median gun, in robust
    standard deviations (median absolute deviations), so a few joke guns at the bottom can't stretch
    the scale the way they stretch a mean and standard deviation."""
    med, mad = SCALE[key]
    out = {}
    for r in rows:
        z = (r[key] - med) / mad
        out[r["id"]] = next((TIERS[i] for i, b in enumerate(BANDS) if z >= b), TIERS[-1])
    return out


def kmeans(X, k, seed=0, restarts=20):
    rnd = random.Random(seed)
    best = None
    for _ in range(restarts):
        cents = [X[rnd.randrange(len(X))]]
        while len(cents) < k:  # k-means++
            d = [min(sum((a - b) ** 2 for a, b in zip(x, c)) for c in cents) for x in X]
            tot = sum(d)
            r, acc = rnd.random() * tot, 0.0
            for x, di in zip(X, d):
                acc += di
                if acc >= r:
                    cents.append(x)
                    break
        for _ in range(100):
            lab = [min(range(k), key=lambda c: sum((a - b) ** 2 for a, b in zip(x, cents[c]))) for x in X]
            new = []
            for c in range(k):
                m = [x for x, l in zip(X, lab) if l == c]
                new.append([sum(col) / len(m) for col in zip(*m)] if m else cents[c])
            if new == cents:
                break
            cents = new
        sse = sum(sum((a - b) ** 2 for a, b in zip(x, cents[l])) for x, l in zip(X, lab))
        if best is None or sse < best[0]:
            best = (sse, lab, cents)
    return best


def silhouette(X, lab):
    k = max(lab) + 1
    dist = lambda a, b: math.sqrt(sum((x - y) ** 2 for x, y in zip(a, b)))
    s = []
    for i, x in enumerate(X):
        own = [dist(x, y) for j, y in enumerate(X) if lab[j] == lab[i] and j != i]
        if not own:
            continue
        a = sum(own) / len(own)
        b = min((sum(dist(x, y) for j, y in enumerate(X) if lab[j] == c) / max(1, lab.count(c)) for c in range(k) if c != lab[i] and lab.count(c)), default=0)
        s.append((b - a) / max(a, b) if max(a, b) > 0 else 0)
    return sum(s) / len(s)


def main():
    search = json.loads(Path(sys.argv[1]).read_text())
    rescore = json.loads(Path(sys.argv[2]).read_text())
    dists, weights = search["dists"], search["weights"]
    rows = search["rows"]
    for r in rows:
        r["slot"] = "Secondary" if r["class"] in SECONDARY else "Primary"
    # robustness: rank among all under every alternative model
    models = [m for m in rescore if m != "base"]
    ranks = {r["id"]: [] for r in rows}
    sens_rank = {r["id"]: {} for r in rows}
    for m in models:
        sc = rescore[m]
        order = sorted((i for i in sc if i in ranks), key=lambda i: -sc[i]["combat"])
        for pos, i in enumerate(order):
            ranks[i].append(pos + 1)
            sens_rank[i][m] = pos + 1
    for pos, r in enumerate(sorted(rows, key=lambda r: -r["combat"])):
        ranks[r["id"]].append(pos + 1)
    for r in rows:
        rk = sorted(ranks[r["id"]])
        r["rank_range"] = [rk[0], rk[-1]]
        r["rank_median"] = rk[len(rk) // 2]
        r["sensitivity"] = {m: rescore[m][r["id"]]["combat"] for m in models if r["id"] in rescore[m]}
        r["sens_rank"] = sens_rank[r["id"]]
    rows.sort(key=lambda r: -r["combat"])
    for i, r in enumerate(rows):
        r["rank"] = i + 1
    # roles: guns grouped by the shape of their strength over distance
    # strength at each distance compared with the average gun there, then centred on the gun's
    # own average: only where it's relatively strong is left
    col = [sum(r["per_distance"][d] for r in rows) / len(rows) for d in range(len(dists))]
    X = []
    for r in rows:
        rel = [p - c for p, c in zip(r["per_distance"], col)]
        m = sum(rel) / len(rel)
        X.append([x - m for x in rel])
    trials = {}
    for k in range(3, 8):
        sse, lab, cents = kmeans(X, k)
        trials[k] = (silhouette(X, lab), lab, cents)
    k = max(trials, key=lambda k: trials[k][0])
    sil, lab, cents = trials[k]
    roles = []
    for c in range(k):
        prof = cents[c]
        peak = max(range(len(prof)), key=lambda i: prof[i])
        members = [r for r, l in zip(rows, lab) if l == c]
        roles.append({"id": c, "profile": prof, "peak": dists[peak], "n": len(members)})
    # name them by where they peak and how steeply they fall away
    roles.sort(key=lambda x: (x["peak"], -x["profile"][0]))
    names = name_roles(roles, dists)
    remap = {ro["id"]: i for i, ro in enumerate(roles)}
    for i, ro in enumerate(roles):
        ro["name"], ro["about"] = names[i]
        ro["id"] = i
    for r, l in zip(rows, lab):
        r["role"] = remap[l]
    # class x role table
    classes = sorted({r["class"] for r in rows})
    table = {c: [sum(1 for r in rows if r["class"] == c and r["role"] == ro["id"]) for ro in roles] for c in classes}
    # tiers per list
    lists = {}
    for key in ("combat", "push", "hold", "stream", "close", "mid", "long"):
        scale(rows, key)

    def add(name, group, members):
        t = tiers(members)
        lists[name] = {"group": group, "ids": [r["id"] for r in members], "tiers": t}

    add("Every gun", "Overall", rows)
    add("Primaries", "Overall", [r for r in rows if r["slot"] == "Primary"])
    add("Secondaries", "Overall", [r for r in rows if r["slot"] == "Secondary"])
    for c in classes:
        add(c, "Game class", [r for r in rows if r["class"] == c])
    for ro in roles:
        add(ro["name"], "Role", [r for r in rows if r["role"] == ro["id"]])
    for band, label in (("push", "Pushing"), ("hold", "Holding an angle"), ("stream", "Streams of enemies (spawn traps, objectives)")):
        members = sorted(rows, key=lambda r: -r[band])
        lists[label] = {"group": "Playstyle", "ids": [r["id"] for r in members], "tiers": tiers(members, key=band), "key": band}
    for band, label in (("close", "Close range (10-40 studs)"), ("mid", "Mid range (25-110 studs)"), ("long", "Long range (60-300 studs)")):
        members = sorted(rows, key=lambda r: -r[band])
        t = tiers(members, key=band)
        lists[label] = {"group": "Range", "ids": [r["id"] for r in members], "tiers": t, "key": band}
    # conversions vs their base gun
    by_gun = {}
    for r in rows:
        by_gun.setdefault(r["weapon"], []).append(r)
    conv = []
    for w, rs in by_gun.items():
        b = next((r for r in rs if not r["lock"]), None)
        for r in rs:
            if r["lock"] and b:
                conv.append({"id": r["id"], "base": b["id"], "delta": r["combat"] - b["combat"]})
    out = {
        "dists": dists, "weights": weights, "model": search["model"], "rows": rows, "lists": lists,
        "roles": roles, "role_k": k, "role_silhouette": sil, "role_trials": {k: v[0] for k, v in trials.items()},
        "class_role": table, "models": models, "conversions": conv, "median": SCALE["combat"][0],
    }
    write_csv(rows)
    write_texts(out)
    page = (HERE / "page.html").read_text(encoding="utf-8")
    data = json.dumps(out, separators=(",", ":")).replace("</", "<\\/")
    (HERE / "index.html").write_text(page.replace("__DATA__", data), encoding="utf-8", newline="\n")
    print(f"{len(rows)} rows; roles k={k} (silhouette {sil:.3f}; tried {', '.join(f'{k}: {v[0]:.3f}' for k, v in trials.items())})")
    for ro in roles:
        print(f"  role {ro['name']}: {ro['n']} guns, peak {ro['peak']}, profile {' '.join(f'{p:+.2f}' for p in ro['profile'])}")
    for r in rows[:25]:
        print(f"{r['rank']:3d} {r['combat']:.3f} {r['id']:34s} {r['class']:15s} ranks {r['rank_range']} role {roles[r['role']]['name']}")
    if len(sys.argv) > 3:
        Path(sys.argv[3]).write_text(json.dumps(out))


def write_texts(out):
    import gzip
    import statistics
    rows, dists, weights = out["rows"], out["dists"], out["weights"]
    meta = json.load(gzip.open(HERE.parent.parent / "data" / "game_data.json.gz", "rt", encoding="utf-8"))
    when = meta.get("exportedAt", "")[:10]
    n_base = sum(1 for r in rows if not r["lock"])
    n_conv = len(rows) - n_base
    top = rows[0]
    prim = next(r for r in rows if r["slot"] == "Primary")
    sec = next(r for r in rows if r["slot"] == "Secondary")
    out["intro"] = (
        f"Every gun in the live game ({n_base} guns, plus {n_conv} conversions and variant barrels / trigger groups that "
        f"turn a gun into something else), each with the attachment setup that does best with it, simulated shot by shot "
        f"with RecoilSim's engine (game data from {when}). The number on each gun is how many kills it gets per life, on "
        f"average, against equally good players using the rest of the game (the median gun: {out['median']:.2f}). Best "
        f"overall: <b>{esc(top['name'])}</b> ({top['combat']:.2f}); best primary: <b>{esc(prim['name'])}</b>; best "
        f"secondary: <b>{esc(sec['name'])}</b> ({sec['combat']:.2f}). <b>Every gun's full setup</b> is in the "
        f"<i>Best setups table</i> (the switch above the list), in each gun's panel, and in the CSV download.")
    wt = ", ".join(f"{d:g} studs {100 * w:.0f}%" for d, w in zip(dists, weights))
    out["method"] = f"""
<details open><summary>What the number means</summary>
<p>A gun's score is how many kills it gets per life. A life is a string of fights: you meet an enemy, and whoever
kills first wins. If you win, the next enemy comes: sometimes straight away (you turn to them with whatever is left in
the magazine), sometimes two at once, sometimes one who hasn't seen you yet, sometimes after a gap (you spend some
rounds, then reload if there's time; if you're low and there isn't, you start anyway and may get caught mid-reload).
Run dry mid-fight and you reload there and then, which usually loses the fight. So the score counts time to kill,
accuracy, recoil, handling, penetration, magazine size and reload speed together, each as much as it decides
fights.</p>
<p>The enemies are the whole game: every primary at its own best setup, each gun counted once, and as good a player
as you. Distances are drawn with these weights: {wt}; the Range lists use only close (10-40), mid (25-110) or long
(60-300 studs).</p>
<p>Three situations, all in the score:</p>
<ul>
<li><b>Pushing</b> (50%): both of you see each other at once, you aim down sights first (half the aim time on average)
and walking speed helps. 30% of the time another enemy is right behind the first; otherwise a gap of 1.5 s plus 4 s on
average.</li>
<li><b>Holding an angle</b> (30%): you're already aimed at about the right spot (half the flick), the enemy reacts
0.1 s late, half the time another enemy follows straight away, and the gaps are half as long.</li>
<li><b>Streams of enemies</b> (20%): spawn traps, holding a flag or a choke point. You're aimed in, 60% of enemies
come straight after the last kill and the rest within about 1.5 s, so there's rarely time for a full reload. This is
where a big magazine pays.</li>
</ul>
<p>In all three, 45% of fresh enemies haven't seen you (a flank, or busy with a teammate) and start 0.7 s late; of
the rest, a quarter bring a second enemy at the same time, who starts shooting 0.3 s after the first. The Playstyle
lists rank each situation alone.</p></details>
<details><summary>What one fight counts</summary>
<p>Each fight is simulated hundreds of times with the game's own numbers: recoil springs, spread, pellets, damage
falloff, head / torso / limb multipliers, fire rate (frame by frame, at 60 FPS), bullet speed and the magazine. On
top of that, a human player:</p>
<ul>
<li><b>Aims at the chest</b>, not the middle of the torso, as people do: a shot a little high is a headshot, a wide
one an arm. So kills that mix head, torso and limb hits count for what they're worth (a gun that kills with one head
and one limb, or two torso and a head, gets those kills when they happen).</li>
<li><b>Recoil</b>: the hand knows the gun's pull and holds down 90% of its average climb, give or take 10% from fight
to fight, but needs about 0.1 s to get going from the first shot. So the first kicks of a spray, and the whole of a
fast burst, are only partly held, and a hard-kicking gun is less consistent. The random part of recoil can't be pulled
down at all.</li>
<li><b>Aim error</b>, set for a real player on a strafing target rather than a perfect one: at the start of a fight the
crosshair is off by about 2 studs + 3°, settling over about 0.15 s; a strafing target adds about 0.8 studs per shot and
unsteadiness 0.16°; and the whole fight's aim is off by about 0.5 studs. Misses cost a semi-automatic or a burst more
time than an automatic, which just keeps firing.</li>
<li><b>Scope zoom</b>: more magnification steadies the aim in angle (at range) but makes a flick or a strafing target
up close harder (×(zoom / 1.5)^0.4 each way).</li>
<li><b>Bullet drop and lead</b>: per fight, the hold-over misses by up to 15% of the drop and the lead by 35% of how
far a target strafing at 12 studs/s moves while the bullet flies.</li>
<li><b>Fire mode</b>: at each distance the gun uses its best mode. Automatics may tap-fire (300 rpm) from 40 studs,
or fire short bursts (4 rounds, then 0.15 s to settle) from 60 studs;
semi-automatics and bursts are clicked at up to 480 rpm and may wait 0.15 s for a steadier first shot. A held
automatic keeps firing 0.15 s past the kill. A switch (the G Switch, the Five-seveN's full auto) can't be stopped once
the trigger is pulled, so it empties the magazine every fight.</li>
<li><b>Walls</b>: a quarter of fights are through cover a bullet can go through, with walls needing this much
penetration: 0.5 (15%), 1.0 (20%), 1.2 (35%), 1.5 (10%), 2.0 (15%), 3.0 (5%). If only one side's gun gets through,
that side wins 80% of the time; the share of enemies who can shoot back through it comes from the field. So 1.2 is the
big step (it opens most of the walls), and Hollow Point's cut to penetration costs exactly these fights.</li>
<li><b>Suppressors</b>: no radar ping, so the enemies after your first fight aren't already looking your way: a 0.06 s
head start in each later fight. (Suppressors also change damage ranges, velocity and recoil, all simulated.)</li>
<li><b>Rounds between fights</b>: finishing someone, spraying a wall, shooting at an enemy who gets away: on average a
second of the gun's fire between fights, out of the magazine before any reload.</li>
<li><b>Walking speed</b>: each stud/s above 14 is worth a 10 ms head start when pushing.</li>
<li><b>Luck</b>: 80 ms of random timing either way, so a gun that's 10 ms quicker wins a bit more often, not every time.</li>
<li>An enemy whose gun can't kill at a distance (a shotgun at 300 studs) doesn't take that fight, so long-range guns
aren't flattered by easy wins.</li>
</ul></details>
<details><summary>How each gun's setup was found</summary>
<p>For every gun (and every conversion, with the conversion locked on), every attachment that changes how the gun
shoots or handles was tried. Attachments that do the same thing are tried once. The steps:</p>
<ol>
<li>each attachment on its own;</li>
<li>every combination of the best 3-4 per slot (up to 1,100);</li>
<li>the best four combinations improved one slot at a time until nothing helps;</li>
<li>the winner checked again on 300 fresh fights.</li>
</ol>
<p>That's about 1,000 setups simulated per gun, and the whole search was run twice: the second time against
everyone's best setups from the first. Joke attachments the finder leaves out by default stay out, as do admin /
tester-only ones and test guns.</p></details>
<details><summary>How sure is each ranking?</summary>
<p>Many of the numbers above are judgement calls, so the whole list was scored again with each one changed:
{len(out['models'])} versions in all (each gun's panel lists them, with its score and rank under each):</p>
<ul>
<li>recoil pulled down 70%, or perfectly from the first shot; no ramp-up, or a slower one; recoil control the same
every fight, or three times as uneven;</li>
<li>half the aim error (a sharper player) or 1.5 times; the first version's snappier aim; aiming at the middle of the
torso, or at the neck;</li>
<li>fights always starting aimed, or always from the hip;</li>
<li>only pushing, only holding, only streams, or no streams; holding with no reaction edge, or 0.3 s;</li>
<li>one enemy at a time with time to reload, or enemies in quicker streams; never two at once, or twice as often;
fewer or more enemies caught unaware;</li>
<li>no fights through walls, or 40%; mostly thin walls, or mostly thick ones;</li>
<li>suppressors' stealth worth nothing, or twice as much; no rounds spent between fights, or twice as many;</li>
<li>more or less luck; no rounds wasted after a kill, or twice as many; automatics never fired in short bursts,
or in bursts of 8;</li>
<li>walking speed not counting, or counting double; semi-automatics clicked at 360 or 600 rpm;</li>
<li>scope zoom not mattering, or twice as much; perfect bullet drop and lead, or twice the error.</li>
</ul>
<p>"Rank if the assumptions change" is the lowest and highest rank a gun gets across all of them.</p></details>
<details><summary>How the tiers are cut</summary>
<p>Tiers mean the same in every list. Each gun's score is compared with the median gun in the whole game, in units of
the robust spread (the median distance from the median, times 1.48: a standard deviation that a few joke guns at the
bottom can't stretch). The cut-offs, in those units: S +1.75 or more, A +0.75, B -0.25, C -1.25, D -2.5, F below that.
The playstyle and range lists do the same with their own score. So a list where every gun is B or below means that
whole kind of gun is weaker, not that the list forgot to hand out an S.</p></details>
<details><summary>What this doesn't count</summary>
<ul>
<li>Hip fire, sliding, jumping, and shooting while moving.</li>
<li>Visual recoil (camera shake), scope sway and glint: only where the bullets go is simulated, not how hard it is
to see.</li>
<li>Armour, explosives, suppression, and real maps: walls are an average mix, not any one map's.</li>
<li>Which guns people actually use (the enemies are every gun equally), and teamwork.</li>
<li>Unlock grind: the best setup may need attachments that take a while to unlock.</li>
</ul>
<p>So it ranks how strong each gun's numbers are for a good, consistent player, not how fun it is.</p></details>"""
    out["findings"] = findings(out)
    roles = out["roles"]
    k = out["role_k"]
    out["roles_text"] = (
        f"<p>The game's classes say what a gun is, not how it plays. To see how they play, every gun's chance to win a fight was "
        f"taken at each distance, compared with the average gun at that distance, and centred on its own average (so only where it's relatively strong is compared, not how good it is overall), and "
        f"grouped with k-means. {k} groups fitted best (silhouette {out['role_silhouette']:.2f}; tried 3-7: "
        + ", ".join(f"{kk}: {v:.2f}" for kk, v in out["role_trials"].items()) + "):</p><ul>"
        + "".join(f"<li><b>{esc(r['name'])}</b> ({r['n']} guns): {esc(r['about'])}.</li>" for r in roles)
        + "</ul><p>Each role has its own tier list (List → Role). The table shows how many guns of each game class "
          "land in each role:</p>")
    conv = out["conversions"]
    better = [c for c in conv if c["delta"] > 0.05]
    worse = [c for c in conv if c["delta"] < -0.05]
    best = sorted(conv, key=lambda c: -c["delta"])[:10]
    byid = {r["id"]: r for r in rows}
    out["convsum"] = (
        f"<p>Of {len(conv)} conversions, {len(better)} make their gun better (by more than 0.05 kills per life), "
        f"{len(worse)} make it worse and the rest change little. The biggest upgrades:</p><table><tr><th>Conversion</th>"
        f"<th>Standard</th><th>Converted</th></tr>"
        + "".join(f"<tr><td>{esc(byid[c['id']]['name'])}</td><td>{byid[c['base']]['combat']:.2f}</td>"
                  f"<td>{byid[c['id']]['combat']:.2f}</td></tr>" for c in best)
        + "</table>")


def findings(out):
    """The 'What I found' box (written for the current results; see FINDINGS below)."""
    rows = out["rows"]
    byid = {r["id"]: r for r in rows}
    cls = {}
    for r in rows:
        if not r["lock"]:
            cls.setdefault(r["class"], []).append(r["combat"])
    import statistics
    med = sorted(((statistics.median(v), c) for c, v in cls.items()), reverse=True)
    best_in = {}
    for r in rows:
        best_in.setdefault(r["class"], r)
    ctx = {"rows": rows, "byid": byid, "med": med, "best_in": best_in, "out": out}
    return FINDINGS(ctx) if FINDINGS else ""


def FINDINGS(ctx):
    """Written for the 6 December 2026 run: names the guns it discusses; every number is read from the run except
    the recoil figures quoted from the engine (`tierlist probe`, 110 studs, best setups)."""
    rows, byid, med, out = ctx["rows"], ctx["byid"], ctx["med"], ctx["out"]
    lists = out["lists"]
    nm = len(out["models"])

    def rank_in(list_name, gid):
        return lists[list_name]["ids"].index(gid) + 1

    def tier(gid, list_name="Every gun"):
        return lists[list_name]["tiers"][gid]

    def alt(gid, m):
        return byid[gid]["sens_rank"].get(m, "?")

    top = rows[0]
    byname = {r["name"]: r for r in rows}
    iar, st, g17, an, ia2, cs = (byname.get(k) for k in ("IAR36 (.300 BLK.)", "STONER 96", "G17", "AN-94", "IA2 AR", "ChainSAW"))
    secs = lists["Secondaries"]["ids"]
    streams = "Streams of enemies (spawn traps, objectives)"
    li = []
    li.append(f"""<li><b>The best gun is the {esc(top['name'])}</b> ({top['combat']:.2f} kills per life; #{top['rank_range'][0]}-#{top['rank_range'][1]}
under the {nm} alternative assumptions, #1 under {sum(1 for v in top['sens_rank'].values() if v == 1)} of them).
In this game data it's a 950 rpm 3-round burst whose 3 torso shots kill to 41 studs, so one trigger pull kills in
about 0.13 s. It aims in fast, and its burst barely climbs: about 3 studs over 11 shots at 110 studs, with 0.7 studs
of scatter. With Armor Piercing it still goes through 1.2-penetration walls, and its best setup is suppressed.</li>""")
    if iar:
        li.append(f"""<li><b>IAR36 (.300 BLK.): a strong jack of all trades, not #1 by the game's numbers</b> (#{iar['rank']}, tier
{tier(iar['id'])}; #{iar['rank_range'][0]}-#{iar['rank_range'][1]} under the alternatives). Everything the community likes
about it counts here: 1.5 penetration, 100 rounds, a 3-torso-shot kill to 43 studs, and in streams of enemies it's
#{rank_in(streams, iar['id'])}. What holds it back is its recoil in the game data. At 110 studs it climbs about 8 studs
over 11 shots, and its shots scatter about 1.3 studs sideways, nearly twice the M4's. At 150 studs it wins
{100 * iar['win_hold'][6]:.0f}% of held-angle fights, against the {esc(top['name'])}'s {100 * top['win_hold'][6]:.0f}%. If
in-game it feels much steadier than that, the .300 conversion's recoil numbers in the simulator are what to check.</li>""")
    pen_top = sum(1 for r in rows[:50] if r["pen"] >= 1.2)
    pen_all = sum(1 for r in rows if r["pen"] >= 1.2)
    hp = [r for r in rows if r["shown"].get("Ammo") == "Hollow Point"]
    li.append(f"""<li><b>Penetration matters</b>: {pen_top} of the top 50 have at least 1.2 penetration, against {pen_all} of all
{len(rows)} guns. A quarter of fights are through walls, and most of those walls need 1.2. Hollow Point is in only
{len(hp)} best setups{f" (the highest is the {esc(hp[0]['name'])}, #{hp[0]['rank']})" if hp else ""}: the extra damage
rarely makes up for the penetration it loses.</li>""")
    sup_top = sum(1 for r in rows[:50] if r.get("suppressed"))
    li.append(f"""<li><b>Suppressors</b>: {sup_top} of the top 50 best setups are suppressed. Without a radar ping, the enemies after
your first fight aren't already looking your way, and that's worth more than most muzzle devices' recoil.
Muzzle Booster: on the AN-94 it gives the lowest recoil of any muzzle and 8% more fire rate. It comes out about even
with a suppressor, and ahead if suppressors gave no stealth. On the IA2 AR it raises the climb by about 15%, so there
it's a fire-rate pick that the model rates a little below a suppressor.</li>""")
    if cs or st:
        li.append(f"""<li><b>Staying power counts now.</b> Fights come in streams, two enemies at once, and with rounds spent between
fights, so big magazines pay off.""" + (f""" The {esc(cs['name'])} (200 rounds) is #{cs['rank']} overall and
#{rank_in(streams, cs['id'])} in streams.""" if cs else "") + (f""" The Stoner 96 is #{rank_in(streams, st['id'])} in streams and
#{rank_in('Long range (60-300 studs)', st['id'])} at long range, but it aims slowly and needs 4 shots at 550 rpm, so it
loses close pushes (it wins {100 * st['win_push'][1]:.0f}% at 25 studs): #{st['rank']} overall.""" if st else "") + "</li>")
    if g17:
        best_sec = byid[secs[0]]
        li.append(f"""<li><b>Secondaries: the switch pistols were overrated.</b> The G Switch can't stop once the trigger is pulled, so
each fight empties the magazine. The first version missed that. The {esc(g17['name'])} is now #{secs.index(g17['id']) + 1} of
{len(secs)} secondaries (it was #1). The best is the {esc(best_sec['name'])} (#{best_sec['rank']} overall). The ASMI
(#{secs.index(byname['ASMI']['id']) + 1}) and PP-2000 (#{secs.index(byname['PP-2000']['id']) + 1}) are still lower than
their reputation: 600 rpm and 3+ shots.</li>""")
    if an or ia2:
        li.append(f"""<li><b>AN-94 and IA2 AR</b>: the standard AN-94 is #{an['rank'] if an else '?'} and the IA2 AR #{ia2['rank'] if ia2 else '?'}.
Both need 4 torso shots where the top guns need 3, so in an even fight the faster kill usually wins. The AN-94's
7.62x39mm conversion is #{byname['AN-94 (7.62x39mm)']['rank'] if 'AN-94 (7.62x39mm)' in byname else '?'}.</li>""")
    li.append(f"""<li><b>Classes, by median score</b> (standard versions only): {", ".join(f"{esc(pretty(c))} {m:.2f}" for m, c in med)}.</li>""")
    stable = sum(1 for r in rows[:20] if r["rank_range"][1] <= 40)
    li.append(f"""<li><b>How sure is it?</b> {stable} of the top 20 stay in the top 40 under every one of the {nm} alternative
assumptions. Guns a few hundredths apart swap places easily, so trust the tiers more than the exact ranks.</li>""")
    return "<ul>" + "".join(li) + "</ul>"


SLOT_LABEL = {"Optics": "Optic", "Barrel": "Muzzle / barrel", "Underbarrel": "Underbarrel", "Other": "Other", "Ammo": "Ammo"}


def usual_modes(r):
    seen = []
    for m in r["modes"]:
        b = m.replace(", steadied", "")
        if b not in seen:
            seen.append(b)
    return " -> ".join(m.capitalize() for m in seen)


CLASS_ORDER = ["ASSAULT RIFLE", "BATTLE RIFLE", "CARBINE", "PDW", "DMR", "LMG", "SHOTGUN", "SNIPER RIFLE",
               "PISTOLS", "MACHINE PISTOLS", "REVOLVERS", "OTHER"]


def natural(s):
    import re
    return [int(t) if t.isdigit() else t.lower() for t in re.split(r"(\d+)", s)]


def write_csv(rows):
    """Every gun's best setup, like the page's setups table: by class and name, each gun's
    conversions after it, no ranks or tiers."""
    def base(r):
        return r["name"].rsplit(" (", 1)[0] if r["lock"] else r["name"]

    def conv(r):
        return r["name"].rsplit(" (", 1)[1].rstrip(")") if r["lock"] and " (" in r["name"] else ""

    order = sorted(rows, key=lambda r: (CLASS_ORDER.index(r["class"]) if r["class"] in CLASS_ORDER else 99,
                                        natural(base(r)), bool(r["lock"]), natural(conv(r))))
    with open(HERE / "setups.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["Class", "Gun", "Version", *SLOT_LABEL.values(), "Fire mode used"])
        for r in order:
            w.writerow([pretty_class(r["class"]), base(r), conv(r) or "Standard",
                        *(r["shown"].get(s, "") for s in SLOT_LABEL), usual_modes(r)])


def pretty_class(c):
    return {"DMR": "DMR", "LMG": "LMG", "PDW": "PDW", "OTHER": "Other secondaries"}.get(c, c.title())


def pretty(c):
    return {"DMR": "DMRs", "LMG": "LMGs", "PDW": "PDWs", "OTHER": "other secondaries", "PISTOLS": "pistols",
            "REVOLVERS": "revolvers", "MACHINE PISTOLS": "machine pistols"}.get(c, c.lower() + "s")


def esc(s):
    return str(s).replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def name_roles(roles, dists):
    """A short name per role from its profile (centred strength per distance)."""
    out = []
    used = set()
    for ro in roles:
        p = ro["profile"]
        close = sum(p[:3]) / 3
        far = sum(p[-3:]) / 3
        mid = sum(p[3:6]) / 3
        if close > 0.08 and far < -0.08:
            n, a = "Close-quarters", "much stronger up close than at range"
        elif far > 0.08 and close < -0.04:
            n, a = "Long-range", "gets better the further away the fight is"
        elif mid > max(close, far) + 0.03:
            n, a = "Mid-range", "peaks at mid range, falls off both ways"
        elif abs(close - far) < 0.06:
            n, a = "All-rounder", "about as good at every distance"
        elif close > far:
            n, a = "Close-leaning", "better up close, still usable at range"
        else:
            n, a = "Range-leaning", "better at range, still usable up close"
        base = n
        i = 2
        while n in used:
            n = f"{base} {i}"
            i += 1
        used.add(n)
        out.append((n, a))
    return out


if __name__ == "__main__":
    main()
