//! The page's requests the Rust engine answers, shaped exactly as recoilsim/webapi.py answers
//! them, so the front end can't tell which engine replied. Requests it can't answer (edited guns,
//! endpoints not ported yet) return code 501 and go to the Python engine.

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

/// Does a request carry edits (Recoil / Gun stats tabs) for this gun? Those stay with Python.
pub fn has_edits(body: &Value, weapon: &str) -> bool {
    let Some(s) = body.get("settings").and_then(Value::as_object) else { return false };
    ["recoil_overrides", "stat_overrides"].iter().any(|k| {
        s.get(*k).and_then(Value::as_object).and_then(|m| m.get(weapon)).is_some_and(jtruthy)
    })
}

impl Engine {
    pub fn new(gd: GameData) -> Engine {
        Engine { gd, entropy: 0x9e37_79b9_7f4a_7c15 }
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
                let mut g = crate::rng::Generator::new(0);
                let n = fin_idx.len();
                for i in 0..30000 {
                    let j = i + (g.random() * (n - i) as f64) as usize;
                    fin_idx.swap(i, j.min(n - 1));
                }
                fin_idx.truncate(30000);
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
        let osa = one_shot_averages(&simulate(&cfg, &st), &cfg, health, None);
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
            return Err(err(501, "not in the Rust engine"));
        }
        // /api/weapon names its gun "name"
        let key = if path == "/api/weapon" { "name" } else { "weapon" };
        let weapon = body.get(key).and_then(Value::as_str).unwrap_or("");
        if !weapon.is_empty() && has_edits(body, weapon) {
            return Err(err(501, "edited gun: the Python engine"));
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
            "/api/attachment_groups" if !weapon.is_empty() => self.attachment_groups(weapon, body),
            _ => Err(err(501, "not in the Rust engine")),
        }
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
    let mut prev: Option<Option<i64>> = None;
    while d <= max_d + 1e-9 {
        let dmg = interpolate_damage(graph, d) * mult * pellets;
        let k = if dmg > 0.0 { Some((health / dmg - 1e-9).ceil() as i64) } else { None };
        if prev != Some(k) {
            if let Some(last) = bands.last_mut() {
                last.insert("to".into(), json!(round(d, 2)));
            }
            let mut b = Map::new();
            b.insert("from".into(), json!(round(d, 2)));
            b.insert("to".into(), Value::Null);
            b.insert("stk".into(), json!(k));
            bands.push(b);
            prev = Some(k);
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
