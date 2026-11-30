"""RecoilSim's JSON API without any web server: App holds the loaded game data,
handle() answers one request. The local server (server.py) and the hosted build
(web/hosted, Python in the browser) both call this, so they can't drift apart."""
from __future__ import annotations

import copy
import math
import threading
import time
from pathlib import Path

import numpy as np

from .analysis import METRICS, apply_compensation, heatmap, mean_path, one_shot_damage, summarize
from .gamedata import DATA_DIR, SLOTS, SOURCES, GameData, class_key, read_source, source_info, source_paths, write_source
from .recoil_edit import from_lua, sanitize, to_lua
from .stat_lua import blank as stat_blank, read as stat_read, to_lua as stat_to_lua
from .stat_edit import clean as stat_clean, game_value as stat_game, table as stat_table
from .models import ModelLibrary, weapon_scene
from .export import BatchJob, gun_stats_sheet, read_sheet, to_csv, to_xlsx
from .optimizer import JobManager, default_exclude_map
from .simulate import (AIM_POINTS, HITBOX_RADIUS, HITBOXES, STANCE_STABILITY, SimResult, SimSettings, firemode_label,
                       interpolate_damage, plan_shots, simulate)


class Cancelled(Exception):
    """A newer mag-dump request from the page replaced this one."""


def _clean(o):
    """Make numpy / inf / nan JSON safe."""
    if isinstance(o, dict):
        return {str(k): _clean(v) for k, v in o.items()}
    if isinstance(o, (list, tuple)):
        return [_clean(v) for v in o]
    if isinstance(o, np.ndarray):
        return _clean(o.tolist())
    if isinstance(o, (np.floating,)):
        o = float(o)
    if isinstance(o, (np.integer,)):
        return int(o)
    if isinstance(o, float):
        if math.isnan(o) or math.isinf(o):
            return None
        return o
    return o


class App:
    def __init__(self, data_path=None):
        # --data pins one data file; otherwise the game version picked in
        # Settings (data/source.json): "prod" = data/, "test" = data/test/
        self.fixed_path = data_path
        self.import_parts = {}
        self.lock = threading.Lock()
        self.dump_gen = 0
        self.jobs = None
        try:
            from .version import version
            self.version = version()
        except ImportError:  # hosted: the page knows (tools/build_site.py)
            self.version = None
        self.source = "prod" if data_path else read_source()
        if not data_path and not source_paths(self.source)[0].exists():
            self.source = "prod"
        self.load()

    def load(self):
        """(Re)load the game data and models of the current source."""
        if self.fixed_path:
            gpath, mpath = Path(self.fixed_path), None
        else:
            gpath, mpath = source_paths(self.source)
        self.data_path = gpath
        self.data_mtime = gpath.stat().st_mtime if gpath.exists() else None
        self.gd = GameData(gpath)
        self.models = ModelLibrary(mpath)
        self.gd.use_models(self.models)
        self.scene_cache = {}
        self._all_atts = None
        if self.jobs is None:
            self.jobs = JobManager(gpath, mpath)
        else:
            self.jobs.set_data(gpath, mpath)

    def switch(self, source):
        if source not in SOURCES:
            raise ValueError(f"unknown game version {source!r}")
        if self.fixed_path:
            raise ValueError("RecoilSim was started with --data, so the game version can't be changed")
        if not source_paths(source)[0].exists():
            raise ValueError(f"There's no {'test place' if source == 'test' else 'live'} data yet. "
                             f"Run Update{'Test' if source == 'test' else 'Prod'}.bat first.")
        with self.lock:
            self.source = source
            write_source(source)
            self.load()
        print(f"[RecoilSim] Game version: {source} ({len(self.gd.weapon_names())} weapons)")

    def reload_if_updated(self):
        """An Update .bat wrote new data for the current source: load it."""
        try:
            m = self.data_path.stat().st_mtime
        except OSError:
            return
        if self.data_mtime is not None and m != self.data_mtime:
            with self.lock:
                self.load()
            print(f"[RecoilSim] New {self.source} game data loaded: {len(self.gd.weapon_names())} weapons")

    # ------------------------------------------------------------------ helpers
    def settings_from(self, s: dict, runs=1, record_track=False) -> SimSettings:
        return SimSettings(
            distance=float(s.get("distance", 50)),
            aiming=bool(s.get("aiming", True)),
            stance=s.get("stance", "stand"),
            firemode_index=int(s.get("firemode_index", 0)),
            firemode_label=s.get("firemode_label") or None,
            shots=int(s["shots"]) if s.get("shots") else None,
            fps=float(s.get("fps", 60)),
            trigger_rpm=float(s["trigger_rpm"]) if s.get("trigger_rpm") else None,
            aim_point=s.get("aim_point", "torso"),
            aim_offset=float(s["aim_offset"]) if s.get("aim_offset") not in (None, "") else None,
            gravity=bool(s.get("gravity", True)),
            health=float(s.get("health", 100)),
            runs=max(1, min(int(runs), 200000)),
            seed=int(s["seed"]) if s.get("seed") not in (None, "") else None,
            record_track=record_track,
            trigger_holds=s.get("trigger_holds") or None,
            track_end=float(s["track_end"]) if s.get("track_end") else None,
            track_start=float(s["track_start"]) if s.get("track_start") else None,
            controller=bool(s.get("controller", False)),
        )

    def attachment_groups(self, weapon, locked):
        """Per slot: groups of attachments with identical shooting stats, and
        which ones change nothing at all (never worth simulating)."""
        from .optimizer import HANDLING_KEYS, slot_groups_for
        base = {k: v for k, v in locked.items() if v and k in SLOTS}
        free = [s for s in SLOTS if s not in locked]
        # handling counts as a difference here: a laser that only speeds up
        # sprint-to-aim isn't "the same as an empty slot"
        groups = slot_groups_for(self.gd, weapon, base, free, None, HANDLING_KEYS)
        out = {}
        for s in free:
            out[s] = [{"rep": g["rep"], "members": [m for m in g["members"] if m], "no_effect": g["no_effect"]}
                      for g in groups[s]]
        return out

    def all_attachments(self):
        """Every attachment any gun can use, per slot, with how many guns use it
        (for the every-gun export's exclusions and locks)."""
        if getattr(self, "_all_atts", None) is None:
            seen = {}
            for w in self.gd.weapon_names():
                for slot, opts in self.gd.attachment_options(w).items():
                    for o in opts:
                        e = seen.setdefault((slot, o["name"]), {"name": o["name"], "displayname": o["displayname"], "guns": [], "ids": []})
                        e["guns"].append(self.gd.weapon_entry(w)["data"].get("displayname") or w)
                        e["ids"].append(w)
            out = {s: [] for s in SLOTS}
            for (slot, _n), e in seen.items():
                out[slot].append({"name": e["name"], "displayname": e["displayname"], "guns": len(e["guns"]),
                                  "only": e["guns"][0] if len(e["guns"]) == 1 else None,
                                  # every gun that can use it, for the hover text
                                  "gun_list": sorted(e["guns"]),
                                  # [weapon, display name] in menu order, for per-gun exclusions
                                  "gun_ids": [[w, d] for w, d in sorted(zip(e["ids"], e["guns"]), key=lambda x: (class_key(self.gd.weapon_entry(x[0])["class"]), self.gd.rank_key(x[0])))]})
            for lst in out.values():
                lst.sort(key=lambda e: (-e["guns"], e["displayname"].lower()))
            self._all_atts = out
        return self._all_atts

    def weapon_info(self, name):
        cfg = self.gd.compile(name, {})
        stats = cfg.stats
        fms = stats.get("firemodes") or [True]
        if not isinstance(fms, list):
            fms = [fms]
        return {
            "name": name,
            "displayname": cfg.displayname,
            "class": cfg.weapon_class,
            "rank": self.gd.unlock_rank(name),
            "test": self.gd.is_test_weapon(name),
            "description": stats.get("description") or "",
            "firemodes": [firemode_label(f) for f in fms],
            "attachments": self.gd.attachment_options(name),
            # pairs of attachments the game doesn't allow together
            "conflicts": self.gd.conflicts(name),
            # most damage one shot can do per part: the finder picks the one-shot goal
            # when the torso figure reaches the enemy's health
            "oneshot_damage": one_shot_damage(stats),
            "pellets": int(stats.get("pelletcount") or 1),
            # attachments that make a single-bullet gun fire pellets (buckshot conversions)
            "pellet_atts": self.pellet_attachments(name) if int(stats.get("pelletcount") or 1) <= 1 else [],
        }

    @staticmethod
    def stk_bands(graph, mult, pellets, health, max_d):
        """Shots-to-kill bands along range: [{from, to, stk}] (uses every pellet hitting)."""
        bands = []
        d, step = 0.0, 0.25
        prev = None
        while d <= max_d + 1e-9:
            dmg = interpolate_damage(graph, d) * mult * pellets
            k = math.ceil(health / dmg - 1e-9) if dmg > 0 else None
            if k != prev:
                if bands:
                    bands[-1]["to"] = round(d, 2)
                bands.append({"from": round(d, 2), "to": None, "stk": k})
                prev = k
            d += step
        if bands:
            bands[-1]["to"] = None
        return bands

    def pellet_attachments(self, name):
        cache = self.__dict__.setdefault("_pellet_atts", {})
        key = (self.data_path, self.data_mtime, name, self.gd.stat_sig(name))
        if key in cache:
            return cache[key]
        out = cache[key] = []
        for slot, opts in self.gd.attachment_options(name).items():
            for o in opts:
                try:
                    if int(self.gd.compile(name, {slot: o["name"]}).stats.get("pelletcount") or 1) > 1:
                        out.append({"slot": slot, "name": o["name"]})
                except Exception:
                    pass
        return out

    def one_shot_avg(self, cfg, health, aiming=True):
        """Average one-shot range per part (first shot, every pellet's spread counted)."""
        from .optimizer import one_shot_averages
        st = SimSettings(distance=50, aiming=aiming, runs=1500, seed=4242, shots=1, gravity=False, keep_rays=True)
        try:
            return one_shot_averages(simulate(cfg, st), cfg, health)
        except Exception:
            return None

    def stats_summary(self, name, attachments, distance, health=100.0, aiming=True):
        cfg = self.gd.compile(name, attachments)
        s = cfg.stats
        graph = s.get("damageGraph") or []
        dmg = interpolate_damage(graph, distance)
        mh, mt, ml = s.get("multhead") or 1, s.get("multtorso") or 1, s.get("multlimb") or 1
        fr = s.get("firerate")
        fms = s.get("firemodes") or [True]
        if not isinstance(fms, list):
            fms = [fms]
        pellets = int(s.get("pelletcount") or 1)

        def stk(d):
            return math.ceil(health / d - 1e-9) if d > 0 else None

        return {
            "displayname": cfg.displayname,
            "firerate": fr,
            "firemodes": [firemode_label(f) for f in fms],
            "magsize": s.get("magsize"),
            "sparerounds": s.get("sparerounds"),
            "bulletspeed": s.get("bulletspeed"),
            "damageGraph": graph,
            "damage_here": {"base": dmg, "head": dmg * mh, "torso": dmg * mt, "limb": dmg * ml},
            "shots_to_kill": {"head": stk(dmg * mh) if pellets == 1 else None,
                              "torso": stk(dmg * mt) if pellets == 1 else None,
                              "limb": stk(dmg * ml) if pellets == 1 else None},
            "multhead": mh, "multtorso": mt, "multlimb": ml,
            "stk_bands": {
                part: self.stk_bands(graph, m, pellets, health, max(float(graph[-1]["distance"]) * 1.4 if graph else 300, distance * 1.2, 100))
                for part, m in (("head", mh), ("torso", mt), ("limb", ml))
            },
            "health": health,
            "one_shot_avg": self.one_shot_avg(cfg, health, aiming),
            "pelletcount": pellets,
            "spread": s.get("spread"),
            "centerspread": s.get("centerspread"),
            "hipfirespread": s.get("hipfirespread"),
            "aimspeed": s.get("aimspeed"),
            "walkspeed": s.get("walkspeed"),
            "zoom": s.get("zoom"),
            "ammotype": s.get("ammotype"),
            "penetrationdepth": s.get("penetrationdepth"),
            "recoildelay": s.get("recoildelay"),
            "heatfireratekick": s.get("heatfireratekick"),
            "firecap": s.get("firecap"),
            "forcecap": bool(s.get("forcecap")),
            "aimedfirerate": s.get("aimedfirerate"),
            "burstfirerate": s.get("burstfirerate"),
            "variablefirerate": bool(s.get("variablefirerate")),
        }

    def diff(self):
        """Changelog live -> test place (kept until either data set changes)."""
        from .diff import changelog_for_sources
        key = [p.stat().st_mtime if p.exists() else None for p in (source_paths(s)[0] for s in SOURCES)]
        if self.__dict__.get("_diff", (None,))[0] != key:
            self._diff = (key, _clean(changelog_for_sources()))
        return self._diff[1]

    MAX_BULLETS = 3_000_000   # per request (runs x shots x pellets); keeps memory and time sane
    CHUNK_BULLETS = 250_000

    def _simulate_chunked(self, cfg, st, body):
        """Run big mag-dump batches in chunks so memory stays small, a newer
        request from the page cancels an older one, and absurd sizes are capped."""
        plan_n = len(plan_shots(cfg, st).fire_times) or 1
        pellets = int(cfg.stats.get("pelletcount") or 1)
        per_run = plan_n * pellets
        capped = None
        max_runs = max(1, self.MAX_BULLETS // per_run)
        if st.runs > max_runs:
            capped = st.runs
            st.runs = max_runs
        is_dump = bool(body.get("dump"))
        if is_dump:
            with self.lock:
                self.dump_gen += 1
                gen = self.dump_gen
        chunk = max(1, self.CHUNK_BULLETS // per_run)
        if st.runs <= chunk:
            return simulate(cfg, st), capped
        results = []
        done = 0
        k = 0
        while done < st.runs:
            if is_dump and self.dump_gen != gen:
                raise Cancelled()
            sub = copy.copy(st)
            sub.runs = min(chunk, st.runs - done)
            sub.seed = None if st.seed is None else st.seed + 1000003 * k
            sub.record_track = st.record_track and k == 0
            results.append(simulate(cfg, sub))
            done += sub.runs
            k += 1
        r0 = results[0]
        return SimResult(r0.plan,
                         np.concatenate([r.impacts for r in results]),
                         np.concatenate([r.parts for r in results]),
                         np.concatenate([r.damage for r in results]),
                         np.concatenate([r.travel_time for r in results]),
                         r0.track, r0.target_cy, r0.dmg_values), capped

    def run_sim(self, body):
        weapon = body["weapon"]
        atts = {k: v for k, v in (body.get("attachments") or {}).items() if v}
        settings = body.get("settings") or {}
        runs = int(body.get("runs", 1))
        cfg = self.gd.compile(weapon, atts)
        st = self.settings_from(settings, runs=runs, record_track=bool(body.get("track")))
        t0 = time.time()
        res, capped = self._simulate_chunked(cfg, st, body)
        comp = float(settings.get("compensation", 0)) / 100.0
        path = None
        if comp > 0:
            if res.track:
                path, mtrack, mtail = mean_path(cfg, st, track=True)
            else:
                path, mtrack, mtail = mean_path(cfg, st), None, None
            apply_compensation(res, path, comp)
            if res.track and mtrack:
                # The shooter pulls against the average recoil continuously, so
                # the replay camera / gun get the same counter-movement: the
                # average path over time (it recovers back to 0 like the springs).
                # Appended to each row: [comp x, comp y] in studs at the target.
                mt = np.array([[r[0], r[1], r[2]] for r in mtrack])
                for row in res.track:
                    cx = float(np.interp(row[0], mt[:, 0], mt[:, 1])) * comp
                    cy = float(np.interp(row[0], mt[:, 0], mt[:, 2])) * comp
                    row[1] -= cx
                    row[2] -= cy
                    row += [round(cx, 5), round(cy, 5)]
                if res.tail and mtail:
                    res.tail["comp"] = {"amount": comp, "tail": mtail}
        summ = summarize(res, st, st.health)
        out = {"summary": summ, "elapsed": round(time.time() - t0, 3), "runs": st.runs, "capped_from": capped,
               "target_cy": res.target_cy, "distance": st.distance,
               "fire_times": res.plan.sample_times, "firemode": res.plan.label}
        show = min(runs, int(body.get("return_runs", 1)))
        out["impacts"] = res.impacts[:show].round(4)
        out["parts"] = res.parts[:show]
        if res.track:
            out["track"] = res.track
            out["tail"] = res.tail
        if runs > 1 or body.get("heatmap"):
            hb = body.get("heat_bounds")
            if not hb:
                hb = [[-4.5, 4.5], [res.target_cy - 3.6, res.target_cy + 2.9]]
            out["heatmap"] = heatmap(res, hb, bins=tuple(body.get("heat_bins", (90, 130))))
            # point cloud sample for the pattern view
            flat = res.impacts.reshape(-1, 2)
            fin = flat[np.isfinite(flat).all(axis=1)]
            if len(fin) > 30000:
                idx = np.random.default_rng(0).choice(len(fin), 30000, replace=False)
                fin = fin[idx]
            out["cloud"] = fin.round(3)
        return _clean(out)


def _file(body):
    """Turn table(s) built by the page into a downloadable .xlsx / .csv."""
    sheets = body.get("sheets") or []
    fmt = body.get("format", "xlsx")
    name = "".join(ch for ch in str(body.get("name") or "recoilsim") if ch.isalnum() or ch in " -_().") or "recoilsim"
    if fmt == "csv":
        data, ctype, ext = to_csv(sheets[0]), "text/csv; charset=utf-8", "csv"
    else:
        data = to_xlsx(sheets)
        ctype, ext = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"
    return 200, data, ctype, {"Content-Disposition": f'attachment; filename="{name}.{ext}"', "Cache-Control": "no-store"}


def get(app, path, q):
    if path == "/api/catalog":
        app.reload_if_updated()
        return (200, {"classes": app.gd.catalog(), "meta": app.gd.meta,
                                "source": app.source, "sources": {k: source_info(k) for k in SOURCES},
                                "source_locked": bool(app.fixed_path), "version": app.version,
                                "metrics": METRICS, "aim_points": AIM_POINTS,
                                "stances": list(STANCE_STABILITY), "slots": SLOTS,
                                "hitboxes": [list(h) for h in HITBOXES],
                                "default_excludes": default_exclude_map(app.gd), "hitbox_radius": HITBOX_RADIUS})
    if path == "/api/attachments_all":
        return (200, app.all_attachments())
    if path == "/api/weapon":
        return (200, _clean(app.weapon_info(q["name"])))
    if path == "/api/job":
        job = app.jobs.get(q.get("id"))
        if not job:
            return (404, {"error": "unknown job"})
        if isinstance(job, BatchJob):
            return (200, _clean(job.status(with_table=q.get("table") == "1")))
        return (200, _clean(job.status()))
    return 404, {"error": "unknown endpoint"}


def post(app, path, q, raw, body):
    if path == "/api/source":
        try:
            app.switch(body.get("source"))
        except ValueError as e:
            return (400, {"error": str(e)})
        return (200, {"ok": True, "source": app.source, "weapons": len(app.gd.weapon_names())})
    if path == "/api/import_sheet":
        # a sheet exported before (CSV / TSV / .xlsx) back into the export preview
        if len(raw) > 30_000_000:
            return (413, {"error": "file too large"})
        try:
            return (200, _clean(read_sheet(raw, q.get("name", "sheet"))))
        except Exception as e:
            return (400, {"error": f"Couldn't read that file: {e}"})
    # edited recoil and stats (Recoil and Gun stats tabs) come with every request's settings
    if isinstance(body.get("settings"), dict):
        app.gd.set_edits(body["settings"])
    if path == "/api/weapon":
        return (200, _clean(app.weapon_info(body["name"])))
    if path == "/api/gunstats":
        # every stat of a gun, for the Gun stats tab
        return (200, _clean(stat_table(app.gd, body["weapon"], {k: v for k, v in (body.get("attachments") or {}).items() if v})))
    if path == "/api/gunstats/check":
        try:
            return (200, {"value": stat_clean(body["key"], body.get("value"), stat_game(app.gd, body["weapon"], body["key"]))})
        except ValueError as e:
            return (400, {"error": str(e)})
    if path == "/api/gunstats/lua":
        text, missing = stat_to_lua(app.gd, body["weapon"], body.get("extra"))
        return (200, {"text": text, "missing": missing})
    if path == "/api/gunstats/parse":
        try:
            return (200, _clean(stat_read(app.gd, body["weapon"], body.get("text") or "")))
        except ValueError as e:
            return (400, {"error": f"Couldn't read those stats: {e}"})
    if path == "/api/gunstats/blank":
        return (200, {"edit": stat_blank(app.gd, body["weapon"])})
    if path == "/api/diff":
        try:
            return (200, app.diff())
        except ValueError as e:
            return (400, {"error": str(e)})
    if path == "/api/recoil":
        # the game's own recoil of a gun (for the Recoil tab), and its text form
        base = app.gd.base_recoil(body["weapon"])
        return (200, {"recoil": base})
    if path == "/api/recoil/lua":
        return (200, {"text": to_lua(sanitize(body["recoil"]))})
    if path == "/api/recoil/parse":
        try:
            return (200, {"recoil": from_lua(body.get("text") or "")})
        except ValueError as e:
            return (400, {"error": f"Couldn't read that recoil: {e}"})
    if path == "/api/recoil/path":
        from .recoil_fit import preview_path
        return (200, _clean(preview_path(app.gd, body)))
    if path == "/api/recoil/fit":
        from .recoil_fit import fit_recoil
        try:
            return (200, _clean(fit_recoil(app.gd, body)))
        except ValueError as e:
            return (400, {"error": str(e)})
    if path == "/api/model":
        atts = {k: v for k, v in (body.get("attachments") or {}).items() if v}
        key = (body["weapon"], tuple(sorted(atts.items())), app.gd.stat_sig(body["weapon"]))
        if key not in app.scene_cache:
            app.scene_cache[key] = weapon_scene(app.gd, app.models, body["weapon"], atts)
            if len(app.scene_cache) > 64:
                app.scene_cache.pop(next(iter(app.scene_cache)))
        return (200, _clean({"scene": app.scene_cache[key]}))
    if path == "/api/oneshot_info":
        # most one-shot damage per part for a setup (conversions can change it)
        cfg = app.gd.compile(body["weapon"], {k: v for k, v in (body.get("attachments") or {}).items() if v})
        return (200, _clean({"oneshot_damage": one_shot_damage(cfg.stats),
                                       "pellets": int(cfg.stats.get("pelletcount") or 1)}))
    if path == "/api/stats":
        return (200, _clean(app.stats_summary(body["weapon"], {k: v for k, v in (body.get("attachments") or {}).items() if v}, float(body.get("distance", 50)), float(body.get("health", 100)), bool(body.get("aiming", True)))))
    if path == "/api/simulate":
        return (200, app.run_sim(body))
    if path == "/api/optimize":
        job = app.jobs.start(app.gd, body)
        return (200, {"id": job.id})
    if path == "/api/optimize/cancel":
        app.jobs.cancel(body.get("id"))
        return (200, {"ok": True})
    if path == "/api/export/stats":
        return (200, _clean(gun_stats_sheet(app.gd, body.get("classes"), body.get("distances") or (0, 50, 100, 200),
                                                      float(body.get("health", 100)), body.get("groups"))))
    if path == "/api/batch":
        job = app.jobs.launch(BatchJob(app.gd, body), "batch")
        return (200, {"id": job.id})
    if path == "/api/export/file":
        return _file(body)
    if path == "/api/attachment_groups":
        return (200, _clean(app.attachment_groups(body["weapon"], body.get("locked") or {})))
    return 404, {"error": "unknown endpoint"}


def handle(app, method, path, q=None, raw=b""):
    """One request -> (status, payload[, content type, extra headers]). The payload
    is a JSON-able object, or bytes when a content type is given."""
    import json
    import traceback
    q = q or {}
    try:
        if method == "GET":
            return get(app, path, q)
        body = {} if path == "/api/import_sheet" else json.loads(raw.decode("utf-8") or "{}")
        return post(app, path, q, raw, body)
    except Cancelled:
        return 409, {"error": "cancelled"}
    except (ConnectionError, BrokenPipeError):
        raise
    except Exception as e:
        traceback.print_exc()
        return 500, {"error": f"{type(e).__name__}: {e}"}
