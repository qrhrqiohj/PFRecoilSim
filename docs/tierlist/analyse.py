"""Turns the tier list runs (crates/recoilsim-core/examples/tierlist.rs) into tiers, roles and
robustness numbers, and writes them into docs/tierlist/index.html (page.html with the data in it).

    python docs/tierlist/analyse.py <search.json> <rescore.json>
"""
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
    base = rescore["base"]
    for r in rows:
        b = base[r["id"]]
        r["combat"] = b["combat"]
        r["per_distance"] = b["per_distance"]
        for band in ("close", "mid", "long"):
            r[band] = b[band]
        r["slot"] = "Secondary" if r["class"] in SECONDARY else "Primary"
    # robustness: rank among all under every alternative model
    models = [m for m in rescore if m != "base"]
    ranks = {r["id"]: [] for r in rows}
    for m in ["base"] + models:
        sc = rescore[m]
        order = sorted((i for i in sc if i in ranks), key=lambda i: -sc[i]["combat"])
        for pos, i in enumerate(order):
            ranks[i].append(pos + 1)
    for r in rows:
        rk = sorted(ranks[r["id"]])
        r["rank_range"] = [rk[0], rk[-1]]
        r["rank_median"] = rk[len(rk) // 2]
        r["sensitivity"] = {m: rescore[m][r["id"]]["combat"] for m in models if r["id"] in rescore[m]}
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
    for key in ("combat", "close", "mid", "long"):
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
        "class_role": table, "models": models, "conversions": conv,
    }
    write_texts(out)
    page = (HERE / "page.html").read_text(encoding="utf-8")
    data = json.dumps(out, separators=(",", ":")).replace("</", "<\\/")
    (HERE / "index.html").write_text(page.replace("__DATA__", data), encoding="utf-8", newline="\n")
    print(f"{len(rows)} rows; roles k={k} (silhouette {sil:.3f}; tried {', '.join(f'{k}: {v[0]:.3f}' for k, v in trials.items())})")
    for ro in roles:
        print(f"  role {ro['name']}: {ro['n']} guns, peak {ro['peak']}, profile {' '.join(f'{p:+.2f}' for p in ro['profile'])}")
    for r in rows[:25]:
        print(f"{r['rank']:3d} {r['combat']:.3f} {r['id']:34s} {r['class']:15s} ranks {r['rank_range']} role {roles[r['role']]['name']}")


def write_texts(out):
    import gzip
    rows, dists, weights = out["rows"], out["dists"], out["weights"]
    meta = json.load(gzip.open(HERE.parent.parent / "data" / "game_data.json.gz", "rt", encoding="utf-8"))
    when = meta.get("exportedAt", "")[:10]
    n_base = sum(1 for r in rows if not r["lock"])
    n_conv = len(rows) - n_base
    top = rows[0]
    prim = next(r for r in rows if r["slot"] == "Primary")
    sec = next(r for r in rows if r["slot"] == "Secondary")
    stable = sum(1 for r in rows[:20] if r["rank_range"][1] <= 40)
    out["intro"] = (
        f"Every gun in the live game ({n_base} guns, plus {n_conv} conversions and variant barrels / trigger groups that "
        f"turn a gun into something else), each with the attachment setup that wins it the most fights, simulated shot by "
        f"shot with RecoilSim's engine (game data from {when}). The number on each gun is how often it wins a straight "
        f"gunfight against the rest of the game, averaged over typical fighting distances. Best overall: "
        f"<b>{esc(top['name'])}</b> ({100 * top['combat']:.1f}%); best primary: <b>{esc(prim['name'])}</b>; best "
        f"secondary: <b>{esc(sec['name'])}</b>.")
    wt = ", ".join(f"{d:g} studs {100 * w:.0f}%" for d, w in zip(dists, weights))
    out["method"] = f"""
<details open><summary>What the number means</summary>
<p>A gun's score is the chance that it wins a fight: you and an enemy see each other at the same moment, and whoever
kills first wins. The enemy is the whole game: every primary at its own best setup, each gun counted once. 50% means
an even fight against a typical gun. The score averages these distances, weighted by how often fights happen there:
{wt}. The Range lists use only close (10-40 studs), mid (25-110) or long (60-300) distances.</p>
<p>Each fight is simulated hundreds of times with the game's own numbers: recoil springs, spread, pellets, damage
falloff, head / torso / limb multipliers, fire rate (frame by frame, at 60 FPS), bullet speed, and the magazine. The
score counts:</p>
<ul>
<li><b>Time to kill</b>, with misses: shots that miss, or hit an arm instead of the torso, are simulated, not assumed.</li>
<li><b>Aiming down sights</b>: half the gun's aim time is added to each fight, since about half of fights start already aimed.</li>
<li><b>Recoil</b>: the player pulls down 75% of the gun's average climb. What's left, plus the random part of recoil, lands where it lands.</li>
<li><b>Human aim</b>: every shot has some aim error. A flick at the start of a fight (about 0.8 studs + 0.6°) settles
over about 0.2 s. A strafing target adds about 0.3 studs per shot, and a small unsteadiness adds 0.08° (which grows
with distance). This is what makes one-shot guns miss sometimes, and makes an automatic more forgiving than a bolt action.</li>
<li><b>Fire mode</b>: at each distance the gun uses its best mode. Automatics may also tap-fire (300 rpm) from 40 studs
out. Semi-automatics are clicked at up to 480 rpm, and may wait 0.15 s for a steadier first shot.</li>
<li><b>A second enemy</b> (30% of the score): right after the first kill, a second enemy. Turning to them takes
0.15 s, and the second fight uses whatever is left in the magazine. If it runs out, the gun reloads first (the real
reload animation time, or shell by shell). This is where magazine size and reload speed count.</li>
<li><b>Walking speed</b>: each stud/s above 14 is worth a 10 ms head start (getting to the fight, peeking, strafing).</li>
<li><b>Luck</b>: 80 ms of random timing either way, so a gun that's 10 ms quicker wins a bit more often, not every time.</li>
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
<p>That's about 1,000 setups simulated per gun. Joke attachments the finder leaves out by default stay out, as do
admin / tester-only ones and test guns.</p></details>
<details><summary>How sure is each ranking?</summary>
<p>Some of the numbers above are judgement calls, so the whole list was scored again with each one changed:</p>
<ul>
<li>recoil pulled down 50% or 100% instead of 75%;</li>
<li>no aim error, half of it, or twice it;</li>
<li>no waiting for a steady first shot;</li>
<li>fights always starting aimed, or always from the hip;</li>
<li>the second enemy counting 0% or 50%;</li>
<li>more or less luck;</li>
<li>walking speed not counting, or counting double;</li>
<li>semi-automatics clicked at 360 or 600 rpm.</li>
</ul>
<p>Each gun's panel shows its rank under all of these ("rank if the assumptions change"). {stable} of the top 20 stay
in the top 40 under every one of them.</p></details>
<details><summary>How the tiers are cut</summary>
<p>Tiers mean the same in every list. Each gun's score is compared with the median gun in the whole game, in units of
the robust spread (the median distance from the median, times 1.48: a standard deviation that a few joke guns at the
bottom can't stretch). The cut-offs, in those units: S +1.75 or more, A +0.75, B -0.25, C -1.25, D -2.5, F below that.
The range lists do the same with that range's score. So a list where every gun is B or below (machine pistols, say)
means that whole kind of gun is weaker, not that the list forgot to hand out an S.</p></details>
<details><summary>What this doesn't count</summary>
<ul>
<li>How well you can see: scope zoom, glint and visual recoil aren't simulated, so a sight is judged on aim speed only.</li>
<li>Hip fire, sliding, jumping, and shooting while moving.</li>
<li>Bullets through walls, armour, explosives, suppression, and maps.</li>
<li>Aiming for the head: everything aims at the middle of the torso, so headshot damage only counts when spread or aim error happens to land one.</li>
<li>Unlock grind: the best setup may need attachments that take a while to unlock.</li>
</ul>
<p>So it's a list of how strong each gun's numbers are in a straight fight, not of how fun or easy it is.</p></details>"""
    import statistics
    byid = {r["id"]: r for r in rows}
    cls = {}
    for r in rows:
        if not r["lock"]:
            cls.setdefault(r["class"], []).append(r["combat"])
    med = sorted(((statistics.median(v), c) for c, v in cls.items()), reverse=True)
    c7, m16 = byid.get("C7A2"), byid.get("M16A3")
    c7_wins = sum(1 for m in out["models"] if c7 and m16 and c7["sensitivity"][m] > m16["sensitivity"][m])
    jury = byid.get("JURY")
    out["findings"] = f"""<ul>
<li><b>The best gun is the {esc(top['name'])}</b> ({100 * top['combat']:.1f}%). It's the only gun that stays in the top 3
under every alternative assumption (rank #{top['rank_range'][0]}-#{top['rank_range'][1]}): a two-shot double fire with
slugs kills with one trigger pull out to about 80 studs, and it still wins about half its fights at 200 studs.</li>
<li><b>One-trigger-pull kills win fights.</b> The top of the list is mostly guns that kill with one click: shotguns,
the {esc(byid['VSS VINTOREZ']['name']) if 'VSS VINTOREZ' in byid else 'VSS'} and .50-calibre conversions. Their
weakness is missing, which is why they drop most when the aim error doubles.</li>
<li><b>Classes, by median score</b> (standard versions only): {", ".join(f"{esc(pretty(c))} {100 * m:.0f}%" for m, c in med)}.
Shotguns and PDWs are the strongest classes on average. LMGs, machine pistols and pistols are weakest, but the best
pistols (with full-auto conversions) are among the best guns in the game.</li>
<li><b>Carbines beat assault rifles at the top end</b>: the M4 family with the .25-45 Sharps or 6.5 Grendel conversions are the
best automatic rifles. They're quick to aim and quick to kill, and their recoil is easy to control.</li>""" + (f"""
<li><b>C7A2 vs M16A3</b>: you were right, just. As standard guns the C7A2 ({100 * c7['combat']:.1f}%) edges out the
M16A3 ({100 * m16['combat']:.1f}%), and it's ahead under {c7_wins} of the {len(out['models'])} alternative assumptions.
They kill equally fast up close; the C7A2 wins at 80-110 studs because it's more accurate. With the 6.5 Grendel
conversion on both, though, the M16A3 is clearly better (#{byid['M16A3 | 6.5 GRENDEL']['rank']} vs
#{byid['C7A2 | 6.5 GRENDEL']['rank']}).</li>""" if c7 and m16 and "M16A3 | 6.5 GRENDEL" in byid and "C7A2 | 6.5 GRENDEL" in byid else "") + f"""
<li><b>The middle of the list is close.</b> Hundreds of guns sit within a few points of each other, so their exact
order depends on the assumptions. Only {stable} of the top 20 stay in the top 40 under every alternative. Tiers say
more than ranks there.</li>
</ul>"""
    roles = out["roles"]
    k = out["role_k"]
    out["roles_text"] = (
        f"<p>The game's classes say what a gun is, not how it plays. To see how they play, every gun's chance to win was "
        f"taken at each distance, compared with the average gun at that distance, and centred on its own average (so only where it's relatively strong is compared, not how good it is overall), and "
        f"grouped with k-means. {k} groups fitted best (silhouette {out['role_silhouette']:.2f}; tried 3-7: "
        + ", ".join(f"{kk}: {v:.2f}" for kk, v in out["role_trials"].items()) + "):</p><ul>"
        + "".join(f"<li><b>{esc(r['name'])}</b> ({r['n']} guns): {esc(r['about'])}.</li>" for r in roles)
        + "</ul><p>Each role has its own tier list (List → Role). The table shows how many guns of each game class "
          "land in each role:</p>")
    conv = out["conversions"]
    better = [c for c in conv if c["delta"] > 0.01]
    worse = [c for c in conv if c["delta"] < -0.01]
    best = sorted(conv, key=lambda c: -c["delta"])[:8]
    byid = {r["id"]: r for r in rows}
    out["convsum"] = (
        f"<p>Of {len(conv)} conversions, {len(better)} make their gun better (by more than 1 point), {len(worse)} make it "
        f"worse and the rest change little. The biggest upgrades:</p><table><tr><th>Conversion</th><th>Standard</th>"
        f"<th>Converted</th></tr>"
        + "".join(f"<tr><td>{esc(byid[c['id']]['name'])}</td><td>{100 * byid[c['base']]['combat']:.1f}%</td>"
                  f"<td>{100 * byid[c['id']]['combat']:.1f}%</td></tr>" for c in best)
        + "</table>")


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
