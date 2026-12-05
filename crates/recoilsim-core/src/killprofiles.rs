//! Everything the Kill ranges page needs to know about every gun setup, worked out once per data
//! set (recoilsim/killprofiles.py): damage curve, part multipliers, projectiles, spread, where the
//! shot leaves the gun, fire modes and rates. The page (web/kill-worker.js) then answers any
//! question (any mix of head / torso / limb hits, health, spread rules) without simulating recoil.
//!
//! A setup is a combination of attachments that change any of that. Attachments whose effect on
//! it is exactly the same are merged (the others' names are kept).

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::batch::default_excludes_for;
use crate::gamedata::{Atts, GameData, SLOTS, class_index};
use crate::plan::{Fm, firemode_label};
use crate::pyround;
use crate::value::jtruthy;

pub const VERSION: i64 = 1;
/// first index of every modifier that can change a setup's kill range, spread or fire rate
const KEYS: [&str; 18] = [
    "damageGraph", "multhead", "multtorso", "multlimb", "pelletcount", "firemodes", "bulletspeed", "bulletaccel",
    "spread", "centerspread", "choke", "xbias", "ybias", "firerate", "burstfirerate", "firecap",
    "variablefirerate", "displayname",
];
const SUPPRESSOR: i64 = 1;
const JOKE: i64 = 2;
const ADMIN: i64 = 4;
const VARIATION: i64 = 8;

type Stats = Map<String, Value>;

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `float(s.get(k) or d)`
fn f_or(s: &Stats, k: &str, d: f64) -> f64 {
    match s.get(k) {
        Some(v) if jtruthy(v) => num(Some(v)).unwrap_or(d),
        _ => d,
    }
}

/// `s.get(k) or 1`
fn or_one(s: &Stats, k: &str) -> Value {
    match s.get(k) {
        Some(v) if jtruthy(v) => v.clone(),
        _ => json!(1),
    }
}

fn graph(s: &Stats) -> (Vec<f64>, Vec<f64>) {
    let mut pts: Vec<&Value> = match s.get("damageGraph") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(m)) => m.values().collect(),
        _ => vec![],
    };
    let d = |p: &Value| num(p.get("distance")).unwrap_or(0.0);
    pts.sort_by(|a, b| d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal));
    (
        pts.iter().map(|p| pyround::round(d(p), 6)).collect(),
        pts.iter().map(|p| pyround::round(num(p.get("damage")).unwrap_or(0.0), 6)).collect(),
    )
}

/// `firemodes or [1]`, a lone value as a list
fn modes(s: &Stats) -> Vec<Value> {
    match s.get("firemodes") {
        Some(Value::Array(a)) if !a.is_empty() => a.clone(),
        Some(v) if jtruthy(v) => vec![v.clone()],
        _ => vec![json!(1)],
    }
}

/// (x spread, y spread, centre spread), as simulate() uses them
fn spread(s: &Stats) -> (f64, f64, f64) {
    let sp = f_or(s, "spread", 0.0);
    let ch = s.get("choke").is_some_and(jtruthy);
    let bias = |k: &str| if ch { f_or(s, k, 1.0) } else { 1.0 };
    (sp * bias("xbias"), sp * bias("ybias"), f_or(s, "centerspread", 0.0).max(0.0))
}

fn nums_eq(a: &Value, b: &Value) -> bool {
    match (num(Some(a)), num(Some(b))) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

fn damage_eq(a: &Stats, b: &Stats) -> bool {
    graph(a).1 == graph(b).1
        && ["multhead", "multtorso", "multlimb"].iter().all(|k| nums_eq(&or_one(a, k), &or_one(b, k)))
        && f_or(a, "pelletcount", 1.0).trunc() == f_or(b, "pelletcount", 1.0).trunc()
        && {
            let (x, y) = (modes(a), modes(b));
            x.len() == y.len() && x.iter().zip(&y).all(|(p, q)| mode_str(p) == mode_str(q))
        }
}

fn reach_eq(a: &Stats, b: &Stats) -> bool {
    let speed = |s: &Stats| s.get("bulletspeed").cloned().unwrap_or(Value::Null);
    graph(a).0 == graph(b).0 && nums_eq(&speed(a), &speed(b)) && spread(a) == spread(b)
}

/// `str(mode)` (only ever compared)
fn mode_str(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => n.as_f64().map(|x| format!("{x:?}")).unwrap_or_default(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// ([mode labels], rates text, highest rpm), one rate per mode in the same order
pub fn fire_info(st: &Stats) -> (Vec<String>, String, i64) {
    let fr = st.get("firerate");
    let mut pairs: Vec<(String, Option<i64>, String)> = vec![];
    for (i, fm) in modes(st).iter().enumerate() {
        let n = match fm {
            Value::Number(x) => x.as_f64().unwrap_or(0.0).trunc() as i64,
            _ => 0,
        };
        let mut rate: Option<&Value> = match fr {
            Some(Value::Array(a)) if !a.is_empty() => Some(&a[i.min(a.len() - 1)]),
            other => other,
        };
        let listed = matches!(fr, Some(Value::Array(_)));
        if n > 1 && !listed && st.get("burstfirerate").is_some_and(jtruthy) {
            rate = st.get("burstfirerate");
        }
        let mut note = String::new();
        let r = rate.and_then(|v| v.as_f64());
        let mut r = r;
        if r.is_some_and(|x| x > 5000.0) && st.get("firecap").is_some_and(jtruthy) {
            // several barrels at once (stored as a near-instant burst): the fire cap is how often you can shoot
            r = num(st.get("firecap"));
            note = format!(" ({} at once)", if n > 1 { n } else { 2 });
        }
        let pair = (firemode_label(&Fm::from_json(fm)), r.map(|x| x.round_ties_even() as i64), note);
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
    let texts: Vec<String> = pairs.iter().filter_map(|(_, r, n)| r.map(|r| format!("{r}{n}"))).collect();
    let text = if texts.is_empty() {
        String::new()
    } else if texts.iter().all(|t| *t == texts[0]) {
        texts[0].clone()
    } else {
        texts.join(" / ")
    };
    (pairs.iter().map(|p| p.0.clone()).collect(), text, pairs.iter().filter_map(|p| p.1).max().unwrap_or(0))
}

/// First shot: where bullets start (camera space) and the firing frame, as simulate() has them.
fn pose(p: Option<&crate::models::Pose>) -> Vec<f64> {
    let Some(p) = p else { return vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
    let mut out = Vec::with_capacity(12);
    for i in 0..3 {
        out.push(p.p[i] + (p.ra[i][0] * p.w[0] + p.ra[i][1] * p.w[1] + p.ra[i][2] * p.w[2]));
    }
    for i in 0..3 {
        for j in 0..3 {
            out.push(p.ra[i][0] * p.rf[0][j] + p.ra[i][1] * p.rf[1][j] + p.ra[i][2] * p.rf[2][j]);
        }
    }
    out.into_iter().map(|v| pyround::round(v, 6)).collect()
}

/// Values written once, setups pointing at them by index.
#[derive(Default)]
struct Table {
    items: Vec<Value>,
    index: HashMap<String, usize>,
}

impl Table {
    fn add(&mut self, v: Value) -> usize {
        let k = v.to_string();
        if let Some(i) = self.index.get(&k) {
            return *i;
        }
        self.index.insert(k, self.items.len());
        self.items.push(v);
        self.items.len() - 1
    }
}

/// `json.dumps(v, sort_keys=True)`: the same text for the same value whatever its key order
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut ks: Vec<&String> = m.keys().collect();
            ks.sort();
            let parts: Vec<String> = ks.iter().map(|k| format!("{}:{}", Value::String((*k).clone()), canonical(&m[*k]))).collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canonical).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

/// The modifiers (as [type, modifier]) that can change a setup's kill range, spread or fire rate.
fn relevant(mods: Option<&Value>) -> Vec<Value> {
    let mut out = vec![];
    let Some(Value::Object(mods)) = mods else { return out };
    for (mtype, lst) in mods {
        let ms: Vec<&Value> = match lst {
            Value::Array(a) => a.iter().collect(),
            Value::Object(o) => o.values().collect(),
            _ => vec![],
        };
        for m in ms {
            let Some(Value::Array(path)) = m.get("indexPath") else { continue };
            let Some(p0) = path.first() else { continue };
            let first: Vec<&Value> = match p0 {
                Value::Array(a) => a.iter().collect(),
                other => vec![other],
            };
            if first.iter().any(|k| k.as_str().is_some_and(|k| KEYS.contains(&k))) {
                out.push(json!([mtype, m]));
            }
        }
    }
    out
}

fn with(base: &Atts, slot: &str, name: &str) -> Atts {
    let mut a: Atts = base.iter().filter(|(s, _)| s != slot).cloned().collect();
    a.push((slot.to_string(), name.to_string()));
    a
}

struct Opt {
    name: String,
    displayname: Value,
    category: String,
    flags: i64,
}

/// The kill profiles of the game data (recoilsim/killprofiles.build). `gd` should have the gun
/// models (for where shots leave the gun) and no edits.
pub fn build(gd: &mut GameData, source: &str) -> Value {
    let (mut graphs, mut poses, mut names, mut modes_t, mut rates) =
        (Table::default(), Table::default(), Table::default(), Table::default(), Table::default());
    let mut weapons = gd.weapon_names();
    weapons.sort_by(|a, b| {
        let (ca, cb) = (gd.weapon_class(a), gd.weapon_class(b));
        (class_index(&ca), &ca).cmp(&(class_index(&cb), &cb)).then_with(|| gd.cmp_rank(a, b))
    });
    let had_pose = gd.skip_pose;
    gd.skip_pose = true;
    let mut guns = vec![];
    for wn in &weapons {
        let Some(base) = gd.compile(wn, &Atts::new()) else { continue };
        if !base.stats.get("damageGraph").is_some_and(jtruthy) {
            continue;
        }
        let excl = default_excludes_for(gd, wn, None);
        let opts = gd.attachment_options(wn);
        let raw = gd.raw_weapons[wn.as_str()].get("attachments").cloned().unwrap_or(Value::Null);
        // {slot: [(key, [options])]}, groups in the order they were found
        let mut slots: Vec<Vec<(String, Vec<Opt>)>> = SLOTS.iter().map(|_| vec![]).collect();
        let mut undecided: Vec<(usize, Opt, String)> = vec![];
        // (changes damage, changes reach) of an attachment, on top of `against`
        let consider = |gd: &mut GameData, sl: &str, name: &str, against: &Atts| -> Option<(bool, bool, Stats)> {
            let s = gd.compile(wn, &with(against, sl, name))?.stats.clone();
            let b = if against.is_empty() { base.clone() } else { gd.compile(wn, against)? };
            Some((!damage_eq(&s, &b.stats), !reach_eq(&s, &b.stats), s))
        };
        for (si, sl) in SLOTS.iter().enumerate() {
            for o in opts.get(*sl).and_then(Value::as_array).into_iter().flatten() {
                let name = o["name"].as_str().unwrap_or("").to_string();
                let mut rel = relevant(gd.raw_attachments.get(&name).and_then(|a| a.get("mods")));
                rel.extend(relevant(raw.get(*sl).and_then(|s| s.get(&name)).and_then(|e| e.get("mods"))));
                if rel.is_empty() {
                    continue;
                }
                let Some((dm, rc, s)) = consider(gd, sl, &name, &Atts::new()) else { continue };
                let category = o["category"].as_str().unwrap_or("").to_string();
                let test = o["test"].as_bool().unwrap_or(false);
                let joke = excl.get(*sl).and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(&name)));
                let mut flags = if category == "Suppressors" { SUPPRESSOR } else { 0 }
                    | if test { ADMIN } else { 0 }
                    | if joke && !test { JOKE } else { 0 };
                let ammo = category == "Ammo" || category == "Conversions";
                let key = canonical(&json!([rel, flags, ammo, s.get("displayname").cloned().unwrap_or(Value::Null)]));
                let opt = Opt { name, displayname: o["displayname"].clone(), category, flags };
                if !(dm || rc) {
                    undecided.push((si, opt, key));
                    continue;
                }
                if dm || (ammo && rc) {
                    flags |= VARIATION;
                }
                add(&mut slots[si], key, Opt { flags, ..opt });
            }
        }
        // does nothing on the bare gun, but may with a conversion or ammo type
        for (si, o, key) in undecided {
            for s2 in 0..SLOTS.len() {
                if s2 == si {
                    continue;
                }
                let firsts: Vec<String> =
                    slots[s2].iter().filter_map(|g| g.1.first()).filter(|c| c.flags & VARIATION != 0).map(|c| c.name.clone()).collect();
                let hit = firsts.iter().any(|c| {
                    consider(gd, SLOTS[si], &o.name, &vec![(SLOTS[s2].to_string(), c.clone())]).is_some_and(|(d, r, _)| d || r)
                });
                if hit {
                    add(&mut slots[si], key, o);
                    break;
                }
            }
        }
        let atts: Vec<Vec<Value>> = slots
            .iter()
            .map(|groups| {
                groups
                    .iter()
                    .map(|(_, g)| {
                        let rest = &g[1..];
                        json!([g[0].name, g[0].displayname, g[0].category, g[0].flags,
                               rest.iter().map(|x| x.displayname.clone()).collect::<Vec<_>>(),
                               rest.iter().map(|x| x.name.clone()).collect::<Vec<_>>()])
                    })
                    .collect()
            })
            .collect();
        let mut setups = vec![];
        let mut pick = vec![-1i64; SLOTS.len()];
        loop {
            let mut on: Atts = pick
                .iter()
                .enumerate()
                .filter(|(_, p)| **p >= 0)
                .map(|(i, p)| (SLOTS[i].to_string(), atts[i][*p as usize][0].as_str().unwrap_or("").to_string()))
                .collect();
            on.sort_by(|a, b| a.0.cmp(&b.0));
            if let Some(cfg) = gd.compile(wn, &on) {
                let s = &cfg.stats;
                let (sx, sy, sc) = spread(s);
                let pel = f_or(s, "pelletcount", 1.0).trunc() as i64;
                let (mut pa, mut ph) = (-1i64, -1i64);
                if pel > 1 || sx != 0.0 || sy != 0.0 || sc != 0.0 {
                    let fp = gd.models.as_ref().and_then(|_| crate::models::fire_pose(gd, wn, &on, s));
                    pa = poses.add(json!(pose(fp.as_ref().and_then(|p| p.aim.as_ref())))) as i64;
                    ph = poses.add(json!(pose(fp.as_ref().and_then(|p| p.hip.as_ref())))) as i64;
                }
                let (lab, rtxt, rmax) = fire_info(s);
                let (gx, gy) = graph(s);
                let mut row: Vec<Value> = pick.iter().map(|p| json!(p)).collect();
                row.extend([
                    json!(graphs.add(json!([gx, gy]))),
                    or_one(s, "multhead"),
                    or_one(s, "multtorso"),
                    or_one(s, "multlimb"),
                    json!(pel),
                    json!(pyround::round(f_or(s, "bulletspeed", 2000.0), 3)),
                    json!(pyround::round(sx, 8)),
                    json!(pyround::round(sy, 8)),
                    json!(pyround::round(sc, 8)),
                    json!(pa),
                    json!(ph),
                    json!(names.add(s.get("displayname").filter(|v| jtruthy(v)).cloned().unwrap_or_else(|| json!(wn)))),
                    json!(modes_t.add(json!(lab))),
                    json!(rates.add(json!([rtxt, rmax]))),
                ]);
                setups.push(Value::Array(row));
            }
            // next combination: the last slot fastest (itertools.product)
            let mut carry = true;
            for i in (0..SLOTS.len()).rev() {
                pick[i] += 1;
                if (pick[i] as usize) < atts[i].len() {
                    carry = false;
                    break;
                }
                pick[i] = -1;
            }
            if carry {
                break;
            }
        }
        let here: std::collections::HashSet<String> = atts
            .iter()
            .flatten()
            .flat_map(|a| {
                let mut v = vec![a[0].as_str().unwrap_or("").to_string()];
                v.extend(a[5].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)));
                v
            })
            .collect();
        let bad: Vec<Value> = gd.conflicts(wn).into_iter().filter(|p| p.iter().all(|x| here.contains(x))).map(|p| json!(p)).collect();
        let data = &gd.raw_weapons[wn.as_str()]["data"];
        let t = match data.get("type") {
            Some(Value::String(s)) => s.to_uppercase(),
            Some(v) if jtruthy(v) => v.to_string().to_uppercase(),
            _ => String::new(),
        };
        let mut g = Map::new();
        g.insert("w".into(), json!(wn));
        g.insert("c".into(), json!(gd.weapon_class(wn)));
        g.insert("r".into(), gd.unlock_rank(wn).map(|r| if r.fract() == 0.0 && r.abs() < 9e15 { json!(r as i64) } else { json!(r) }).unwrap_or(Value::Null));
        g.insert("t".into(), json!(t));
        g.insert("x".into(), json!(gd.is_test_weapon(wn) as i64));
        g.insert("a".into(), json!(atts));
        g.insert("s".into(), Value::Array(setups));
        if !bad.is_empty() {
            g.insert("q".into(), Value::Array(bad));
        }
        guns.push(Value::Object(g));
    }
    gd.skip_pose = had_pose;
    gd.clear_cache();
    let date: String = gd.meta.get("exportedAt").and_then(Value::as_str).unwrap_or("").chars().take(10).collect();
    json!({"v": VERSION, "source": source, "date": date, "slots": SLOTS, "graphs": graphs.items, "poses": poses.items,
           "names": names.items, "modes": modes_t.items, "rates": rates.items, "guns": guns})
}

fn add(groups: &mut Vec<(String, Vec<Opt>)>, key: String, o: Opt) {
    match groups.iter_mut().find(|g| g.0 == key) {
        Some(g) => g.1.push(o),
        None => groups.push((key, vec![o])),
    }
}
