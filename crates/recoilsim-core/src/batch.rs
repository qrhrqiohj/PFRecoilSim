//! Every-gun tables (export.py): the gun stats sheet and the batch jobs that build "best setups"
//! and "gun accuracy" tables, scored like the searches (an `Evaluator`).
//!
//! A table ("sheet") is {"name", "columns": [{"name", "type", "d"}], "rows": [[...]]} with column
//! types text | int | num | pct (fractions, shown as %) | ms.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use serde_json::{Map, Value, json};

use crate::analysis::one_shot_damage;
use crate::api::Engine;
use crate::edit::py_g;
use crate::evaluate::STK_METRICS;
use crate::gamedata::{GameData, SLOTS, class_index};
use crate::plan::{firemode_label, firemodes};
use crate::pyround::round;
use crate::search::{EvalOut, Evaluator, Status, metric_info, run_search};
use crate::simulate::interpolate_damage;
use crate::value::{jnum, jtruthy};

pub fn col(name: &str, ty: &str, d: Option<i64>) -> Value {
    json!({"name": name, "type": ty, "d": d})
}

fn text(name: &str) -> Value {
    col(name, "text", None)
}

// ------------------------------------------------------------------------------------ helpers

/// The built-in exclusions (optimizer.DEFAULT_EXCLUDES).
const DEFAULT_EXCLUDES: [(&str, &[&str]); 2] = [
    (
        "*",
        &["Halbek Device", "Oil Filter", "Muffler", "Chainsaw Grip", "Ballistics Tracker", "Canted Acog Scope",
          "Canted Animu Sight", "Canted Furro Sight", "M107 .17 Wildcat", ".17 Wildcat", "KS HARPOON", ".223 Remington",
          ".223 Remington (Alt)"],
    ),
    ("M231", &["Heavy Buffer"]),
];

/// optimizer.default_exclude_map: the joke list for every gun, gun-specific entries, and every
/// admin / super-tester-only attachment on normal guns. {"*" | weapon: [names]}, in that order.
pub fn default_exclude_map(gd: &GameData) -> Map<String, Value> {
    gd.exclude_map.get_or_init(|| exclude_map(gd)).clone()
}

fn exclude_map(gd: &GameData) -> Map<String, Value> {
    let mut out: Vec<(String, Vec<String>)> =
        DEFAULT_EXCLUDES.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect();
    for w in gd.weapon_names() {
        if gd.is_test_weapon(&w) {
            continue;
        }
        for (_slot, opts) in gd.attachment_options(&w) {
            for o in opts.as_array().into_iter().flatten() {
                if !o.get("test").is_some_and(jtruthy) {
                    continue;
                }
                let name = o["name"].as_str().unwrap_or("").to_string();
                let i = match out.iter().position(|x| x.0 == w) {
                    Some(i) => i,
                    None => {
                        out.push((w.clone(), vec![]));
                        out.len() - 1
                    }
                };
                if !out[i].1.contains(&name) {
                    out[i].1.push(name);
                }
            }
        }
    }
    out.into_iter().filter(|x| !x.1.is_empty()).map(|(k, v)| (k, json!(v))).collect()
}

/// optimizer.default_excludes_for: {slot: [names]} to leave out for this gun. `tokens`: attachment
/// names (any gun) and "GUN::name" entries; None means the defaults.
pub fn default_excludes_for(gd: &GameData, weapon: &str, tokens: Option<&Value>) -> Map<String, Value> {
    let tokens: HashSet<String> = match tokens.filter(|t| !t.is_null()) {
        Some(t) => t.as_array().into_iter().flatten().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect(),
        None => {
            let dm = default_exclude_map(gd);
            let mut t: Vec<String> = dm.get("*").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
            for (w, names) in &dm {
                if w != "*" {
                    t.extend(names.as_array().into_iter().flatten().filter_map(Value::as_str).map(|n| format!("{w}::{n}")));
                }
            }
            t.into_iter().collect()
        }
    };
    let mut out = Map::new();
    for (slot, opts) in gd.attachment_options(weapon) {
        let mut names: Vec<Value> = opts
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o["name"].as_str())
            .filter(|n| tokens.contains(*n) || tokens.contains(&format!("{weapon}::{n}")))
            .map(|n| json!(n))
            .collect();
        if tokens.contains("") || tokens.contains(&format!("{weapon}::")) {
            names.push(json!(""));
        }
        if !names.is_empty() {
            out.insert(slot, Value::Array(names));
        }
    }
    out
}

/// gamedata.catalog: weapons grouped by class, classes in the menu's order, guns by unlock rank.
pub fn catalog(gd: &GameData) -> Vec<(String, Vec<Value>)> {
    let mut out: Vec<(String, Vec<(String, Value)>)> = vec![];
    for (name, w) in &gd.raw_weapons {
        let cls = w.get("class").and_then(Value::as_str).unwrap_or("").to_string();
        let entry = json!({"name": name, "displayname": gd.raw_displayname(name), "rank": gd.unlock_rank(name).map(num_json),
                           "test": gd.is_test_weapon(name)});
        match out.iter_mut().find(|x| x.0 == cls) {
            Some(x) => x.1.push((name.clone(), entry)),
            None => out.push((cls, vec![(name.clone(), entry)])),
        }
    }
    for (_, lst) in &mut out {
        lst.sort_by(|a, b| gd.cmp_rank(&a.0, &b.0));
    }
    out.sort_by(|a, b| (class_index(&a.0), &a.0).cmp(&(class_index(&b.0), &b.0)));
    out.into_iter().map(|(c, l)| (c, l.into_iter().map(|x| x.1).collect())).collect()
}

/// export.nice_class: 'ASSAULT RIFLE' -> 'Assault Rifle', keeping acronyms ('LMG', 'PDW', 'DMR').
pub fn nice_class(cls: &str) -> String {
    cls.split_whitespace()
        .map(|w| {
            let n = w.chars().count();
            if n <= 3 && w.chars().all(char::is_alphabetic) && w != "GUN" {
                w.to_string()
            } else {
                capitalize(w)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
        None => String::new(),
    }
}

/// export.weapons_in: [(class label, weapon, display name)] for the chosen classes (all when None).
pub fn weapons_in(gd: &GameData, classes: Option<&Value>) -> Vec<(String, String, String)> {
    let want: Option<Vec<String>> = classes.filter(|c| !c.is_null()).map(|c| match c {
        Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect(),
        Value::String(s) => vec![s.clone()],
        Value::Object(o) => o.keys().cloned().collect(),
        _ => vec![],
    });
    let mut out = vec![];
    for (cls, lst) in catalog(gd) {
        if want.as_ref().is_some_and(|w| !w.contains(&cls)) {
            continue;
        }
        for w in lst {
            out.push((nice_class(&cls), w["name"].as_str().unwrap_or("").to_string(), w["displayname"].as_str().unwrap_or("").to_string()));
        }
    }
    out
}

fn rank_text(gd: &GameData, weapon: &str) -> Value {
    match gd.unlock_rank(weapon) {
        None => json!("–"),
        Some(r) => num_json(r),
    }
}

/// A number as Python would have it from the data: whole numbers as ints.
fn num_json(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9e15 { json!(x as i64) } else { json!(x) }
}

fn gun_labels(eng: &mut Engine, weapon: &str, atts: &crate::gamedata::Atts) -> Vec<String> {
    match eng.gd.compile(weapon, atts) {
        Some(c) => firemodes(&c.stats).iter().map(firemode_label).collect(),
        None => vec![],
    }
}

/// export.pick_firemode
pub fn pick_firemode(labels: &[String], pref: Option<&str>) -> Option<String> {
    let first = labels.first()?.clone();
    let want: &[&str] = match pref {
        None | Some("") | Some("default") => return Some(first),
        Some("auto") => &["AUTO", "SWITCH"],
        Some("semi") => &["SEMI", "SINGLE", "DOUBLE", "BINARY"],
        Some("burst") => &["BURST"],
        _ => &[],
    };
    Some(labels.iter().find(|l| want.iter().any(|w| l.starts_with(w))).cloned().unwrap_or(first))
}

fn stk(health: f64, dmg: f64) -> Value {
    if dmg > 0.0 { json!((health / dmg - 1e-9).ceil() as i64) } else { Value::Null }
}

fn first(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Array(a)) => a.first().cloned().unwrap_or(Value::Null),
        Some(x) => x.clone(),
        None => Value::Null,
    }
}

fn or_one(v: Option<&Value>) -> f64 {
    v.filter(|x| jtruthy(x)).and_then(jnum).unwrap_or(1.0)
}

const STAT_GROUPS: [&str; 7] = ["basics", "firing", "damage", "ranges", "stk", "ballistics", "handling"];

fn floats(v: Option<&Value>, default: &[f64]) -> Vec<f64> {
    match v.filter(|x| jtruthy(x)).and_then(Value::as_array) {
        Some(a) => a.iter().map(|x| jnum(x).or_else(|| x.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(f64::NAN)).collect(),
        None => default.to_vec(),
    }
}

/// export.gun_stats_sheet: the bare guns' stats, one row each.
pub fn gun_stats_sheet(eng: &mut Engine, classes: Option<&Value>, distances: &[f64], health: f64, groups: Option<&Value>) -> Value {
    let groups: HashSet<String> = match groups.filter(|g| jtruthy(g)).and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        None => STAT_GROUPS.iter().map(|s| s.to_string()).collect(),
    };
    let has = |g: &str| groups.contains(g);
    let mut cols = vec![text("Class"), col("Unlock rank", "int", None), text("Gun")];
    if has("basics") {
        cols.extend([text("Fire modes"), col("Fire rate (rpm)", "num", Some(0)), col("Magazine", "int", None), col("Reserve", "int", None)]);
    }
    if has("firing") {
        cols.extend([col("Aimed fire rate (rpm)", "num", Some(0)), col("Burst rate (rpm)", "num", Some(0)), col("Fire cap (rpm)", "num", Some(0)),
                     col("Pellets", "int", None)]);
    }
    if has("damage") {
        cols.extend([col("Max damage", "num", Some(2)), col("Max damage until (st)", "num", Some(1)), col("Min damage", "num", Some(2)),
                     col("Min damage from (st)", "num", Some(1)), col("Head ×", "num", Some(2)), col("Torso ×", "num", Some(2)),
                     col("Limb ×", "num", Some(2))]);
    }
    if has("ranges") {
        cols.extend(distances.iter().map(|d| col(&format!("Damage @ {} st", py_g(*d, 6)), "num", Some(2))));
    }
    if has("stk") {
        for d in distances {
            let g = py_g(*d, 6);
            cols.extend([col(&format!("STK head @ {g}"), "int", None), col(&format!("STK torso @ {g}"), "int", None),
                         col(&format!("STK limb @ {g}"), "int", None)]);
        }
    }
    if has("ballistics") {
        cols.extend([col("Bullet speed (st/s)", "num", Some(0)), col("Penetration (st)", "num", Some(2))]);
    }
    if has("handling") {
        cols.extend([col("Aim speed", "num", Some(2)), col("Walk speed", "num", Some(2)), col("Sprint speed", "num", Some(2)),
                     col("Equip speed", "num", Some(2)), col("Zoom", "num", Some(2))]);
    }
    let mut rows = vec![];
    for (cls, name, disp) in weapons_in(&eng.gd, classes) {
        let Some(cfg) = eng.gd.compile(&name, &vec![]) else { continue };
        let s = &cfg.stats;
        let graph_v: Vec<Value> = s.get("damageGraph").filter(|g| jtruthy(g)).and_then(Value::as_array).cloned().unwrap_or_default();
        let graph = crate::simulate::damage_graph(&cfg);
        let g = !graph_v.is_empty();
        let pellets = s.get("pelletcount").filter(|x| jtruthy(x)).and_then(jnum).unwrap_or(1.0).trunc();
        let (mh, mt, ml) = (or_one(s.get("multhead")), or_one(s.get("multtorso")), or_one(s.get("multlimb")));
        let get = |k: &str| s.get(k).cloned().unwrap_or(Value::Null);
        let mut row = vec![json!(cls), rank_text(&eng.gd, &name), json!(disp)];
        if has("basics") {
            let labels: Vec<String> = firemodes(s).iter().map(firemode_label).collect();
            row.extend([json!(labels.join(" / ")), first(s.get("firerate")), get("magsize"), get("sparerounds")]);
        }
        if has("firing") {
            row.extend([get("aimedfirerate"), get("burstfirerate"), get("firecap"), num_json(pellets)]);
        }
        if has("damage") {
            let pick = |i: usize, k: &str| if g { graph_v[i].get(k).cloned().unwrap_or(Value::Null) } else { Value::Null };
            let last = graph_v.len().saturating_sub(1);
            row.extend([pick(0, "damage"), pick(0, "distance"), pick(last, "damage"), pick(last, "distance"),
                        s.get("multhead").filter(|x| jtruthy(x)).cloned().unwrap_or(json!(1)),
                        s.get("multtorso").filter(|x| jtruthy(x)).cloned().unwrap_or(json!(1)),
                        s.get("multlimb").filter(|x| jtruthy(x)).cloned().unwrap_or(json!(1))]);
        }
        if has("ranges") {
            row.extend(distances.iter().map(|d| if g { json!(interpolate_damage(&graph, *d)) } else { Value::Null }));
        }
        if has("stk") {
            for d in distances {
                let base = if g { interpolate_damage(&graph, *d) } else { 0.0 } * pellets;
                row.extend([stk(health, base * mh), stk(health, base * mt), stk(health, base * ml)]);
            }
        }
        if has("ballistics") {
            row.extend([get("bulletspeed"), get("penetrationdepth")]);
        }
        if has("handling") {
            row.extend([get("aimspeed"), get("walkspeed"), get("sprintspeed"), get("equipspeed"), get("zoom")]);
        }
        rows.push(Value::Array(row));
    }
    json!({"name": "Gun stats", "columns": cols, "rows": rows})
}

/// /api/export/stats
pub fn export_stats(eng: &mut Engine, body: &Value) -> Value {
    let distances = floats(body.get("distances"), &[0.0, 50.0, 100.0, 200.0]);
    let health = body.get("health").and_then(|h| jnum(h).or_else(|| h.as_str().and_then(|s| s.trim().parse().ok()))).unwrap_or(100.0);
    gun_stats_sheet(eng, body.get("classes"), &distances, health, body.get("groups"))
}

// ------------------------------------------------------------------------------------ batch jobs

/// A batch job's state while it runs (BatchJob.status reads it).
#[derive(Default)]
pub struct BatchState {
    pub columns: Vec<Value>,
    pub rows: Vec<Value>,
    pub index: usize,
    pub total: usize,
    pub stage: String,
    pub done_evals: usize,
    pub done: bool,
    pub error: Option<String>,
    pub best: bool,
    /// the search (or scoring) going on now: its progress and evaluations
    pub cur: Option<Rc<RefCell<Status>>>,
}

impl BatchState {
    fn progress(&self) -> f64 {
        if self.done {
            return 1.0;
        }
        let sub = self.cur.as_ref().map_or(0.0, |c| c.borrow().progress);
        ((self.index as f64 + sub) / self.total.max(1) as f64).min(1.0)
    }

    /// The current scoring has scored one more.
    pub fn item_done(&self) {
        if let Some(c) = &self.cur {
            c.borrow_mut().item_done();
        }
    }

    /// BatchJob.status(with_table) less id / elapsed (the page's worker adds them).
    pub fn status(&self, with_table: bool) -> Value {
        let ev = self.done_evals + self.cur.as_ref().map_or(0, |c| c.borrow().evaluated);
        let mut st = json!({"progress": round(self.progress(), 4), "stage": self.stage, "done": self.done, "error": self.error,
                            "guns_done": self.index, "guns_total": self.total, "rows": self.rows.len(), "evaluated": ev});
        if with_table || self.done {
            st["table"] = json!({"name": if self.best { "Best setups" } else { "Gun accuracy" }, "columns": self.columns, "rows": self.rows});
        }
        st
    }
}

const LIST_LABEL: [(&str, &str); 3] = [("spread", "Lowest spread"), ("climb", "Lowest climb"), ("combined", "Best overall")];

fn list_label(l: &str) -> Option<&'static str> {
    LIST_LABEL.iter().find(|x| x.0 == l).map(|x| x.1)
}

/// export.metric_col: the goal column (and how a goal value is shown: TTK in ms).
fn metric_col(metric: &str) -> (Value, bool) {
    let label = metric_info(metric).map_or(metric.to_string(), |m| m.0.to_string()).to_lowercase();
    match metric {
        "ttk" => (col("Goal: avg TTK (ms)", "num", Some(2)), true),
        "hits" | "headshots" => (col(&format!("Goal: {label}"), "pct", Some(2)), false),
        "accuracy" => (col("Goal: avg distance from aim (st)", "num", Some(4)), false),
        "stk_auto" => (text("Goal: first stk range (auto: limb or torso)"), false),
        m if STK_METRICS.contains(&m) => (text(&format!("Goal: {label}")), false),
        _ => (col(&format!("Goal: {label}"), "num", Some(2)), false),
    }
}

fn ms(v: Option<&Value>) -> Value {
    match v.and_then(jnum) {
        Some(x) => json!(x * 1000.0),
        None => Value::Null,
    }
}

fn sget<'a>(m: &'a Value, k: &str) -> Value {
    m.get(k).cloned().unwrap_or(Value::Null)
}

/// analysis.one_shot_part: the part a one-shot gun's goal aims at, None when it can't one-shot.
fn one_shot_part(stats: &Map<String, Value>, health: f64) -> Option<&'static str> {
    let d = one_shot_damage(stats); // head, torso, limb
    if stats.get("pelletcount").filter(|x| jtruthy(x)).and_then(jnum).unwrap_or(1.0).trunc() > 1.0 {
        return if d[1] >= health - 1e-9 { Some("torso") } else { None };
    }
    let (part, v) = if d[2] > d[1] + 1e-9 { ("limb", d[2]) } else { ("torso", d[1]) };
    if v >= health - 1e-9 { Some(part) } else { None }
}

struct Batch<'a> {
    eng: Rc<RefCell<Engine>>,
    req: Map<String, Value>,
    ev: &'a dyn Evaluator,
    st: Rc<RefCell<BatchState>>,
}

impl Batch<'_> {
    fn settings(&self) -> Map<String, Value> {
        self.req.get("settings").and_then(Value::as_object).cloned().unwrap_or_default()
    }

    fn setting_f(&self, k: &str, d: f64) -> f64 {
        self.settings().get(k).map_or(d, |v| jnum(v).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(d))
    }

    /// BatchJob._settings_for: the job's settings with the gun's fire mode picked.
    fn settings_for(&self, weapon: &str) -> (Map<String, Value>, Option<String>) {
        let mut s = self.settings();
        let labels = gun_labels(&mut self.eng.borrow_mut(), weapon, &vec![]);
        let lab = pick_firemode(&labels, self.req.get("firemode_pref").and_then(Value::as_str));
        s.insert("firemode_label".into(), json!(lab));
        s.insert("firemode_index".into(), json!(lab.as_ref().and_then(|l| labels.iter().position(|x| x == l)).unwrap_or(0)));
        (s, lab)
    }

    /// BatchJob._locks_for: locks that apply to this gun.
    fn locks_for(&self, weapon: &str) -> Map<String, Value> {
        let opts = self.eng.borrow().gd.attachment_options(weapon);
        let mut out = Map::new();
        for (slot, name) in self.req.get("locks").and_then(Value::as_object).into_iter().flatten() {
            let n = name.as_str().unwrap_or("");
            let ok = name.as_str() == Some("")
                || opts.get(slot).and_then(Value::as_array).is_some_and(|a| a.iter().any(|o| o["name"] == *name));
            let _ = n;
            if ok {
                out.insert(slot.clone(), name.clone());
            }
        }
        out
    }

    async fn score(&self, args: Vec<Value>, status: Rc<RefCell<Status>>) -> Result<Vec<EvalOut>, String> {
        self.ev.eval(args, status).await
    }

    async fn run(&self) -> Result<(), String> {
        let guns = {
            let eng = self.eng.borrow();
            let mut g = weapons_in(&eng.gd, self.req.get("classes"));
            if let Some(only) = self.req.get("weapons").filter(|w| jtruthy(w)).and_then(Value::as_array) {
                g.retain(|x| only.iter().any(|o| o.as_str() == Some(&x.1)));
            }
            g
        };
        self.st.borrow_mut().total = guns.len();
        if self.st.borrow().best {
            self.run_best(&guns).await
        } else {
            self.run_stats(&guns).await
        }
    }

    // -------------------------------------------------------------- best setups
    async fn run_best(&self, guns: &[(String, String, String)]) -> Result<(), String> {
        let metric = match self.req.get("metric").and_then(Value::as_str).unwrap_or("accuracy") {
            "oneshot" => "stk_torso".to_string(),
            m => m.to_string(),
        };
        let lists: Vec<String> = match self.req.get("lists").filter(|l| jtruthy(l)).and_then(Value::as_array) {
            Some(a) => a.iter().filter_map(Value::as_str).filter(|l| list_label(l).is_some()).map(str::to_string).collect(),
            None => vec!["spread".into(), "climb".into(), "combined".into()],
        };
        let per_gun = self.req.get("per_gun").and_then(jnum).map_or(1, |x| x.trunc() as i64);
        let per_gun: Option<usize> = if per_gun > 0 { Some(per_gun as usize) } else { None };
        let (mcol, goal_ms) = metric_col(&metric);
        let aim_col = metric != "accuracy";
        let health = self.setting_f("health", 100.0);
        let stk_goal = STK_METRICS.contains(&metric.as_str()) || metric == "stk_auto";
        // (a "shotguns" key that isn't "oneshot", null included, turns it off)
        let shot_mode = self.req.get("shotguns").is_none_or(|v| v.as_str() == Some("oneshot")) && !stk_goal;
        let mut shotgun: std::collections::HashMap<String, Option<&'static str>> = Default::default();
        if shot_mode {
            let mut eng = self.eng.borrow_mut();
            for (_, name, _) in guns {
                let part = eng.gd.compile(name, &vec![]).and_then(|c| one_shot_part(&c.stats, health));
                shotgun.insert(name.clone(), part);
            }
        }
        let dist = self.setting_f("distance", 50.0);
        let from_summary = match metric.as_str() {
            "accuracy" => Some("aim_error"),
            "ttk" => Some("ttk_mean"),
            "hits" => Some("hit_rate"),
            "headshots" => Some("head_rate"),
            "damage" => Some("avg_mag_damage"),
            _ => None,
        };
        let (show_list, show_pos) = (lists.len() > 1, per_gun != Some(1));
        let mut columns = vec![text("Class"), col("Unlock rank", "int", None), text("Gun")];
        if show_list {
            columns.push(text("List"));
        }
        if show_pos {
            columns.push(col("#", "int", None));
        }
        columns.extend(SLOTS.iter().map(|s| text(s)));
        columns.extend([col("Spread (st)", "num", Some(4)), col("Climb (st)", "num", Some(4)), mcol]);
        columns.extend([text("First STK range (limb)"), text("First STK range (torso)"), text("First STK range (head)"),
                        col("Handling vs bare gun", "pct", Some(1)), text("Avg 1-shot limb (st)"), text("Avg 1-shot torso (st)"),
                        text("Avg 1-shot head (st)")]);
        if aim_col {
            columns.push(col("Avg distance from aim (st)", "num", Some(3)));
        }
        columns.extend([col("Avg TTK (ms)", "num", Some(0)), col(&format!("On target ({} st)", py_g(dist, 6)), "pct", Some(1)),
                        col("Headshots", "pct", Some(1)), col("Kills / mag", "pct", Some(0)), text("Fire mode")]);
        let ncols = columns.len();
        self.st.borrow_mut().columns = columns;
        let goal = |v: Option<&Value>| if goal_ms { ms(v) } else { v.cloned().unwrap_or(Value::Null) };

        for (i, (cls, name, disp)) in guns.iter().enumerate() {
            let (settings, lab) = self.settings_for(name);
            let gun_metric = if metric == "stk_auto" {
                metric.clone()
            } else if let Some(Some(p)) = shotgun.get(name) {
                format!("stk_{p}")
            } else {
                metric.clone()
            };
            let (locked, exclude, rank) = {
                let eng = self.eng.borrow();
                (self.locks_for(name), default_excludes_for(&eng.gd, name, self.req.get("exclude_tokens")), rank_text(&eng.gd, name))
            };
            let mut req = json!({"weapon": name, "metric": gun_metric, "settings": settings, "locked": locked, "exclude": exclude,
                                 "lists": lists, "top_n": per_gun.map_or(0, |p| p.max(3)), "tiebreak": self.req.get("tiebreak"),
                                 "skip_restricted": self.req.get("skip_restricted").cloned().unwrap_or(json!(true))});
            // the search sizes (tests only: every real search is the full one)
            if let Some(Value::Object(sz)) = self.req.get("search_sizes") {
                for (k, v) in sz {
                    req[k] = v.clone();
                }
            }
            let status = Rc::new(RefCell::new(Status::default()));
            {
                let mut st = self.st.borrow_mut();
                st.index = i;
                st.cur = Some(status.clone());
                st.stage = format!("{disp} ({}/{})", i + 1, guns.len());
            }
            let res = run_search(self.eng.clone(), &req, self.ev, status.clone()).await;
            {
                let mut st = self.st.borrow_mut();
                st.done_evals += status.borrow().evaluated;
                st.cur = None;
            }
            let r = match res {
                Ok(r) => r,
                Err(e) => {
                    let mut lead = vec![json!(cls), rank.clone(), json!(disp)];
                    if show_list {
                        lead.push(json!("error"));
                    }
                    if show_pos {
                        lead.push(Value::Null);
                    }
                    let n = ncols.saturating_sub(lead.len() + 1);
                    lead.extend(std::iter::repeat_n(Value::Null, n));
                    lead.push(json!(if e.contains(": ") { e } else { format!("Error: {e}") }));
                    self.st.borrow_mut().rows.push(Value::Array(lead));
                    continue;
                }
            };
            let names: Map<String, Value> = self.eng.borrow().gd.attachment_options(name);
            let display = |slot: &str, att: &Value| -> Value {
                let Some(a) = att.as_str() else { return if att.is_null() { json!("") } else { att.clone() } };
                let d = names
                    .get(slot)
                    .and_then(Value::as_array)
                    .and_then(|opts| opts.iter().find(|o| o["name"] == a))
                    .map(|o| o["displayname"].clone())
                    .unwrap_or_else(|| json!(a));
                if d.as_str() == Some("") || d.is_null() { json!("") } else { d }
            };
            for lst in &lists {
                let entries: Vec<Value> = r["lists"].get(lst).and_then(Value::as_array).cloned().unwrap_or_default();
                let take = per_gun.unwrap_or(entries.len()).min(entries.len());
                for (k, e) in entries[..take].iter().enumerate() {
                    let summ = e.get("summary").filter(|s| s.is_object()).cloned().unwrap_or(json!({}));
                    let atts = crate::gamedata::atts_from_json(e.get("attachments"));
                    let used = {
                        let labels = gun_labels(&mut self.eng.borrow_mut(), name, &atts);
                        match &lab {
                            Some(l) if labels.contains(l) => json!(l),
                            _ => labels.first().map_or(Value::Null, |l| json!(l)),
                        }
                    };
                    let (stk_texts, avgs) = self.first_stk(name, e, &summ, &settings, &gun_metric).await?;
                    let mut row = vec![json!(cls), rank.clone(), json!(disp)];
                    if show_list {
                        row.push(json!(list_label(lst).unwrap_or("")));
                    }
                    if show_pos {
                        row.push(json!(k + 1));
                    }
                    for s in SLOTS {
                        row.push(display(s, e["attachments"].get(s).unwrap_or(&Value::Null)));
                    }
                    let band = summ.get("oneshot_band").and_then(Value::as_str).filter(|b| !b.is_empty() && *b != "–");
                    let goal_v = if stk_goal {
                        match band {
                            Some(b) if metric == "stk_auto" => {
                                let part = summ.get("oneshot_part").and_then(Value::as_str).filter(|p| !p.is_empty()).unwrap_or("torso");
                                json!(format!("{b} ({part})"))
                            }
                            Some(b) => json!(b),
                            None => Value::Null,
                        }
                    } else if gun_metric == metric {
                        goal(e.get("score"))
                    } else {
                        match from_summary.and_then(|k| summ.get(k)).filter(|v| !v.is_null()) {
                            Some(v) => goal(Some(v)),
                            None => Value::Null,
                        }
                    };
                    row.extend([sget(e, "spread"), sget(e, "climb"), goal_v]);
                    row.extend(stk_texts);
                    row.push(sget(e, "handling"));
                    row.extend(avgs);
                    if aim_col {
                        row.push(sget(&summ, "aim_error"));
                    }
                    row.extend([ms(summ.get("ttk_mean")), sget(&summ, "hit_rate"), sget(&summ, "head_rate"), sget(&summ, "kill_rate"), used]);
                    self.st.borrow_mut().rows.push(Value::Array(row));
                }
            }
        }
        self.st.borrow_mut().index = guns.len();
        Ok(())
    }

    /// BatchJob._first_stk: the First STK range of a setup for the limbs, torso and head (one
    /// shot each, 500 runs), and the average one-shot ranges of setups that fire pellets.
    async fn first_stk(&self, name: &str, e: &Value, summ: &Value, settings: &Map<String, Value>, gun_metric: &str)
        -> Result<(Vec<Value>, Vec<Value>), String> {
        let atts = e.get("attachments").cloned().unwrap_or(json!({}));
        let mut st1 = settings.clone();
        st1.insert("shots".into(), json!(1));
        let has_band = summ.get("oneshot_band").is_some_and(jtruthy);
        let reuse = |part: &str| {
            has_band
                && (gun_metric == format!("stk_{part}")
                    || (gun_metric == "stk_auto" && summ.get("oneshot_part").and_then(Value::as_str) == Some(part)))
        };
        let parts = ["limb", "torso", "head"];
        let todo: Vec<&str> = parts.iter().copied().filter(|p| !reuse(p)).collect();
        let args: Vec<Value> = todo.iter().map(|p| json!([name, atts, st1, format!("stk_{p}"), 500, 4242, true])).collect();
        let outs = if args.is_empty() {
            vec![]
        } else {
            let status = self.st.borrow().cur.clone().unwrap_or_default();
            self.score(args, status).await?
        };
        let mut texts = vec![];
        let mut avg = json!({});
        for p in parts {
            let ps = match todo.iter().position(|t| *t == p) {
                Some(i) => outs[i].summary.clone(),
                None => summ.clone(),
            };
            let ps = if ps.is_object() { ps } else { json!({}) };
            let band = ps.get("oneshot_band").and_then(Value::as_str).filter(|b| !b.is_empty() && *b != "–");
            texts.push(band.map_or(Value::Null, |b| json!(b)));
            if p == "torso" {
                avg = ps.get("oneshot_avg").filter(|a| jtruthy(a)).cloned().unwrap_or(json!({}));
            }
        }
        let pellets = {
            let mut eng = self.eng.borrow_mut();
            eng.gd
                .compile(name, &crate::gamedata::atts_from_json(Some(&atts)))
                .map_or(1.0, |c| c.stats.get("pelletcount").filter(|x| jtruthy(x)).and_then(jnum).unwrap_or(1.0).trunc())
        };
        let avgs = parts
            .iter()
            .map(|p| if pellets > 1.0 { avg.get(*p).and_then(|a| a.get("text")).cloned().unwrap_or(Value::Null) } else { Value::Null })
            .collect();
        Ok((texts, avgs))
    }

    // -------------------------------------------------------------- simulated accuracy per gun
    async fn run_stats(&self, guns: &[(String, String, String)]) -> Result<(), String> {
        let runs = self.req.get("runs").and_then(jnum).map_or(300, |r| r.trunc() as i64).clamp(20, 5000);
        let distances = floats(self.req.get("distances"), &[0.0, 50.0, 100.0, 200.0]);
        let health = self.setting_f("health", 100.0);
        let base = gun_stats_sheet(&mut self.eng.borrow_mut(), self.req.get("classes"), &distances, health, self.req.get("groups"));
        let dist = self.setting_f("distance", 50.0);
        let mut columns: Vec<Value> = base["columns"].as_array().cloned().unwrap_or_default();
        columns.extend([text("Fire mode used"), col(&format!("On target ({} st)", py_g(dist, 6)), "pct", Some(1)),
                        col("Headshots", "pct", Some(1)), col("Avg distance from aim (st)", "num", Some(3)), col("Climb (st)", "num", Some(4)),
                        col("Spread (st)", "num", Some(4)), col("Avg TTK (ms)", "num", Some(0)), col("Kills / mag", "pct", Some(0)),
                        col("Damage / mag", "num", Some(0))]);
        {
            let mut st = self.st.borrow_mut();
            st.columns = columns;
            st.stage = "Simulating every gun".into();
        }
        let base_rows: Vec<Value> = base["rows"].as_array().cloned().unwrap_or_default();
        let mut tasks = vec![];
        for (cls, name, disp) in guns {
            let (settings, lab) = self.settings_for(name);
            tasks.push((cls, name, disp, lab, json!([name, {}, settings, "accuracy", runs, 777, true])));
        }
        // scored a few at a time (the rows come in as they're done)
        const CHUNK: usize = 12;
        let status = Rc::new(RefCell::new(Status::default()));
        self.st.borrow_mut().cur = Some(status.clone());
        let mut i = 0;
        while i < tasks.len() {
            let chunk = &tasks[i..(i + CHUNK).min(tasks.len())];
            self.st.borrow_mut().stage = format!("Simulating {} ({}/{})", chunk[0].2, i + 1, tasks.len());
            let outs = self.score(chunk.iter().map(|t| t.4.clone()).collect(), status.clone()).await;
            for (k, (cls, name, disp, lab, _)) in chunk.iter().enumerate() {
                let vals: Vec<Value> = match &outs {
                    Ok(o) => {
                        let summ = &o[k].summary;
                        let parts = &o[k].parts;
                        let g = |m: &Value, key: &str| m.get(key).cloned().unwrap_or(Value::Null);
                        let pv = |key: &str| parts.get(key).cloned().unwrap_or(Value::Null);
                        vec![lab.as_ref().map_or(Value::Null, |l| json!(l)), g(summ, "hit_rate"), g(summ, "head_rate"), g(summ, "aim_error"),
                             pv("climb"), pv("spread"), ms(summ.get("ttk_mean")), g(summ, "kill_rate"), g(summ, "avg_mag_damage")]
                    }
                    Err(e) => {
                        let kind = e.split(':').next().filter(|k| !k.contains(' ')).unwrap_or("Error");
                        let mut v = vec![json!(format!("error: {kind}"))];
                        v.extend(std::iter::repeat_n(Value::Null, 8));
                        v
                    }
                };
                // (Python's dict of them: the last row of a class + name wins)
                let lead = base_rows
                    .iter()
                    .rev()
                    .find(|r| r[0].as_str() == Some(cls.as_str()) && r[2].as_str() == Some(disp.as_str()))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| vec![json!(cls), rank_text(&self.eng.borrow().gd, name), json!(disp)]);
                let mut row = lead;
                row.extend(vals);
                let mut st = self.st.borrow_mut();
                st.rows.push(Value::Array(row));
                st.index = i + k + 1;
            }
            i += chunk.len();
        }
        let mut st = self.st.borrow_mut();
        st.done_evals += status.borrow().evaluated;
        st.cur = None;
        Ok(())
    }
}

/// BatchJob._run: the every-gun table for a request (/api/batch's body); the state shows how far
/// it is and the rows so far.
pub async fn run_batch(eng: Rc<RefCell<Engine>>, request: &Value, ev: &dyn Evaluator, st: Rc<RefCell<BatchState>>) {
    let req = request.as_object().cloned().unwrap_or_default();
    // edited guns come with the settings (webapi.handle -> GameData.set_edits)
    if let Some(s) = req.get("settings").and_then(Value::as_object) {
        eng.borrow_mut().set_edits_from(s);
    }
    {
        let mut s = st.borrow_mut();
        s.best = req.get("kind").and_then(Value::as_str).unwrap_or("best") == "best";
        s.stage = "starting".into();
    }
    let b = Batch { eng, req, ev, st: st.clone() };
    let r = b.run().await;
    let mut s = st.borrow_mut();
    match r {
        Ok(()) => s.stage = "Done".into(),
        Err(e) => s.error = Some(e),
    }
    s.cur = None;
    s.done = true;
}
