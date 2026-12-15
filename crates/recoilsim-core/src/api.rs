//! Every request the page sends the engine (`Engine::request`), answered exactly as
//! recoilsim/webapi.py did (the golden tests hold it to that). Whoever runs the engine (the site's
//! workers, the local app) answers the few that are about the app around it: which data set,
//! jobs' status, the changelog file.

use serde_json::{Map, Value, json};

use crate::analysis::{
    apply_compensation, heatmap, mean_path, one_shot_averages, one_shot_damage, one_shot_damage_json, summarize,
};
use crate::evaluate::{evaluate, seed_words};
use crate::gamedata::{Atts, Config, GameData, atts_from_json};
use crate::np;
use crate::plan::{SimSettings, firemodes, firemode_label, plan_shots};
use crate::pyround::{np_round, round};
use crate::simulate::{SimResult, damage_graph, interpolate_damage, simulate};
use crate::value::{jget_or, jnum, jtruthy};

#[derive(Debug)]
pub struct ApiError {
    pub code: u16,
    pub msg: String,
}

fn err(code: u16, msg: impl Into<String>) -> ApiError {
    ApiError { code, msg: msg.into() }
}

pub const MAX_BULLETS: usize = 3_000_000;
pub const CHUNK_BULLETS: usize = 250_000;

pub struct Engine {
    pub gd: GameData,
    entropy: u64,
    /// the edits (Recoil / Gun stats tabs) the game data has in now, as the request sent them
    edit_sig: String,
    /// the Gun stats tab's edits, checked (stat_edit.sanitize): {weapon: {key: value}}
    pub stat_overrides: std::collections::HashMap<String, Map<String, Value>>,
    /// what /api/catalog says about the app around the engine: source, sources, source_locked,
    /// version (set by whoever runs it: the site's worker, the local app)
    pub host: Map<String, Value>,
    all_atts: Option<Value>,
}

fn body_atts(body: &Value) -> Atts {
    atts_from_json(body.get("attachments"))
}


fn f_or(s: &Map<String, Value>, k: &str, d: f64) -> f64 {
    match s.get(k) {
        None => d,
        Some(Value::String(t)) => t.trim().parse().unwrap_or(d),
        Some(v) => jnum(v).unwrap_or(d),
    }
}

/// An answer to any request: code, bytes, content type and extra headers.
pub struct Reply {
    pub code: u16,
    pub body: Vec<u8>,
    pub ctype: String,
    pub extra: Map<String, Value>,
}

impl Reply {
    fn json(code: u16, v: &Value) -> Reply {
        Reply { code, body: v.to_string().into_bytes(), ctype: "application/json".into(), extra: Map::new() }
    }
}

/// A sanitize error as webapi's 500 shows it: "ValueError: ..." unless it says what it is.
pub fn py_err(e: String) -> String {
    if e.starts_with("AttributeError: ") { e } else { format!("ValueError: {e}") }
}

fn need_str<'a>(body: &'a Value, k: &str) -> Result<&'a str, ApiError> {
    body.get(k).and_then(Value::as_str).ok_or_else(|| err(500, format!("KeyError: '{k}'")))
}

impl Engine {
    pub fn new(gd: GameData) -> Engine {
        Engine {
            gd,
            entropy: 0x9e37_79b9_7f4a_7c15,
            edit_sig: String::new(),
            stat_overrides: Default::default(),
            host: Map::new(),
            all_atts: None,
        }
    }

    /// Any request (webapi.handle): method, path, query, raw body -> the answer. JSON bodies go
    /// to `handle`; this adds the GETs and the requests whose body or answer isn't JSON.
    pub fn request(&mut self, method: &str, path: &str, q: &Map<String, Value>, raw: &[u8]) -> Reply {
        let r = self.request_inner(method, path, q, raw);
        r.unwrap_or_else(|e| Reply::json(e.code, &json!({"error": e.msg})))
    }

    fn request_inner(&mut self, method: &str, path: &str, q: &Map<String, Value>, raw: &[u8]) -> Result<Reply, ApiError> {
        let qs = |k: &str| q.get(k).and_then(Value::as_str);
        if method == "GET" {
            return match path {
                "/api/catalog" => Ok(Reply::json(200, &self.catalog())),
                "/api/attachments_all" => Ok(Reply::json(200, &self.all_attachments())),
                "/api/weapon" => {
                    let name = qs("name").ok_or_else(|| err(500, "KeyError: 'name'"))?.to_string();
                    if !self.gd.has_weapon(&name) {
                        return Err(err(500, format!("KeyError: '{name}'")));
                    }
                    Ok(Reply::json(200, &self.weapon_info(&name)?))
                }
                _ => Err(err(404, "unknown endpoint")),
            };
        }
        if path == "/api/import_sheet" {
            // a sheet exported before (CSV / TSV / .xlsx) back into the export preview
            if raw.len() > 30_000_000 {
                return Err(err(413, "file too large"));
            }
            return crate::sheets::read_sheet(raw, qs("name").unwrap_or("sheet"))
                .map(|v| Reply::json(200, &clean(v)))
                .map_err(|e| err(400, format!("Couldn't read that file: {e}")));
        }
        let body: Value = if raw.iter().all(u8::is_ascii_whitespace) {
            json!({})
        } else {
            serde_json::from_slice(raw).map_err(|e| err(500, format!("JSONDecodeError: {e}")))?
        };
        if path == "/api/export/file" {
            let (data, ctype, extra) = crate::sheets::file(&body).map_err(|e| err(500, e))?;
            return Ok(Reply { code: 200, body: data, ctype, extra });
        }
        self.handle(method, path, &body).map(|v| Reply::json(200, &v))
    }

    /// /api/catalog: the guns by class and what the page needs to know about the engine.
    pub fn catalog(&mut self) -> Value {
        let classes: Map<String, Value> =
            crate::batch::catalog(&self.gd).into_iter().map(|(c, l)| (c, Value::Array(l))).collect();
        let metrics: Map<String, Value> = ["accuracy", "ttk", "damage", "dps", "headshots", "hits", "stk_torso", "stk_head", "stk_limb"]
            .iter()
            .filter_map(|m| crate::search::metric_info(m).map(|(l, lower)| (m.to_string(), json!({"label": l, "better": if lower { "lower" } else { "higher" }}))))
            .collect();
        let aim: Map<String, Value> = crate::simulate::AIM_POINTS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let hitboxes: Vec<Value> = crate::simulate::HITBOXES.iter().map(|h| json!([h.0, h.1, h.2, h.3, h.4, h.5])).collect();
        let h = |k: &str, d: Value| self.host.get(k).cloned().unwrap_or(d);
        json!({
            "classes": classes, "meta": self.gd.meta, "source": h("source", json!("prod")), "sources": h("sources", json!({})),
            "source_locked": h("source_locked", json!(false)), "version": h("version", Value::Null),
            "metrics": metrics, "aim_points": aim, "stances": ["stand", "crouch", "prone"], "slots": crate::gamedata::SLOTS,
            "hitboxes": hitboxes, "default_excludes": crate::batch::default_exclude_map(&self.gd),
            "hitbox_radius": crate::simulate::HITBOX_RADIUS,
        })
    }

    /// webapi.App.all_attachments: every attachment any gun can use, per slot, with the guns
    /// that use it (for the every-gun export's exclusions and locks).
    pub fn all_attachments(&mut self) -> Value {
        if let Some(v) = &self.all_atts {
            return v.clone();
        }
        use crate::gamedata::{SLOTS, class_index};
        // (slot, name) -> name, displayname, gun display names, gun ids; in the order first seen
        let mut seen: Vec<((String, String), String, Vec<String>, Vec<String>)> = vec![];
        let mut at: std::collections::HashMap<(String, String), usize> = Default::default();
        for w in self.gd.weapon_names() {
            let disp = self.gd.raw_displayname(&w);
            for (slot, opts) in self.gd.attachment_options(&w) {
                for o in opts.as_array().into_iter().flatten() {
                    let key = (slot.clone(), o["name"].as_str().unwrap_or("").to_string());
                    let i = *at.entry(key.clone()).or_insert_with(|| {
                        seen.push((key.clone(), o["displayname"].as_str().unwrap_or("").to_string(), vec![], vec![]));
                        seen.len() - 1
                    });
                    seen[i].2.push(disp.clone());
                    seen[i].3.push(w.clone());
                }
            }
        }
        let mut out: Map<String, Value> = SLOTS.iter().map(|s| (s.to_string(), json!([]))).collect();
        let mut lists: Vec<Vec<(usize, String, Value)>> = vec![vec![]; SLOTS.len()];
        for ((slot, name), dn, guns, ids) in seen {
            let Some(si) = SLOTS.iter().position(|s| *s == slot) else { continue };
            let mut gun_list = guns.clone();
            gun_list.sort();
            let mut pairs: Vec<(String, String)> = ids.into_iter().zip(guns.iter().cloned()).collect();
            pairs.sort_by(|a, b| {
                let (ca, cb) = (self.gd.weapon_class(&a.0), self.gd.weapon_class(&b.0));
                (class_index(&ca), &ca).cmp(&(class_index(&cb), &cb)).then_with(|| self.gd.cmp_rank(&a.0, &b.0))
            });
            let e = json!({"name": name, "displayname": dn, "guns": guns.len(),
                           "only": if guns.len() == 1 { json!(guns[0]) } else { Value::Null },
                           "gun_list": gun_list, "gun_ids": pairs.iter().map(|(w, d)| json!([w, d])).collect::<Vec<_>>()});
            lists[si].push((guns.len(), dn.to_lowercase(), e));
        }
        for (si, mut l) in lists.into_iter().enumerate() {
            l.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            out.insert(SLOTS[si].to_string(), Value::Array(l.into_iter().map(|x| x.2).collect()));
        }
        let v = Value::Object(out);
        self.all_atts = Some(v.clone());
        v
    }

    /// GameData.set_edits: the edited recoil and stats a request's settings carry, checked as
    /// Python checks them, become the guns' own data (attachments still apply on top). Nothing
    /// is redone while the edits stay the same.
    pub fn set_edits_from(&mut self, settings: &Map<String, Value>) {
        let pick = |k: &str| settings.get(k).filter(|v| jtruthy(v)).cloned().unwrap_or_else(|| json!({}));
        let (ro, so) = (pick("recoil_overrides"), pick("stat_overrides"));
        let sig = format!("{ro}|{so}");
        if sig == self.edit_sig {
            return;
        }
        self.edit_sig = sig;
        let mut recoil = std::collections::HashMap::new();
        for (w, rec) in ro.as_object().into_iter().flatten() {
            if self.gd.has_weapon(w) && jtruthy(rec)
                && let Ok(c) = crate::edit::sanitize_recoil(rec)
            {
                recoil.insert(w.clone(), c);
            }
        }
        let mut stats = std::collections::HashMap::new();
        for (w, e) in so.as_object().into_iter().flatten() {
            if self.gd.has_weapon(w) {
                let e = crate::edit::sanitize_stats(&self.gd, w, e);
                if !e.is_empty() {
                    stats.insert(w.clone(), e);
                }
            }
        }
        let mut edits = std::collections::HashMap::new();
        let guns: std::collections::BTreeSet<&String> = recoil.keys().chain(stats.keys()).collect();
        for w in guns {
            let raw = &self.gd.raw_weapons[w.as_str()];
            let mut data = raw.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut anims = raw.get("anims").and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some(c) = recoil.get(w) {
                data.insert("recoil".into(), crate::edit::recoil_to_raw(c));
            }
            if let Some(e) = stats.get(w) {
                crate::edit::apply_stats(&mut data, &mut anims, e);
            }
            edits.insert(w.clone(), (Value::Object(data), anims));
        }
        self.stat_overrides = stats;
        self.gd.set_edits(edits);
    }

    /// A fresh random seed when the request gives none (the caller stirs in real entropy).
    fn fresh_seed(&mut self) -> Vec<u32> {
        // splitmix64
        self.entropy = self.entropy.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.entropy;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        vec![z as u32, (z >> 32) as u32]
    }

    pub fn stir(&mut self, entropy: u64) {
        self.entropy ^= entropy;
    }

    fn compile(&mut self, weapon: &str, atts: &Atts) -> Result<std::rc::Rc<Config>, ApiError> {
        self.gd.compile(weapon, atts).ok_or_else(|| err(500, format!("KeyError: '{weapon}'")))
    }

    /// webapi.App.settings_from
    pub fn settings_from(&mut self, s: &Map<String, Value>, runs: f64, record_track: bool) -> SimSettings {
        let opt_f = |k: &str| -> Option<f64> {
            match s.get(k) {
                None | Some(Value::Null) => None,
                Some(Value::String(t)) if t.is_empty() => None,
                Some(Value::String(t)) => t.trim().parse().ok(),
                Some(v) => jnum(v),
            }
        };
        let truthy_f = |k: &str| s.get(k).filter(|v| jtruthy(v)).and_then(|v| match v {
            Value::String(t) => t.trim().parse().ok(),
            v => jnum(v),
        });
        let seed = match s.get("seed") {
            None | Some(Value::Null) => None,
            Some(Value::String(t)) if t.is_empty() => None,
            Some(v) => seed_words(v),
        };
        let holds = s.get("trigger_holds").filter(|v| jtruthy(v)).and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(|h| {
                    let h = h.as_array()?;
                    Some((h.first().and_then(jnum)?, h.get(1).and_then(jnum)))
                })
                .collect()
        });
        SimSettings {
            distance: f_or(s, "distance", 50.0),
            aiming: s.get("aiming").map(jtruthy).unwrap_or(true),
            stance: s.get("stance").and_then(Value::as_str).unwrap_or("stand").to_string(),
            firemode_index: f_or(s, "firemode_index", 0.0) as i64,
            firemode_label: s.get("firemode_label").and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string),
            shots: truthy_f("shots").map(|x| x as i64),
            fps: f_or(s, "fps", 60.0),
            trigger_rpm: truthy_f("trigger_rpm"),
            aim_point: s.get("aim_point").and_then(Value::as_str).unwrap_or("torso").to_string(),
            aim_offset: opt_f("aim_offset"),
            gravity: s.get("gravity").map(jtruthy).unwrap_or(true),
            health: f_or(s, "health", 100.0),
            runs: (runs as i64).clamp(1, 200_000) as usize,
            seed,
            record_track,
            keep_rays: false,
            trigger_holds: holds,
            track_end: truthy_f("track_end"),
            track_start: truthy_f("track_start"),
            controller: s.get("controller").map(jtruthy).unwrap_or(false),
        }
    }

    /// webapi.App._simulate_chunked: big batches in chunks (seed + 1000003 k), capped.
    fn simulate_chunked(&mut self, cfg: &Config, st: &mut SimSettings) -> (SimResult, Option<usize>) {
        let plan_n = plan_shots(cfg, st).fire_times.len().max(1);
        let pellets = (jget_or(&cfg.stats, "pelletcount", 1.0) as i64).max(1) as usize;
        let per_run = plan_n * pellets;
        let mut capped = None;
        let max_runs = (MAX_BULLETS / per_run).max(1);
        if st.runs > max_runs {
            capped = Some(st.runs);
            st.runs = max_runs;
        }
        let chunk = (CHUNK_BULLETS / per_run).max(1);
        if st.runs <= chunk {
            if st.seed.is_none() {
                st.seed = Some(self.fresh_seed());
            }
            return (simulate(cfg, st), capped);
        }
        let mut results: Vec<SimResult> = vec![];
        let (mut done, mut k) = (0usize, 0u32);
        while done < st.runs {
            let mut sub = st.clone();
            sub.runs = chunk.min(st.runs - done);
            sub.seed = match &st.seed {
                None => Some(self.fresh_seed()),
                Some(w) => Some(seed_add(w, 1_000_003u64 * k as u64)),
            };
            sub.record_track = st.record_track && k == 0;
            results.push(simulate(cfg, &sub));
            done += sub.runs;
            k += 1;
        }
        let mut r0 = results.remove(0);
        for r in results {
            r0.impacts.extend(r.impacts);
            r0.parts.extend(r.parts);
            r0.damage.extend(r.damage);
            r0.travel_time.extend(r.travel_time);
            r0.runs += r.runs;
        }
        r0.tail = None;
        r0.rays = None;
        (r0, capped)
    }

    /// webapi.App.run_sim (/api/simulate)
    pub fn run_sim(&mut self, body: &Value) -> Result<Value, ApiError> {
        let weapon = body.get("weapon").and_then(Value::as_str).ok_or_else(|| err(500, "KeyError: 'weapon'"))?;
        let atts = body_atts(body);
        let empty = Map::new();
        let settings = body.get("settings").and_then(Value::as_object).unwrap_or(&empty);
        let runs = body.get("runs").and_then(jnum).unwrap_or(1.0);
        let cfg = self.compile(weapon, &atts)?;
        let mut st = self.settings_from(settings, runs, body.get("track").is_some_and(jtruthy));
        let (mut res, capped) = self.simulate_chunked(&cfg, &mut st);
        let comp = f_or(settings, "compensation", 0.0) / 100.0;
        if comp > 0.0 {
            let (path, mtrack, mtail) = mean_path(&cfg, &st, !res.track.is_empty());
            apply_compensation(&mut res, &path, comp);
            if !res.track.is_empty() && !mtrack.is_empty() {
                let mt0: Vec<f64> = mtrack.iter().map(|r| r[0]).collect();
                let mt1: Vec<f64> = mtrack.iter().map(|r| r[1]).collect();
                let mt2: Vec<f64> = mtrack.iter().map(|r| r[2]).collect();
                for row in res.track.iter_mut() {
                    let cx = np::interp(row[0], &mt0, &mt1) * comp;
                    let cy = np::interp(row[0], &mt0, &mt2) * comp;
                    row[1] -= cx;
                    row[2] -= cy;
                    row.push(round(cx, 5));
                    row.push(round(cy, 5));
                }
                if let (Some(tail), Some(mtail)) = (res.tail.as_mut(), mtail) {
                    tail["comp"] = json!({"amount": comp, "tail": mtail});
                }
            }
        }
        let summ = summarize(&res, &st, st.health);
        let mut out = json!({
            "summary": summ, "elapsed": 0.0, "runs": st.runs, "capped_from": capped,
            "target_cy": res.target_cy, "distance": st.distance,
            "fire_times": res.plan.sample_times, "firemode": res.plan.label,
        });
        let show = (runs as i64).min(body.get("return_runs").and_then(jnum).unwrap_or(1.0) as i64).max(0) as usize;
        let show = show.min(res.runs);
        let (ss, pp) = (res.shots, res.pellets);
        let mut imp = vec![];
        let mut parts = vec![];
        for r in 0..show {
            let mut si = vec![];
            let mut sp = vec![];
            for s in 0..ss {
                let mut pi = vec![];
                let mut pq = vec![];
                for p in 0..pp {
                    let b = res.idx(r, s, p);
                    pi.push(json!([fin(np_round(res.impacts[b * 2], 4)), fin(np_round(res.impacts[b * 2 + 1], 4))]));
                    pq.push(json!(res.parts[b]));
                }
                si.push(Value::Array(pi));
                sp.push(Value::Array(pq));
            }
            imp.push(Value::Array(si));
            parts.push(Value::Array(sp));
        }
        out["impacts"] = Value::Array(imp);
        out["parts"] = Value::Array(parts);
        if !res.track.is_empty() {
            out["track"] = clean(json!(res.track));
            out["tail"] = res.tail.clone().unwrap_or(Value::Null);
        }
        if runs > 1.0 || body.get("heatmap").is_some_and(jtruthy) {
            let hb = match body.get("heat_bounds").filter(|v| jtruthy(v)).and_then(Value::as_array) {
                Some(b) if b.len() == 2 => {
                    let g = |v: &Value, i: usize| v.get(i).and_then(jnum).unwrap_or(0.0);
                    [[g(&b[0], 0), g(&b[0], 1)], [g(&b[1], 0), g(&b[1], 1)]]
                }
                _ => [[-4.5, 4.5], [res.target_cy - 3.6, res.target_cy + 2.9]],
            };
            let bins = match body.get("heat_bins").and_then(Value::as_array) {
                Some(b) if b.len() == 2 => (b[0].as_u64().unwrap_or(90) as usize, b[1].as_u64().unwrap_or(130) as usize),
                _ => (90, 130),
            };
            out["heatmap"] = heatmap(&res, hb, bins);
            let nb = res.impacts.len() / 2;
            let mut fin_idx: Vec<usize> =
                (0..nb).filter(|b| res.impacts[b * 2].is_finite() && res.impacts[b * 2 + 1].is_finite()).collect();
            if fin_idx.len() > 30000 {
                // a fixed random sample of 30000 for the point cloud (display only)
                // (np.random.default_rng(0).choice(len(fin), 30000, replace=False), as webapi.py)
                let pick = crate::rng::Generator::new(0).choice_no_replace(fin_idx.len(), 30000);
                fin_idx = pick.into_iter().map(|i| fin_idx[i]).collect();
            }
            out["cloud"] = Value::Array(
                fin_idx
                    .iter()
                    .map(|b| json!([np_round(res.impacts[b * 2], 3), np_round(res.impacts[b * 2 + 1], 3)]))
                    .collect(),
            );
        }
        Ok(clean(out))
    }

    /// webapi.App.stats_summary (/api/stats)
    pub fn stats_summary(&mut self, body: &Value) -> Result<Value, ApiError> {
        let weapon = body.get("weapon").and_then(Value::as_str).ok_or_else(|| err(500, "KeyError: 'weapon'"))?;
        let atts = body_atts(body);
        let distance = body.get("distance").and_then(jnum).unwrap_or(50.0);
        let health = body.get("health").and_then(jnum).unwrap_or(100.0);
        let aiming = body.get("aiming").map(jtruthy).unwrap_or(true);
        let cfg = self.compile(weapon, &atts)?;
        let s = &cfg.stats;
        let graph = damage_graph(&cfg);
        let dmg = interpolate_damage(&graph, distance);
        let (mh, mt, ml) = (jget_or(s, "multhead", 1.0), jget_or(s, "multtorso", 1.0), jget_or(s, "multlimb", 1.0));
        let pellets = jget_or(s, "pelletcount", 1.0).trunc();
        let stk = |d: f64| if d > 0.0 { json!((health / d - 1e-9).ceil()) } else { Value::Null };
        let g = |k: &str| s.get(k).cloned().unwrap_or(Value::Null);
        let max_d = (if graph.is_empty() { 300.0 } else { graph[graph.len() - 1].0 * 1.4 }).max(distance * 1.2).max(100.0);
        let mut bands = Map::new();
        for (part, m) in [("head", mh), ("torso", mt), ("limb", ml)] {
            bands.insert(part.into(), stk_bands(&graph, m, pellets, health, max_d));
        }
        // average one-shot range per part (first shot, every pellet's spread counted)
        let st = SimSettings {
            distance: 50.0,
            aiming,
            runs: 1500,
            seed: Some(vec![4242]),
            shots: Some(1),
            gravity: false,
            keep_rays: true,
            ..SimSettings::default()
        };
        let osa = one_shot_averages(&simulate(&cfg, &st), &cfg, health, None, &mut Default::default());
        let single = pellets == 1.0;
        let out = json!({
            "displayname": cfg.displayname,
            "firerate": g("firerate"),
            "firemodes": firemodes(s).iter().map(firemode_label).collect::<Vec<_>>(),
            "magsize": g("magsize"), "sparerounds": g("sparerounds"), "bulletspeed": g("bulletspeed"),
            "damageGraph": s.get("damageGraph").filter(|v| jtruthy(v)).cloned().unwrap_or(json!([])),
            "damage_here": {"base": dmg, "head": dmg * mh, "torso": dmg * mt, "limb": dmg * ml},
            "shots_to_kill": {"head": if single { stk(dmg * mh) } else { Value::Null },
                              "torso": if single { stk(dmg * mt) } else { Value::Null },
                              "limb": if single { stk(dmg * ml) } else { Value::Null }},
            "multhead": mh, "multtorso": mt, "multlimb": ml,
            "stk_bands": bands,
            "health": health,
            "one_shot_avg": osa,
            "pelletcount": pellets,
            "spread": g("spread"), "centerspread": g("centerspread"), "hipfirespread": g("hipfirespread"),
            "aimspeed": g("aimspeed"), "walkspeed": g("walkspeed"), "zoom": g("zoom"), "ammotype": g("ammotype"),
            "penetrationdepth": g("penetrationdepth"), "recoildelay": g("recoildelay"),
            "heatfireratekick": g("heatfireratekick"), "firecap": g("firecap"),
            "forcecap": s.get("forcecap").is_some_and(jtruthy), "aimedfirerate": g("aimedfirerate"),
            "burstfirerate": g("burstfirerate"), "variablefirerate": s.get("variablefirerate").is_some_and(jtruthy),
        });
        Ok(clean(out))
    }

    /// One search candidate (optimizer._eval_task): JSON args in, JSON result out; the First STK
    /// kill matrix comes back separately as bytes.
    pub fn eval_task(&mut self, args: &Value) -> Result<(Value, Option<Vec<u8>>), ApiError> {
        let a = args.as_array().ok_or_else(|| err(400, "eval: args"))?;
        let weapon = a.first().and_then(Value::as_str).ok_or_else(|| err(400, "eval: weapon"))?;
        let atts = atts_from_json(a.get(1));
        let empty = Map::new();
        let settings = a.get(2).and_then(Value::as_object).unwrap_or(&empty);
        self.set_edits_from(settings);
        let metric = a.get(3).and_then(Value::as_str).unwrap_or("accuracy");
        let runs = a.get(4).and_then(jnum).unwrap_or(200.0) as usize;
        let seed = a.get(5).and_then(seed_words);
        let seed = match seed {
            Some(s) => Some(s),
            None => Some(self.fresh_seed()),
        };
        let ws = a.get(6).is_some_and(jtruthy);
        let e = evaluate(&mut self.gd, weapon, &atts, settings, metric, runs, seed, ws).map_err(|m| err(500, m))?;
        let k = e.k.as_ref().map(|(_, _, m)| m.iter().map(|b| *b as u8).collect());
        let mut j = e.to_json();
        if let Some((n, g, _)) = &e.k {
            j["K"] = json!({"n": n, "g": g});
        }
        Ok((clean(j), k))
    }

    pub fn handle(&mut self, method: &str, path: &str, body: &Value) -> Result<Value, ApiError> {
        if method != "POST" {
            return Err(err(404, "unknown endpoint"));
        }
        // /api/weapon names its gun "name"
        let key = if path == "/api/weapon" { "name" } else { "weapon" };
        let weapon = body.get(key).and_then(Value::as_str).unwrap_or("");
        // edited recoil and stats (Recoil and Gun stats tabs) come with every request's settings
        if let Some(s) = body.get("settings").and_then(Value::as_object) {
            self.set_edits_from(s);
        }
        if !weapon.is_empty() && !self.gd.has_weapon(weapon) {
            return Err(err(500, format!("KeyError: '{weapon}'")));
        }
        match path {
            "/api/simulate" => self.run_sim(body),
            "/api/stats" => self.stats_summary(body),
            "/api/oneshot_info" => {
                let cfg = self.compile(weapon, &body_atts(body))?;
                let d = one_shot_damage(&cfg.stats);
                let _ = d;
                Ok(clean(json!({"oneshot_damage": one_shot_damage_json(&cfg.stats),
                                "pellets": jget_or(&cfg.stats, "pelletcount", 1.0).trunc()})))
            }
            "/api/weapon" if !weapon.is_empty() => self.weapon_info(weapon),
            "/api/model" if !weapon.is_empty() => {
                let atts = body_atts(body);
                let cfg = self.compile(weapon, &atts)?;
                let scene = crate::models::weapon_scene(&self.gd, weapon, &atts, &cfg.stats);
                Ok(clean(json!({"scene": scene})))
            }
            "/api/attachment_groups" if !weapon.is_empty() => self.attachment_groups(weapon, body),
            "/api/gunstats" if !weapon.is_empty() => self.stat_table(weapon, &body_atts(body)),
            "/api/gunstats/check" if !weapon.is_empty() => {
                let key = need_str(body, "key")?;
                let game = crate::edit::game_value(&self.gd, weapon, key);
                match crate::edit::clean(key, body.get("value").unwrap_or(&Value::Null), &game) {
                    Ok(v) => Ok(clean(json!({"value": v}))),
                    Err(e) => Err(err(400, e)),
                }
            }
            "/api/gunstats/lua" if !weapon.is_empty() => {
                let (text, missing) = crate::statlua::to_lua(&self.gd, self.stat_overrides.get(weapon), weapon, body.get("extra"));
                Ok(json!({"text": text, "missing": missing}))
            }
            "/api/gunstats/parse" if !weapon.is_empty() => {
                let text = body.get("text").and_then(Value::as_str).unwrap_or("");
                crate::statlua::read(&self.gd, weapon, text).map(clean).map_err(|e| err(400, format!("Couldn't read those stats: {e}")))
            }
            "/api/gunstats/blank" if !weapon.is_empty() => Ok(json!({"edit": crate::statlua::blank(&self.gd, weapon)})),
            "/api/export/stats" => Ok(clean(crate::batch::export_stats(self, body))),
            "/api/recoil" if !weapon.is_empty() =>Ok(json!({"recoil": crate::edit::base_recoil(&self.gd, weapon)})),
            "/api/recoil/lua" => {
                let rec = body.get("recoil").ok_or_else(|| err(500, "KeyError: 'recoil'"))?;
                let c = crate::edit::sanitize_recoil(rec).map_err(|e| err(500, py_err(e)))?;
                Ok(json!({"text": crate::edit::recoil_to_lua(&c)}))
            }
            "/api/recoil/path" if !weapon.is_empty() => crate::recoil_fit::preview_path(self, body).map_err(|(c, m)| err(c, m)),
            "/api/recoil/fit" if !weapon.is_empty() => crate::recoil_fit::fit_recoil(self, body).map_err(|(c, m)| err(c, m)),
            "/api/recoil/parse" => {
                let text = body.get("text").and_then(Value::as_str).unwrap_or("");
                crate::edit::recoil_from_lua(text)
                    .map(|r| json!({"recoil": r}))
                    .map_err(|e| err(400, format!("Couldn't read that recoil: {e}")))
            }
            _ => Err(err(404, "unknown endpoint")),
        }
    }

    /// stat_edit.table: every stat of a gun for the Gun stats tab: the game's value, the edited
    /// one, and what it comes to with the attachments on.
    pub fn stat_table(&mut self, weapon: &str, atts: &Atts) -> Result<Value, ApiError> {
        use crate::edit::{ANIMS, GROUPS, NOT_STATS, OTHER, RELOAD, STATS, anim_seconds, py_eq};
        let cfg = self.compile(weapon, atts)?;
        let bare = self.compile(weapon, &Atts::new())?;
        let raw = &self.gd.raw_weapons[weapon];
        let empty = Map::new();
        let edit = self.stat_overrides.get(weapon).unwrap_or(&empty);
        let data = raw.get("data").and_then(Value::as_object).unwrap_or(&empty);
        let mut rows: Vec<Vec<Value>> = vec![vec![]; GROUPS.len()];
        let mut unset = vec![];
        let null = Value::Null;
        let mut add = |group: &str, key: &str, label: &str, kind: &str, game: &Value, value: &Value, fin: &Value, plain: &Value| {
            let changed = !py_eq(fin, plain);
            let g = GROUPS.iter().position(|x| *x == group).unwrap_or(GROUPS.len() - 1);
            rows[g].push(json!({"key": key, "label": label, "kind": kind, "game": game, "value": value,
                                "edited": edit.contains_key(key), "final": if changed { fin.clone() } else { Value::Null },
                                "changed": changed}));
        };
        for (k, label, kind, _d, group) in STATS {
            let mut game = data.get(*k).cloned().unwrap_or(Value::Null);
            let mut value = edit.get(*k).or(data.get(*k)).cloned().unwrap_or(Value::Null);
            if *k == "multlimb" && game.is_null() && !edit.contains_key(*k) {
                game = json!(1);
                value = json!(1);
            }
            let fin = cfg.stats.get(*k).unwrap_or(&null);
            let plain = bare.stats.get(*k).unwrap_or(&null);
            if game.is_null() && value.is_null() && fin.is_null() {
                unset.push(json!({"key": k, "label": label, "kind": kind, "group": group}));
                continue;
            }
            add(group, k, label, kind, &game, &value, fin, plain);
        }
        let mut keys: Vec<&String> = data.keys().filter(|k| crate::edit::stat_def(k).is_none() && !NOT_STATS.contains(&k.as_str())).collect();
        keys.sort();
        for k in keys {
            let value = edit.get(k).unwrap_or(&data[k]);
            add(OTHER, k, k, "json", &data[k], value, cfg.stats.get(k).unwrap_or(&null), bare.stats.get(k).unwrap_or(&null));
        }
        let mut anims: Vec<(&String, &Value)> = raw.get("anims").and_then(Value::as_object).into_iter().flatten().collect();
        let pos = |n: &str| ANIMS.iter().position(|a| a.0 == n);
        anims.sort_by(|a, b| {
            let ka = (pos(a.0).is_none(), pos(a.0).unwrap_or(0), a.0);
            let kb = (pos(b.0).is_none(), pos(b.0).unwrap_or(0), b.0);
            ka.cmp(&kb)
        });
        for (n, a) in anims {
            let Some(t) = anim_seconds(Some(a)).filter(|t| *t != 0.0) else { continue };
            let key = format!("@{n}");
            let label = crate::edit::anim_label(n).map(str::to_string).unwrap_or_else(|| format!("{n} animation"));
            let tv = json!(t);
            add(if pos(n).is_some() { RELOAD } else { OTHER }, &key, &label, "sec", &tv, edit.get(&key).unwrap_or(&tv), &null, &null);
        }
        let groups: Vec<Value> = GROUPS
            .iter()
            .zip(rows)
            .filter(|(_, r)| !r.is_empty())
            .map(|(g, r)| json!({"name": g, "rows": r}))
            .collect();
        Ok(clean(json!({
            "weapon": weapon, "edited": edit.len(), "groups": groups, "unset": unset,
            "firemodes": cfg.stats.get("firemodes").cloned().unwrap_or(Value::Null),
            "conversion": if cfg.displayname != bare.displayname { json!(cfg.displayname) } else { Value::Null },
        })))
    }

    /// webapi.App.weapon_info: what the page shows and offers for a gun.
    pub fn weapon_info(&mut self, name: &str) -> Result<Value, ApiError> {
        let cfg = self.compile(name, &Atts::new())?;
        let stats = &cfg.stats;
        let pellets = jget_or(stats, "pelletcount", 1.0).trunc();
        let options = self.gd.attachment_options(name);
        // attachments that make a single-bullet gun fire pellets (buckshot conversions)
        let mut pellet_atts = vec![];
        if pellets <= 1.0 {
            for (slot, opts) in &options {
                for o in opts.as_array().into_iter().flatten() {
                    let att = o["name"].as_str().unwrap_or("").to_string();
                    if let Some(c) = self.gd.compile(name, &vec![(slot.clone(), att.clone())]) {
                        if jget_or(&c.stats, "pelletcount", 1.0).trunc() > 1.0 {
                            pellet_atts.push(json!({"slot": slot, "name": att}));
                        }
                    }
                }
            }
        }
        let description = stats.get("description").filter(|v| jtruthy(v)).cloned().unwrap_or_else(|| json!(""));
        Ok(clean(json!({
            "name": name,
            "displayname": cfg.displayname,
            "class": cfg.weapon_class,
            "rank": self.gd.unlock_rank(name),
            "test": self.gd.is_test_weapon(name),
            "description": description,
            "firemodes": firemodes(stats).iter().map(firemode_label).collect::<Vec<_>>(),
            "attachments": options,
            "conflicts": self.gd.conflicts(name),
            "oneshot_damage": one_shot_damage_json(stats),
            "pellets": pellets,
            "pellet_atts": pellet_atts,
        })))
    }

    /// webapi.App.attachment_groups: per free slot, the options that shoot the same (handling
    /// counts as a difference), and which change nothing.
    pub fn attachment_groups(&mut self, weapon: &str, body: &Value) -> Result<Value, ApiError> {
        use crate::gamedata::SLOTS;
        use crate::search::{Setup, slot_groups_gd};
        let empty = Map::new();
        let locked = body.get("locked").and_then(Value::as_object).unwrap_or(&empty);
        let base = Setup(
            locked
                .iter()
                .filter(|(k, v)| jtruthy(v) && SLOTS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())))
                .collect(),
        );
        let free: Vec<&str> = SLOTS.iter().copied().filter(|s| !locked.contains_key(*s)).collect();
        let groups = slot_groups_gd(&mut self.gd, weapon, &base, &free, None, true).map_err(|e| err(500, e))?;
        let mut out = Map::new();
        for s in &free {
            let lst: Vec<Value> = groups[*s]
                .iter()
                .map(|g| json!({"rep": g.rep, "members": g.members.iter().flatten().collect::<Vec<_>>(), "no_effect": g.no_effect}))
                .collect();
            out.insert(s.to_string(), Value::Array(lst));
        }
        Ok(clean(Value::Object(out)))
    }
}

/// webapi.App.stk_bands: shots-to-kill bands along range (every pellet hitting).
fn stk_bands(graph: &[(f64, f64)], mult: f64, pellets: f64, health: f64, max_d: f64) -> Value {
    let mut bands: Vec<Map<String, Value>> = vec![];
    let (mut d, step) = (0.0f64, 0.25);
    let mut prev: Option<i64> = None; // Python's None: no band while nothing does damage
    while d <= max_d + 1e-9 {
        let dmg = interpolate_damage(graph, d) * mult * pellets;
        let k = if dmg > 0.0 { Some((health / dmg - 1e-9).ceil() as i64) } else { None };
        if prev != k {
            if let Some(last) = bands.last_mut() {
                last.insert("to".into(), json!(round(d, 2)));
            }
            let mut b = Map::new();
            b.insert("from".into(), json!(round(d, 2)));
            b.insert("to".into(), Value::Null);
            b.insert("stk".into(), json!(k));
            bands.push(b);
            prev = k;
        }
        d += step;
    }
    if let Some(last) = bands.last_mut() {
        last.insert("to".into(), Value::Null);
    }
    Value::Array(bands.into_iter().map(Value::Object).collect())
}

fn seed_add(words: &[u32], add: u64) -> Vec<u32> {
    let lo = crate::simulate::seed_plus(words, add as u32);
    if add >> 32 == 0 {
        return lo;
    }
    // add the high word one position up
    let mut out = lo;
    let mut carry = add >> 32;
    let mut i = 1;
    while carry > 0 {
        if i >= out.len() {
            out.push(0);
        }
        let s = out[i] as u64 + carry;
        out[i] = s as u32;
        carry = s >> 32;
        i += 1;
    }
    out
}

fn fin(x: f64) -> Value {
    if x.is_finite() { json!(x) } else { Value::Null }
}

/// webapi._clean: inf / nan become null.
pub fn clean(v: Value) -> Value {
    v
}
