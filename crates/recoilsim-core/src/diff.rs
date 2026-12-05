//! Changelog between two versions of the game's data (live -> test place), laid out the way the
//! Phantom Forces community writes its test place changelogs (recoilsim/diff.py).
//!
//! changelog(old, new) -> {"sections": [{"title", "entries": [{"name", "lines": [[tag, text],
//! ...]}]}], "misc": [[tag, text], ...], "old", "new"}. A line's tag is "" (always shown),
//! "recoil" (every raw recoil number) or "visual" (looks and animation only); the page puts the
//! text together (web/diff.js) so those can be switched.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::{Map, Value, json};

use crate::edit::{RECOIL_GROUPS, SIGHT, STATS, NOT_STATS, anim_label, anim_seconds, canonical, py_eq, py_g, stat_def};
use crate::gamedata::{Atts, CLASS_ORDER, Config, GameData, SLOTS};
use crate::plan::{Fm, SimSettings, firemode_label};
use crate::pyround;
use crate::sheets::{py_repr, py_str};
use crate::value::jtruthy;

const UP: &str = "🟢";
const DOWN: &str = "🔴";
const SAME: &str = "⚪";
const STAR: &str = "⭐";
const CONV: &str = "⇒⇒⇒ 🔵";
/// in the test place only super testers get it (the supertest flag)
const SUPER: &str = "🔒SUPERTESTER ONLY🔒";
/// where the (old -> new) part starts, with 8-wide tabs
const COLUMN: usize = 56;
const SECTION_ORDER: [&str; 12] = [
    "ASSAULT RIFLE", "BATTLE RIFLE", "CARBINE", "DMR", "LMG", "PDW", "SHOTGUN", "SNIPER RIFLE", "PISTOLS",
    "MACHINE PISTOLS", "REVOLVERS", "OTHER",
];
fn section_name(c: &str) -> String {
    match c {
        "ASSAULT RIFLE" => "ASSAULT RIFLES",
        "BATTLE RIFLE" => "BATTLE RIFLES",
        "CARBINE" => "CARBINES",
        "DMR" => "DMRs",
        "LMG" => "LMGs",
        "PDW" => "PDWs",
        "SHOTGUN" => "SHOTGUNS",
        "SNIPER RIFLE" => "SNIPER RIFLES",
        other => other,
    }
    .to_string()
}
/// the order the community lists stats in
const ORDER: [&str; 31] = [
    "recoil", "damage", "ranges", "multhead", "multtorso", "multlimb", "pelletcount", "firerate", "heatfireratemin", "heat",
    "firecap", "burstfirerate", "aimedfirerate", "penetrationdepth", "bulletspeed", "tacticalreload", "magsize", "sparerounds",
    "suppression", "spread", "centerspread", "walkspeed", "aimwalk", "equipspeed", "unequipspeed", "equiptime", "unequiptime",
    "aimspeed", "unaimspeed", "sprintspeed", "unsprintspeed",
];
const PARTS: [(&str, &str); 4] = [("CameraBody", "camera"), ("Rotation", "rotation"), ("Translation", "translation"), ("CameraHead", "head camera")];
const COLS: [&str; 4] = ["damping", "speed", "mean", "variance"];

fn part_name(base: &str) -> Option<&'static str> {
    PARTS.iter().find(|p| p.0 == base).map(|p| p.1)
}

fn tags(name: &str, new: bool, sup: bool) -> String {
    let t: Vec<String> = [(format!("{STAR}NEW{STAR}"), new), (SUPER.to_string(), sup)].into_iter().filter(|x| x.1).map(|x| x.0).collect();
    if t.is_empty() { name.to_string() } else { format!("{name}\t\t\t{}", t.join(" ")) }
}

// ------------------------------------------------------------------------------- Python text
fn is_num(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Number(_)))
}

fn fv(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        _ => 0.0,
    }
}

fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(jtruthy)
}

/// Python `==` where a missing key reads as None
fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    py_eq(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null))
}

fn numf(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let a = v.abs();
    let d = if a < 1.0 { 4 } else if a < 10.0 { 3 } else if a < 100.0 { 2 } else { 1 };
    let s = format!("{:.*}", d, v + 1e-9f64.copysign(v));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}

/// diff.num: a number to a few decimals, yes / no, none, or the value as Python prints it
fn num(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "none".into(),
        Some(Value::Bool(b)) => (if *b { "yes" } else { "no" }).into(),
        Some(Value::Number(n)) => numf(n.as_f64().unwrap_or(0.0)),
        Some(Value::String(s)) => s.clone(),
        Some(other) => repr(other),
    }
}

fn mult(v: f64) -> String {
    let s = numf(pyround::round(v, 3));
    format!("x{}", if s.contains('.') { s } else { s + ".0" })
}

fn sec(v: f64) -> String {
    format!("{:.2}s", v + 1e-9)
}

fn show(kind: &str, v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "none".into(),
        Some(x) if kind == "mult" && is_num(Some(x)) => mult(fv(Some(x))),
        Some(x) if kind == "sec" && is_num(Some(x)) => sec(fv(Some(x))),
        Some(Value::Array(a)) => {
            let s: Vec<String> = a.iter().map(|x| num(Some(x))).collect();
            if s.is_empty() { "none".into() } else { s.join(" / ") }
        }
        Some(x) => num(Some(x)),
    }
}

/// Python's repr() of a str
fn repr_str(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// Python's repr() / str() of a dict or list read from JSON
fn repr(v: &Value) -> String {
    match v {
        Value::String(s) => repr_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => format!("{{{}}}", m.iter().map(|(k, x)| format!("{}: {}", repr_str(k), repr(x))).collect::<Vec<_>>().join(", ")),
        other => py_str(other),
    }
}

/// Python's json.dumps (", " and ": " between items, everything past ASCII escaped)
pub fn dumps(v: &Value, sort_keys: bool) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(0.0);
            if x.is_nan() {
                "NaN".into()
            } else if x.is_infinite() {
                if x > 0.0 { "Infinity".into() } else { "-Infinity".into() }
            } else {
                py_repr(x)
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => dumps_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(|x| dumps(x, sort_keys)).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            let mut ks: Vec<&String> = m.keys().collect();
            if sort_keys {
                ks.sort();
            }
            format!("{{{}}}", ks.iter().map(|k| format!("{}: {}", dumps_str(k), dumps(&m[*k], sort_keys))).collect::<Vec<_>>().join(", "))
        }
    }
}

fn dumps_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
        }
    }
    out.push('"');
    out
}

/// the first n characters
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Columns a line takes with 8-wide tabs; the emoji are two wide.
fn width(s: &str) -> usize {
    let mut w = 0;
    for ch in s.chars() {
        if ch == '\t' {
            w = (w / 8 + 1) * 8;
        } else if ch != '\u{fe0f}' {
            w += if "🟢🔴⚪⭐🔵📢❗".contains(ch) { 2 } else { 1 };
        }
    }
    w
}

fn line(mark: &str, text: &str, detail: &str, indent: usize) -> String {
    let mut s = format!("{}{mark} {text}", "\t".repeat(indent));
    if !detail.is_empty() {
        s.push('\t');
        while width(&s) < COLUMN {
            s.push('\t');
        }
        s.push_str(&format!("({detail})"));
    }
    s
}

fn l(tag: &str, text: String) -> Value {
    json!([tag, text])
}

/// One changed stat: which, better / worse / neither, and how to say it.
#[derive(Clone, Debug)]
struct Change {
    key: String,
    good: i64,
    text: String,
    detail: String,
}

fn ch(key: &str, good: i64, text: String, detail: String) -> Change {
    Change { key: key.to_string(), good, text, detail }
}

impl Change {
    fn render(&self, indent: usize) -> Value {
        let mark = if self.good > 0 { UP } else if self.good < 0 { DOWN } else { SAME };
        l("", line(mark, &self.text, &self.detail, indent))
    }
}

/// Neutral, better, worse; stats in the usual order within each.
fn ordered(mut changes: Vec<Change>) -> Vec<Change> {
    let rank = |c: &Change| {
        let k = c.key.split(':').next().unwrap_or("");
        (if c.good == 0 { 0 } else if c.good > 0 { 1 } else { 2 }, ORDER.iter().position(|o| *o == k).unwrap_or(99))
    };
    changes.sort_by_key(rank);
    changes
}

fn render(changes: Vec<Change>, indent: usize) -> Vec<Value> {
    ordered(changes).iter().map(|c| c.render(indent)).collect()
}

fn verb(up: bool, now: bool) -> &'static str {
    match (now, up) {
        (true, true) => "Increases",
        (true, false) => "Decreases",
        (false, true) => "Increased",
        (false, false) => "Decreased",
    }
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

// ------------------------------------------------------------------------------- damage
/// Damage profile as the community numbers it: range0 is where the first damage stops, so a
/// point at 0 studs with the same damage isn't one of them.
fn points(graph: Option<&Value>) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = match graph {
        Some(Value::Array(a)) => a
            .iter()
            .filter(|p| p.is_object() && p.get("damage").is_some_and(|d| !d.is_null()))
            .map(|p| (fv(p.get("damage")), if truthy(p.get("distance")) { fv(p.get("distance")) } else { 0.0 }))
            .collect(),
        _ => vec![],
    };
    if pts.len() > 1 && pts[0].1 == 0.0 && pts[1].0 == pts[0].0 {
        pts.remove(0);
    }
    pts.into_iter().map(|(d, r)| (pyround::round(d, 4), pyround::round(r, 4))).collect()
}

fn profile(pts: &[(f64, f64)]) -> String {
    let d: Vec<String> = pts.iter().map(|p| numf(p.0)).collect();
    let r: Vec<String> = pts.iter().map(|p| numf(p.1)).collect();
    format!("{} dmg @ {} studs", d.join("-"), r.join("-"))
}

/// Is a longer range better at this point? Not where the damage goes up from here to the next
/// point (or got here by going up).
fn range_good(pts: &[(f64, f64)], i: usize) -> i64 {
    if i + 1 < pts.len() && pts[i + 1].0 != pts[i].0 {
        return if pts[i + 1].0 < pts[i].0 { 1 } else { -1 };
    }
    if i > 0 && pts[i - 1].0 != pts[i].0 {
        return if pts[i].0 < pts[i - 1].0 { 1 } else { -1 };
    }
    1
}

fn damage_changes(a: Option<&Value>, b: Option<&Value>, now: bool) -> Vec<Change> {
    let (a, b) = (points(a), points(b));
    if a == b || a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    if a.len() != b.len() {
        let word = if now { "Changes" } else if b.len() < a.len() { "Simplified" } else { "Extended" };
        out.push(ch("damage", 0, format!("{word} damage profile!"), format!("{} -> {}", profile(&a), profile(&b))));
        // the two ends, where both profiles are plain falling ones
        let falling = |p: &[(f64, f64)]| p.windows(2).all(|w| w[0].0 >= w[1].0);
        if a.len() > 1 && b.len() > 1 && falling(&a) && falling(&b) {
            let two = b.len() == 2;
            let rows = [
                ("damage0", a[0].0, b[0].0),
                (if two { "damage1" } else { "minimum damage" }, a[a.len() - 1].0, b[b.len() - 1].0),
                (if two { "range1" } else { "minimum damage range" }, a[a.len() - 1].1, b[b.len() - 1].1),
            ];
            for (n, x, y) in rows {
                if x != y {
                    out.push(ch("damage", if y > x { 1 } else { -1 }, format!("{} {n}!", verb(y > x, now)), format!("{} -> {}", numf(x), numf(y))));
                }
            }
        }
        return out;
    }
    for i in 0..a.len() {
        if a[i].0 != b[i].0 {
            let up = b[i].0 > a[i].0;
            out.push(ch("damage", if up { 1 } else { -1 }, format!("{} damage{i}!", verb(up, now)), format!("{} -> {}", numf(a[i].0), numf(b[i].0))));
        }
    }
    let moved: Vec<usize> = (0..a.len()).filter(|&i| a[i].1 != b[i].1).collect();
    let good: Vec<i64> = moved.iter().map(|&i| (if b[i].1 > a[i].1 { 1 } else { -1 }) * range_good(&b, i)).collect();
    let one_good = good.iter().all(|g| *g == good[0]);
    let one_way = moved.iter().all(|&i| (b[i].1 > a[i].1) == (b[moved[0]].1 > a[moved[0]].1));
    if a.len() > 2 && moved.len() > 1 && one_good && one_way {
        let seq = |p: &[(f64, f64)]| {
            let mut r: Vec<String> = if p[0].1 != 0.0 { vec!["0".into()] } else { vec![] };
            r.extend(p.iter().map(|x| numf(x.1)));
            r.join("-")
        };
        out.push(ch("ranges", good[0], format!("{} ranges!", verb(b[moved[0]].1 > a[moved[0]].1, now)), format!("{} -> {}", seq(&a), seq(&b))));
    } else {
        for (&i, &g) in moved.iter().zip(&good) {
            out.push(ch("ranges", g, format!("{} range{i}!", verb(b[i].1 > a[i].1, now)), format!("{} -> {}", numf(a[i].1), numf(b[i].1))));
        }
    }
    out
}

// ------------------------------------------------------------------------------- plain stats
fn as_list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        None | Some(Value::Null) => vec![],
        Some(x) => vec![x.clone()],
    }
}

fn modes_text(v: Option<&Value>) -> String {
    let s: Vec<String> = as_list(v).iter().map(|m| firemode_label(&Fm::from_json(m))).collect();
    if s.is_empty() { "none".into() } else { s.join(" / ") }
}

/// `d.get(k) or [True]`
fn modes_or_auto(s: &Map<String, Value>) -> Value {
    match s.get("firemodes") {
        Some(v) if jtruthy(v) => v.clone(),
        _ => json!([true]),
    }
}

/// Changes between two compiled stat tables (recoil and looks aside).
fn stat_changes(a: &Map<String, Value>, b: &Map<String, Value>, now: bool) -> Vec<Change> {
    let mut out = damage_changes(a.get("damageGraph"), b.get("damageGraph"), now);
    let mut done: HashSet<&str> = [
        "damageGraph", "heatfireratekick", "heatfireratemin", "heatfireratecap", "heatfirerateignorelist", "heatfireratespeed",
        "heatfireratedamping", "firerate", "aimwalkspeedmult",
    ]
    .into_iter()
    .collect();
    let add = |out: &mut Vec<Change>, key: &str, label: &str, x: f64, y: f64, d: i64, text: String| {
        out.push(ch(key, (if y > x { 1 } else { -1 }) * d, format!("{} {label}!", verb(y > x, now)), text));
    };
    // fire rate: one number, or one per fire mode
    let (fa, fb) = (as_list(a.get("firerate")), as_list(b.get("firerate")));
    let modes: Vec<String> = as_list(Some(&modes_or_auto(b))).iter().map(|m| firemode_label(&Fm::from_json(m))).collect();
    let (ka, kb) = (a.get("heatfireratekick"), b.get("heatfireratekick"));
    for i in 0..fa.len().max(fb.len()) {
        let pick = |f: &Vec<Value>| f.get(i).or(f.first()).filter(|v| !v.is_null()).cloned();
        let (Some(x), Some(y)) = (pick(&fa), pick(&fb)) else { continue };
        let (x, y) = (fv(Some(&x)), fv(Some(&y)));
        if (x - y).abs() < 1e-6 || (i > 0 && (i >= modes.len() || fb.len() == 1)) {
            continue;
        }
        let lab = if i == 0 {
            if fv(ka) < 0.0 && fv(kb) < 0.0 { "maximum fire rate".to_string() } else { "fire rate".to_string() }
        } else {
            format!("{} fire rate", lower(&modes[i]))
        };
        add(&mut out, "firerate", &lab, x, y, 1, format!("{} -> {} RPM", numf(x), numf(y)));
    }
    let (kaf, kbf) = (fv(ka), fv(kb));
    if truthy(ka) && !truthy(kb) {
        out.push(ch("heat", if kaf < 0.0 { 1 } else { -1 }, format!("No longer has a fire rate ramp{}!", if kaf < 0.0 { "down" } else { "up" }), String::new()));
    } else if truthy(kb) && !truthy(ka) {
        let lim = if kbf < 0.0 { b.get("heatfireratemin") } else { b.get("heatfireratecap") };
        out.push(ch(
            "heat",
            if kbf < 0.0 { -1 } else { 1 },
            format!("Now has a fire rate ramp{}!", if kbf < 0.0 { "down" } else { "up" }),
            if truthy(lim) { format!("to {} RPM", num(lim)) } else { String::new() },
        ));
    } else if !same(ka, kb) {
        out.push(ch(
            "heat",
            if kbf > kaf { 1 } else { -1 },
            format!("{} fire rate ramp{} per shot!", verb(kbf.abs() > kaf.abs(), now), if kbf < 0.0 { "down" } else { "up" }),
            format!("{} -> {}", num(ka), num(kb)),
        ));
    }
    if truthy(ka) && truthy(kb) {
        for k in ["heatfireratemin", "heatfireratecap", "heatfireratespeed", "heatfireratedamping", "heatfirerateignorelist"] {
            done.remove(k);
        }
    }
    // what a player actually walks at while aiming
    let walk = |s: &Map<String, Value>| {
        let f = |k: &str| if truthy(s.get(k)) { fv(s.get(k)) } else { 0.0 };
        f("walkspeed") * f("aimwalkspeedmult")
    };
    let (wa, wb) = (walk(a), walk(b));
    if wa != 0.0 && wb != 0.0 && (wa - wb).abs() > 1e-6 {
        add(&mut out, "aimwalk", "aiming walkspeed", wa, wb, 1, format!("{} -> {}", numf(pyround::round(wa, 2)), numf(pyround::round(wb, 2))));
    }
    for &(k, label, kind, d, _g) in STATS {
        let (x, y) = (a.get(k), b.get(k));
        let d = d as i64;
        if done.contains(k) || same(x, y) {
            continue;
        }
        if kind == "bool" && !truthy(x) && !truthy(y) {
            continue; // off and not set are the same thing
        }
        if (k == "spread" || k == "centerspread") && (!truthy(x) || !truthy(y)) {
            if truthy(x) {
                out.push(ch(k, 1, format!("{} {label}!", if now { "Removes" } else { "No longer has" }), format!("{} -> none", num(x))));
            } else if truthy(y) {
                out.push(ch(k, -1, format!("{} random {label}!", if now { "Adds" } else { "Bullets now have" }), format!("none -> {}", num(y))));
            }
        } else if is_num(x) && is_num(y) {
            let (xf, yf) = (fv(x), fv(y));
            if (xf - yf).abs() < 1e-9 {
                continue;
            }
            let lab = if k == "firecap" && modes.iter().any(|m| m.starts_with("BURST")) { "burst firerate cap" } else { label };
            if kind == "rpm" && k != "firecap" {
                add(&mut out, k, lab, xf, yf, d, format!("{} -> {} RPM", num(x), num(y)));
            } else {
                let f = if show(kind, x) != show(kind, y) { kind } else { "num" };
                add(&mut out, k, lab, xf, yf, d, format!("{} -> {}", show(f, x), show(f, y)));
            }
        } else if kind == "modes" {
            out.push(ch(k, 0, format!("{} fire modes!", if now { "Changes" } else { "Changed" }), format!("{} -> {}", modes_text(x), modes_text(y))));
        } else if kind == "bool" {
            out.push(ch(k, if truthy(y) { d } else { -d }, format!("{}: {label}!", if truthy(y) { "Now" } else { "No longer" }), String::new()));
        } else {
            out.push(ch(k, 0, format!("{} {label}!", if now { "Changes" } else { "Changed" }), format!("{} -> {}", show(kind, x), show(kind, y))));
        }
    }
    out
}

fn visual_keys(a: &Map<String, Value>, b: &Map<String, Value>) -> Vec<String> {
    let empty = |v: Option<&Value>| match v {
        None | Some(Value::Null) => true,
        Some(x) => py_eq(x, &json!([])) || py_eq(x, &Value::Bool(false)),
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))).collect();
    keys.sort();
    keys.into_iter()
        .filter(|k| stat_def(k).is_none() && !NOT_STATS.contains(&k.as_str()))
        .filter(|k| !same(a.get(*k), b.get(*k)) && !(empty(a.get(*k)) && empty(b.get(*k))))
        .cloned()
        .collect()
}

// ------------------------------------------------------------------------------- animations
/// [tactical, empty] reload seconds; an alternate reload ("drum") plays its own animations.
fn reload_times(an: &Map<String, Value>, stats: Option<&Map<String, Value>>) -> [Option<f64>; 2] {
    let alt = |k: &str| stats.and_then(|s| s.get(k)).filter(|v| jtruthy(v)).map(py_str).unwrap_or_default();
    let pick = |alt: &str, n: &str| {
        let k = format!("{alt}{n}");
        if !alt.is_empty() && an.contains_key(&k) { an.get(&k) } else { an.get(n) }
    };
    [anim_seconds(pick(&alt("altreload"), "tacticalreload")), anim_seconds(pick(&alt("altreloadlong"), "reload"))]
}

fn reload_change(ra: [Option<f64>; 2], rb: [Option<f64>; 2], now: bool) -> Vec<Change> {
    let two = |r: &[Option<f64>; 2]| {
        let mut s: Vec<String> = vec![];
        for x in r.iter().flatten() {
            let t = sec(*x);
            if !s.contains(&t) {
                s.push(t);
            }
        }
        if s.is_empty() { "none".to_string() } else { s.join("/") }
    };
    if two(&ra) == two(&rb) || ra.iter().all(Option::is_none) || rb.iter().all(Option::is_none) {
        return vec![];
    }
    let d: Vec<f64> = ra.iter().zip(&rb).filter_map(|(x, y)| Some((*y)? - (*x)?)).collect();
    let mixed = d.iter().any(|v| *v > 0.004) && d.iter().any(|v| *v < -0.004);
    let mut big = 0.0;
    for (i, v) in d.iter().enumerate() {
        if i == 0 || v.abs() > f64::abs(big) {
            big = *v;
        }
    }
    let word = if mixed { (if now { "Changes" } else { "Changed" }).to_string() } else { verb(big > 0.0, now).to_string() };
    vec![ch("tacticalreload", if mixed { 0 } else if big > 0.0 { -1 } else { 1 }, format!("{word} reload time!"), format!("{} -> {}", two(&ra), two(&rb)))]
}

/// stat_changes between two compiled setups, plus the reload time an alternate reload (a drum)
/// changes.
fn cfg_changes(x: &Config, y: &Config, now: bool) -> Vec<Change> {
    let mut out = stat_changes(&x.stats, &y.stats, now);
    let alt = |c: &Config| (c.stats.get("altreload").cloned(), c.stats.get("altreloadlong").cloned());
    let (p, q) = (alt(x), alt(y));
    if !(same(p.0.as_ref(), q.0.as_ref()) && same(p.1.as_ref(), q.1.as_ref())) {
        // the same reload animations otherwise: anim_changes says what they did
        let r = reload_change(reload_times(&x.anims, Some(&x.stats)), reload_times(&y.anims, Some(&y.stats)), now);
        if !r.is_empty() {
            // the times say it ("drum": 1.97s/2.39s -> 3.94s/4.48s); one as long just says it's another animation
            out.retain(|c| c.key != "altreload" && c.key != "altreloadlong");
            out.extend(r);
        }
    }
    out
}

/// `(\w+?)(tacticalreload|reload)` as re.fullmatch has it
fn reload_name(n: &str) -> Option<(String, &'static str)> {
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    for suffix in ["tacticalreload", "reload"] {
        if let Some(p) = n.strip_suffix(suffix)
            && word(p)
        {
            return Some((p.to_string(), suffix));
        }
    }
    None
}

/// Reload and cycling times -> (changes, names of other changed animations).
fn anim_changes(a: &Map<String, Value>, b: &Map<String, Value>) -> (Vec<Change>, Vec<String>) {
    let mut out = reload_change(reload_times(a, None), reload_times(b, None), false);
    let mut other = vec![];
    let mut names: Vec<&String> = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))).collect();
    names.sort();
    for n in names {
        let (x, y) = (a.get(n), b.get(n));
        if n == "tacticalreload" || n == "reload" || same(x, y) {
            continue;
        }
        let label = anim_label(n).map(str::to_string).or_else(|| {
            reload_name(n).map(|(p, s)| format!("{p} reload time ({})", if s == "tacticalreload" { "tactical" } else { "empty" }))
        });
        let (x, y) = (anim_seconds(x), anim_seconds(y));
        match (label, x, y) {
            (Some(label), Some(x), Some(y)) if (x - y).abs() > 0.004 => {
                out.push(ch(&format!("tacticalreload:{n}"), if y > x { -1 } else { 1 }, format!("{} {label}!", verb(y > x, false)), format!("{} -> {}", sec(x), sec(y))));
            }
            _ => other.push(n.clone()),
        }
    }
    (out, other)
}

// ------------------------------------------------------------------------------- recoil
fn recoil_of(c: &Config) -> Value {
    canonical(c.stats.get("recoil").unwrap_or(&Value::Null))
}

/// A spray's climb (how far the average pattern drifts from aim) and spread (the random scatter
/// around it), in studs at 50.
fn spray(cfg: &Config, aiming: bool) -> (f64, f64) {
    let mut c = cfg.clone();
    // the recoil alone
    c.stats = cfg.stats.iter().filter(|(k, _)| !["spread", "centerspread", "pelletcount"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mag = if truthy(c.stats.get("magsize")) { fv(c.stats.get("magsize")).trunc() as i64 } else { 1 };
    let st = SimSettings { distance: 50.0, aiming, runs: 400, seed: Some(vec![20261]), gravity: false, shots: Some(mag.clamp(1, 20)), ..Default::default() };
    let r = crate::simulate::simulate(&c, &st);
    let runs = r.runs.max(1);
    let k = r.impacts.len() / 2 / runs;
    let p = |run: usize, j: usize, c: usize| {
        let v = r.impacts[(run * k + j) * 2 + c];
        if c == 1 { v - r.target_cy } else { v }
    };
    // np.nanmean(p, axis=0): run by run
    let mut mid = vec![[0.0f64; 2]; k];
    for (j, m) in mid.iter_mut().enumerate() {
        for (c, o) in m.iter_mut().enumerate() {
            let (mut s, mut n) = (0.0, 0usize);
            for run in 0..runs {
                let v = p(run, j, c);
                if !v.is_nan() {
                    s += v;
                    n += 1;
                }
            }
            *o = s / n as f64;
        }
    }
    let rms_mid = crate::np::nanmean(&mid.iter().map(|m| m[0] * m[0] + m[1] * m[1]).collect::<Vec<_>>()).sqrt();
    let mut sq = Vec::with_capacity(runs * k);
    for run in 0..runs {
        for (j, m) in mid.iter().enumerate() {
            let (dx, dy) = (p(run, j, 0) - m[0], p(run, j, 1) - m[1]);
            sq.push(dx * dx + dy * dy);
        }
    }
    (rms_mid, crate::np::nanmean(&sq).sqrt())
}

fn visual_group(g: &str) -> bool {
    g.contains("Translation") || g.contains("CameraHead")
}

/// How the recoil differs, from simulated sprays of both (with everything but the recoil taken
/// from the new version, so fire rate changes don't count).
fn recoil_changes(ca: &Config, cb: &Config, now: bool) -> Vec<Change> {
    let (a, b) = (recoil_of(ca), recoil_of(cb));
    if py_eq(&a, &b) {
        return vec![];
    }
    let (am, bm) = (a.as_object().unwrap(), b.as_object().unwrap());
    let groups: Vec<&String> = am.keys().filter(|g| !py_eq(&am[*g], &bm[*g])).collect();
    let aimed = groups.iter().any(|g| g.starts_with("aim"));
    let mut c2 = ca.clone();
    c2.stats = cb.stats.clone();
    c2.stats.insert("recoil".into(), ca.stats.get("recoil").cloned().unwrap_or(Value::Null));
    c2.pose = cb.pose.clone();
    c2.anims = cb.anims.clone();
    let (x, y) = (spray(&c2, aimed), spray(cb, aimed));
    let mut rel = [("climb", 0.0f64), ("spread", 0.0f64)];
    for (r, (x, y)) in rel.iter_mut().zip([(x.0, y.0), (x.1, y.1)]) {
        // under a twentieth of a stud both ways: nothing anyone could notice
        r.1 = if x.max(y) < 0.05 { 0.0 } else { (y - x) / x.max(0.05) };
        if r.1.abs() < 0.015 {
            r.1 = 0.0;
        }
    }
    let pre = if aimed { "" } else { "hipfire " };
    if rel.iter().all(|r| r.1 == 0.0) {
        let what = if groups.iter().all(|g| visual_group(g)) { "visual recoil".to_string() } else { format!("{pre}recoil") };
        return vec![ch("recoil", 0, format!("{} {what}!", if now { "Adjusts" } else { "Adjusted" }), String::new())];
    }
    let say = |what: &str, r: f64| {
        let size = if r.abs() < 0.12 { "Slightly " } else if r.abs() >= 0.35 { "Significantly " } else { "" };
        let v = verb(r > 0.0, now);
        let det: Vec<String> = rel
            .iter()
            .filter(|(k, x)| *x != 0.0 && (what == "recoil" || what == format!("recoil {k}")))
            .map(|(k, x)| format!("{k} {:+.0}%", x * 100.0))
            .collect();
        ch("recoil", if r > 0.0 { -1 } else { 1 }, format!("{size}{} {pre}{what}!", if size.is_empty() { v.to_string() } else { lower(v) }), det.join(", "))
    };
    let (c, sp) = (rel[0].1, rel[1].1);
    if c != 0.0 && sp != 0.0 && (c > 0.0) == (sp > 0.0) {
        return vec![say("recoil", if c.abs() >= sp.abs() { c } else { sp })];
    }
    rel.iter().filter(|r| r.1 != 0.0).map(|(k, r)| say(&format!("recoil {k}"), *r)).collect()
}

/// Every changed recoil number.
fn recoil_lines(ca: &Config, cb: &Config, indent: usize) -> Vec<Value> {
    let (a, b) = (recoil_of(ca), recoil_of(cb));
    let mut out = vec![];
    for (g, ga) in a.as_object().unwrap() {
        let rec = g.ends_with("Recovery");
        let base = if rec { &g[..g.len() - 8] } else { g.as_str() };
        let name = format!("{} {}{}", if base.starts_with("aim") { "aim" } else { "hip" }, part_name(&base[3..]).unwrap_or(""), if rec { " recovery" } else { "" });
        for ax in ["x", "y", "z"] {
            let (mut x, mut y) = (&ga[ax], &b[g][ax]);
            if py_eq(x, y) {
                continue;
            }
            if rec {
                if !py_eq(&x["delay"], &y["delay"]) {
                    out.push(format!("{name} {ax} delay: {} -> {}", num(Some(&x["delay"])), num(Some(&y["delay"]))));
                }
                x = &x["layers"];
                y = &y["layers"];
            }
            let (xs, ys) = (x.as_array().cloned().unwrap_or_default(), y.as_array().cloned().unwrap_or_default());
            for i in 0..xs.len().max(ys.len()) {
                match (xs.get(i), ys.get(i)) {
                    (Some(p), Some(q)) => {
                        if !py_eq(p, q) {
                            let (p, q) = (p.as_array().unwrap(), q.as_array().unwrap());
                            let parts: Vec<String> = (0..p.len())
                                .filter(|&j| !py_eq(&p[j], q.get(j).unwrap_or(&Value::Null)))
                                .map(|j| format!("{} {} -> {}", COLS[j], num(Some(&p[j])), num(q.get(j))))
                                .collect();
                            out.push(format!("{name} {ax}{}: {}", i + 1, parts.join(", ")));
                        }
                    }
                    (p, q) => {
                        let v = q.or(p).and_then(Value::as_array).cloned().unwrap_or_default();
                        let vals: Vec<String> = v.iter().map(|x| num(Some(x))).collect();
                        out.push(format!("{name} {ax}{}: {} ({})", i + 1, if p.is_none() { "added" } else { "removed" }, vals.join(" / ")));
                    }
                }
            }
        }
    }
    out.into_iter().map(|t| l("recoil", format!("{}· {t}", "\t".repeat(indent)))).collect()
}

// ------------------------------------------------------------------------------- attachments
/// A modifier's (type, path, extras), comparable as Python compares the tuple.
#[derive(Clone)]
struct ModKey {
    t: String,
    path: Vec<Value>,
    extra: Vec<(String, String)>,
    id: String,
}

fn key_id(v: &Value) -> String {
    match v {
        Value::Number(n) => format!("n{:?}", n.as_f64().unwrap_or(0.0)),
        Value::Bool(b) => format!("n{:?}", f64::from(u8::from(*b))),
        Value::Array(a) => format!("({})", a.iter().map(key_id).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

/// Attachment modifiers as {(type, path, extras): net value}; repeats combine as in game.
fn mod_items(mods: Option<&Value>) -> Vec<(ModKey, Value)> {
    let mut out: Vec<(ModKey, Value)> = vec![];
    let Some(Value::Object(mods)) = mods else { return out };
    for (t, lst) in mods {
        let Value::Array(lst) = lst else { continue };
        for m in lst {
            let Value::Object(m) = m else { continue };
            let path: Vec<Value> = match m.get("indexPath") {
                Some(Value::Array(p)) => p.clone(),
                other => vec![other.cloned().unwrap_or(Value::Null)],
            };
            let extra: Vec<(String, String)> = ["valueIndex", "indexList", "insertIndex", "removeIndex", "overrideIndex"]
                .iter()
                .filter_map(|k| m.get(*k).map(|v| (k.to_string(), dumps(v, true))))
                .collect();
            let id = format!("{t}|{}|{:?}", path.iter().map(key_id).collect::<Vec<_>>().join(","), extra);
            let key = ModKey { t: t.clone(), path, extra, id };
            let v = m.get("value").cloned().unwrap_or(Value::Null);
            let pos = out.iter().position(|(k, _)| k.id == key.id);
            if ["relativeMultipliers", "tableRelativeMultipliers", "tableInserters", "tableRemovers", "adders"].contains(&t.as_str()) {
                match pos {
                    Some(i) => {
                        if let Value::Array(a) = &mut out[i].1 {
                            a.push(v);
                        }
                    }
                    None => out.push((key, json!([v]))),
                }
            } else if let Some(i) = pos.filter(|&i| t.contains("Multipliers") && is_num(Some(&v)) && is_num(Some(&out[i].1))) {
                let (a, b) = (&out[i].1, &v);
                out[i].1 = if a.is_i64() && b.is_i64() {
                    json!(a.as_i64().unwrap().wrapping_mul(b.as_i64().unwrap()))
                } else {
                    json!(fv(Some(a)) * fv(Some(b)))
                };
            } else {
                match pos {
                    Some(i) => out[i].1 = v,
                    None => out.push((key, v)),
                }
            }
        }
    }
    for (k, v) in out.iter_mut() {
        if k.t.contains("elativeMultipliers") {
            let vs: Vec<f64> = v.as_array().into_iter().flatten().filter(|x| is_num(Some(x))).map(|x| fv(Some(x))).collect();
            let (mut pos, mut neg) = (0.0, 0.0);
            for x in &vs {
                if *x > 0.0 {
                    pos += x;
                } else {
                    neg += x;
                }
            }
            *v = json!((1.0 + pos) / (1.0 - neg));
        }
    }
    out
}

fn pct(m: Option<f64>) -> String {
    match m {
        None => "none".into(),
        Some(m) => {
            let s = py_g((m - 1.0) * 100.0, 3);
            if s.starts_with('-') { format!("{s}%") } else { format!("+{s}%") }
        }
    }
}

fn tup(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        other => vec![other.clone()],
    }
}

type Rec = (Vec<Value>, Option<Value>, Option<Value>, bool);

/// What an attachment several guns share does to their recoil, worded like a gun's recoil line.
/// Read from its raw numbers ([damping, speed, mean, variance] per spring): the mean is the kick
/// that makes the climb, the variance the spread; a smaller multiplier on them is less recoil.
/// Damping, speed and recovery can go either way.
fn shared_recoil(rec: &[Rec]) -> Change {
    let groups: Vec<String> = rec.iter().flat_map(|(path, ..)| path.first().map(tup).unwrap_or_default()).map(|g| py_str(&g)).collect();
    if groups.iter().all(|g| visual_group(g)) {
        return ch("recoil", 0, "Adjusts visual recoil!".into(), String::new());
    }
    let aimed = groups.iter().any(|g| g.starts_with("aim") && !visual_group(g));
    let pre = if aimed { "" } else { "hipfire " };
    let (mut moved, mut unknown) = (vec![], false);
    for (path, x, y, mul) in rec {
        let gs: Vec<String> = path
            .first()
            .map(tup)
            .unwrap_or_default()
            .iter()
            .map(py_str)
            .filter(|g| !visual_group(g) && g.starts_with(if aimed { "aim" } else { "hip" }))
            .collect();
        if gs.is_empty() {
            continue;
        }
        let cols = if path.len() >= 4 { tup(path.last().unwrap()) } else { vec![] };
        let pq = if *mul {
            let f = |v: &Option<Value>| match v {
                None | Some(Value::Null) => Some(1.0),
                Some(v) if is_num(Some(v)) => Some(fv(Some(v))),
                _ => None,
            };
            f(x).zip(f(y)).map(|(p, q)| (p, q, false))
        } else if is_num(x.as_ref()) && is_num(y.as_ref()) && truthy(x.as_ref()) {
            Some((fv(x.as_ref()).abs(), fv(y.as_ref()).abs(), true))
        } else {
            None
        };
        let bad_cols = cols.is_empty() || cols.iter().any(|c| !(py_eq(c, &json!(3)) || py_eq(c, &json!(4))));
        match pq {
            Some((p, q, setter)) if p > 0.0 && q >= 0.0 && !gs.iter().any(|g| g.ends_with("Recovery")) && !bad_cols => {
                for c in &cols {
                    if (q - p).abs() > 1e-9 {
                        moved.push((if py_eq(c, &json!(3)) { "climb" } else { "spread" }, p, q, setter));
                    }
                }
            }
            _ => unknown = true,
        }
    }
    if unknown {
        return ch("recoil", 0, format!("Adjusts {pre}recoil!"), String::new());
    }
    let m: Vec<(&str, f64, f64)> = moved.iter().map(|(k, p, q, _)| (*k, *p, *q)).collect();
    let (good, text) = recoil_wording(&m, pre, moved.iter().any(|x| x.3));
    ch("recoil", good, text, String::new())
}

/// [(climb / spread, before, now)] of an attachment's recoil multipliers (1 = none) -> (good,
/// text), said against what it did before: "Now decreases recoil climb!", "Decreases recoil
/// climb slightly more!", "No longer decreases recoil spread!". plain: set values, not
/// multipliers (just which way the recoil went).
fn recoil_wording(moved: &[(&str, f64, f64)], pre: &str, plain: bool) -> (i64, String) {
    let ups: Vec<f64> = moved.iter().map(|(_, p, q)| q / p - 1.0).collect();
    if ups.is_empty() || (ups.iter().any(|v| *v > 0.0) && ups.iter().any(|v| *v < 0.0)) {
        return (0, format!("Adjusts {pre}recoil!"));
    }
    let up = ups[0] > 0.0;
    let mut kinds: Vec<&str> = vec![];
    for (k, ..) in moved {
        if !kinds.contains(k) {
            kinds.push(k);
        }
    }
    let what = if kinds.len() > 1 { format!("{pre}recoil") } else { format!("{pre}recoil {}", kinds[0]) };
    let big = ups.iter().fold(f64::NEG_INFINITY, |m, v| if v.abs() > m { v.abs() } else { m });
    let good = if up { -1 } else { 1 };
    let sized = |up: bool| {
        let size = if big < 0.12 { "Slightly " } else if big >= 0.35 { "Significantly " } else { "" };
        let v = verb(up, true);
        format!("{size}{} {what}!", if size.is_empty() { v.to_string() } else { lower(v) })
    };
    if plain {
        return (good, sized(up));
    }
    if moved.iter().all(|(_, p, _)| (p - 1.0).abs() < 1e-9) {
        return (good, format!("Now {} {what}!", lower(verb(up, true))));
    }
    if moved.iter().all(|(_, _, q)| (q - 1.0).abs() < 1e-9) {
        return (good, format!("No longer {} {what}!", lower(verb(!up, true))));
    }
    let same_side = moved.iter().all(|(_, p, q)| (*p > 1.0) == (*q > 1.0) && (p - 1.0).abs() > 1e-9 && (q - 1.0).abs() > 1e-9);
    let side = moved[0].1 > 1.0;
    if same_side && moved.iter().all(|(_, p, _)| (*p > 1.0) == side) {
        let more = moved.iter().all(|(_, p, q)| (q - 1.0).abs() > (p - 1.0).abs());
        let less = moved.iter().all(|(_, p, q)| (q - 1.0).abs() < (p - 1.0).abs());
        if more || less {
            let size = if big < 0.12 { "slightly " } else if big >= 0.35 { "a lot " } else { "" };
            return (good, format!("{} {what} {size}{}!", verb(side, true), if more { "more" } else { "less" }));
        }
    }
    (good, sized(up))
}

/// Changes to an attachment several guns use: by what it does, not by gun.
fn shared_lines(old: &Value, new: &Value) -> Vec<Value> {
    let (a, b) = (mod_items(old.get("mods")), mod_items(new.get("mods")));
    let (mut out, mut raw, mut vis, mut rec): (Vec<Change>, Vec<Value>, Vec<String>, Vec<Rec>) = (vec![], vec![], vec![], vec![]);
    let mut keys: Vec<&ModKey> = vec![];
    for (k, _) in a.iter().chain(b.iter()) {
        if !keys.iter().any(|x| x.id == k.id) {
            keys.push(k);
        }
    }
    let get = |l: &Vec<(ModKey, Value)>, k: &ModKey| l.iter().find(|x| x.0.id == k.id).map(|x| x.1.clone());
    for k in keys {
        let (x, y) = (get(&a, k), get(&b, k));
        let (xr, yr) = (x.as_ref(), y.as_ref());
        if same(xr, yr) || (is_num(xr) && is_num(yr) && (fv(xr) - fv(yr)).abs() < 1e-9) {
            continue;
        }
        let mul = k.t.contains("ultipliers");
        let Some(p0) = k.path.first() else { continue };
        let ks = tup(p0);
        if ks.iter().any(|x| x.as_str() == Some("recoil")) {
            rec.push((k.path[1..].to_vec(), x.clone(), y.clone(), mul));
            continue;
        }
        for key in &ks {
            let ks_ = py_str(key);
            let (label, d) = if key.as_str() == Some("damageGraph") {
                let col = k.extra.iter().find(|e| e.0 == "valueIndex").map(|e| e.1.clone()).unwrap_or_else(|| "\"damage\"".into());
                let col = col.trim_matches('"');
                (match col { "distance" => "range", "damage" => "damage", _ => "damage profile" }.to_string(), 1)
            } else if let Some(s) = key.as_str().and_then(stat_def) {
                (s.1.to_string(), s.3 as i64)
            } else {
                vis.push(ks_);
                continue;
            };
            if mul {
                let f = |v: &Option<Value>| match v {
                    None | Some(Value::Null) => 1.0,
                    Some(v) => fv(Some(v)),
                };
                let (p, q) = (f(&x), f(&y));
                let xn = xr.is_none_or(Value::is_null);
                let yn = yr.is_none_or(Value::is_null);
                let (text, det) = if xn {
                    (format!("Now {} {label}!", lower(verb(q > 1.0, true))), pct(Some(q)))
                } else if yn || (q - 1.0).abs() < 1e-9 {
                    (format!("No longer {} {label}!", lower(verb(p > 1.0, true))), format!("{} -> none", pct(Some(p))))
                } else if (p > 1.0) == (q > 1.0) {
                    let what = if d == 0 { "change" } else if (q > 1.0) == (d > 0) { "bonus" } else { "penalty" };
                    (format!("{} {label} {what}!", verb((q - 1.0).abs() > (p - 1.0).abs(), false)), format!("{} -> {}", pct(Some(p)), pct(Some(q))))
                } else {
                    (format!("Now {} {label}!", lower(verb(q > 1.0, true))), format!("{} -> {}", pct(Some(p)), pct(Some(q))))
                };
                out.push(ch(&ks_, (if q > p { 1 } else { -1 }) * d, text, det));
            } else if is_num(xr) && is_num(yr) {
                let up = fv(yr) > fv(xr);
                out.push(ch(&ks_, (if up { 1 } else { -1 }) * d, format!("{} {label}!", verb(up, false)), format!("{} -> {}", num(xr), num(yr))));
            } else if (ks_ == "spread" || ks_ == "centerspread") && (is_num(xr) || is_num(yr)) && !(truthy(xr) && truthy(yr)) {
                // coloured like a gun's (stat_changes): random spread added is worse, gone is better
                if truthy(xr) {
                    out.push(ch(&ks_, 1, format!("No longer adds random {label}!"), format!("{} -> none", num(xr))));
                } else {
                    out.push(ch(&ks_, -1, format!("Now adds random {label}!"), format!("none -> {}", num(yr))));
                }
            } else {
                let sh = |v: Option<&Value>| match v {
                    Some(v @ (Value::Object(_) | Value::Array(_))) => cut(&dumps(v, false), 60),
                    other => num(other),
                };
                out.push(ch(&ks_, 0, format!("Changed {label}!"), format!("{} -> {}", sh(xr), sh(yr))));
            }
        }
    }
    if !rec.is_empty() {
        out.push(shared_recoil(&rec));
        raw = shared_recoil_lines(&rec);
    }
    let mut lines = render(out, 0);
    if !vis.is_empty() {
        let mut u: Vec<String> = vec![];
        for v in vis {
            if !u.contains(&v) {
                u.push(v);
            }
        }
        lines.push(l("visual", line(SAME, &format!("Updated looks / sight! [{}]", u.join(", ")), "", 0)));
    }
    lines.extend(raw);
    lines
}

/// "aimCameraBodyRecovery" -> "aim camera recovery", as recoil_lines names them.
fn recoil_part(g: &str) -> String {
    let rec = g.ends_with("Recovery");
    let base = if rec { &g[..g.len() - 8] } else { g };
    let part = if base.len() >= 3 && (base.starts_with("aim") || base.starts_with("hip")) { part_name(&base[3..]) } else { None };
    match part {
        Some(p) => format!("{} {p}{}", &base[..3], if rec { " recovery" } else { "" }),
        None => g.to_string(),
    }
}

fn is_int(v: &Value) -> bool {
    matches!(v, Value::Bool(_)) || matches!(v, Value::Number(n) if n.is_i64() || n.is_u64())
}

/// An attachment's raw recoil multipliers, one line per spring like a gun's ("· aim camera x1:
/// mean -10.7% -> -16.7%, variance none -> +5%").
fn shared_recoil_lines(rec: &[Rec]) -> Vec<Value> {
    // (g, ax, i) -> [(c, [(x, y, mul)])], both in the order first seen
    type Cell = (Value, Value, Value, Vec<(Value, Vec<(Option<Value>, Option<Value>, bool)>)>);
    let mut cells: Vec<Cell> = vec![];
    let mut put = |g: Value, ax: Value, i: Value, c: Value, item: (Option<Value>, Option<Value>, bool)| {
        let pos = cells.iter().position(|x| key_id(&x.0) == key_id(&g) && key_id(&x.1) == key_id(&ax) && key_id(&x.2) == key_id(&i));
        let cell = match pos {
            Some(p) => &mut cells[p],
            None => {
                cells.push((g, ax, i, vec![]));
                cells.last_mut().unwrap()
            }
        };
        match cell.3.iter().position(|x| key_id(&x.0) == key_id(&c)) {
            Some(p) => cell.3[p].1.push(item),
            None => cell.3.push((c, vec![item])),
        }
    };
    for (path, x, y, mul) in rec {
        let parts: Vec<Vec<Value>> = path.iter().map(tup).collect();
        if parts.len() == 4 {
            for g in &parts[0] {
                for ax in &parts[1] {
                    for i in &parts[2] {
                        for c in &parts[3] {
                            put(g.clone(), ax.clone(), i.clone(), c.clone(), (x.clone(), y.clone(), *mul));
                        }
                    }
                }
            }
        } else {
            // not one number of one spring: as the game has it
            let wh: Vec<String> = parts.iter().map(|p| p.iter().map(py_str).collect::<Vec<_>>().join("+")).collect();
            put(Value::String(wh.join(".")), Value::Null, Value::Null, Value::Null, (x.clone(), y.clone(), *mul));
        }
    }
    let order = |g: &Value| -> usize {
        let Some(g) = g.as_str() else { return 99 };
        RECOIL_GROUPS.iter().enumerate().find_map(|(n, x)| {
            if *x == g {
                Some(2 * n)
            } else if format!("{x}Recovery") == g {
                Some(2 * n + 1)
            } else {
                None
            }
        }).unwrap_or(99)
    };
    let nz = |v: &Value| if jtruthy(v) { fv(Some(v)) } else { 0.0 };
    cells.sort_by(|a, b| {
        order(&a.0).cmp(&order(&b.0)).then_with(|| py_str(&a.1).cmp(&py_str(&b.1))).then_with(|| nz(&a.2).partial_cmp(&nz(&b.2)).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut out = vec![];
    for (g, ax, i, mut cols) in cells {
        cols.sort_by(|(a, _), (b, _)| {
            let k = |c: &Value| (!is_int(c), if is_int(c) { String::new() } else { py_str(c) }, if is_int(c) { fv(Some(c)) } else { 0.0 });
            let (x, y) = (k(a), k(b));
            x.0.cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.partial_cmp(&y.2).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut said = vec![];
        for (c, vs) in &cols {
            let (a, b): (String, String);
            if vs.iter().all(|v| v.2) {
                // multipliers on one number multiply
                let net = |k: usize| -> Option<f64> {
                    let get = |v: &(Option<Value>, Option<Value>, bool)| if k == 0 { v.0.clone() } else { v.1.clone() };
                    if vs.iter().all(|v| get(v).is_none_or(|x| x.is_null())) {
                        return None;
                    }
                    let mut p = 1.0;
                    for v in vs {
                        p *= match get(v) {
                            None | Some(Value::Null) => 1.0,
                            Some(x) => fv(Some(&x)),
                        };
                    }
                    Some(p)
                };
                let (x, y) = (net(0), net(1));
                if x == y || matches!((x, y), (Some(p), Some(q)) if (p - q).abs() < 1e-9) {
                    continue;
                }
                (a, b) = (pct(x), pct(y));
            } else {
                let last = vs.last().unwrap();
                let f = |v: &Option<Value>| match v {
                    None | Some(Value::Null) => "none".to_string(),
                    Some(v) => cut(&dumps(v, false), 60),
                };
                (a, b) = (f(&last.0), f(&last.1));
            }
            let name = match c {
                Value::Null => String::new(),
                c if is_int(c) && (1.0..=COLS.len() as f64).contains(&fv(Some(c))) => COLS[fv(Some(c)) as usize - 1].to_string(),
                c => py_str(c),
            };
            said.push(format!("{}{a} -> {b}", if name.is_empty() { String::new() } else { name + " " }));
        }
        if !said.is_empty() {
            let wh = if ax.is_null() { py_str(&g) } else { format!("{} {}{}", recoil_part(&py_str(&g)), py_str(&ax), py_str(&i)) };
            out.push(l("recoil", format!("\t· {wh}: {}", said.join(", "))));
        }
    }
    out
}

fn one_line(t: Option<&Value>) -> String {
    t.and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------------------------- the changelog
fn obj<'a>(v: Option<&'a Value>) -> &'a Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    v.and_then(Value::as_object).unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

fn comp(gd: &mut GameData, w: &str, slot: Option<(&str, &str)>) -> Rc<Config> {
    let atts: Atts = slot.map(|(s, n)| vec![(s.to_string(), n.to_string())]).unwrap_or_default();
    gd.compile(w, &atts).expect("the gun compiles")
}

struct Diff {
    a: GameData,
    b: GameData,
    /// the new guns with the old attachments: tells what's the attachment's doing from what's the
    /// gun's (h: all old; h2: only what's set per gun is old, for attachments several guns share)
    h: Option<GameData>,
    h2: Option<GameData>,
    /// attachment -> the guns that have it (either version), in the order first seen
    users: HashMap<String, Vec<String>>,
    misc: Vec<Value>,
}

impl Diff {
    fn new(a: GameData, b: GameData) -> Diff {
        let mut users: HashMap<String, Vec<String>> = HashMap::new();
        for gd in [&a, &b] {
            for (w, d) in &gd.raw_weapons {
                for s in obj(d.get("attachments")).values() {
                    let names: Vec<String> = match s {
                        Value::Object(m) => m.keys().cloned().collect(),
                        Value::Array(x) => x.iter().map(py_str).collect(),
                        _ => vec![],
                    };
                    for n in names {
                        let u = users.entry(n).or_default();
                        if !u.contains(w) {
                            u.push(w.clone());
                        }
                    }
                }
            }
        }
        Diff { a, b, h: None, h2: None, users, misc: vec![] }
    }

    fn own(&self, n: &str) -> bool {
        self.users.get(n).is_some_and(|u| u.len() == 1)
    }

    /// Kills an attachment several guns use needs by default, before and now.
    fn kills(&self, n: &str) -> Option<(Value, Value)> {
        if self.own(n) { None } else { Some((self.a.att_kills_raw(n), self.b.att_kills_raw(n))) }
    }

    fn gun_name(gd: &GameData, w: &str) -> String {
        match gd.raw_weapons[w]["data"].get("displayname") {
            Some(v) if jtruthy(v) => py_str(v),
            _ => w.to_string(),
        }
    }

    fn att_name(gd: &GameData, w: &str, n: &str) -> String {
        for s in SLOTS {
            let e = obj(gd.raw_weapons[w].get("attachments")).get(s).and_then(|x| x.get(n));
            if let Some(Value::Object(e)) = e
                && let Some(d) = e.get("displayname").filter(|v| jtruthy(v))
            {
                return py_str(d);
            }
        }
        match gd.raw_attachments.get(n).and_then(|a| a.get("displayname")) {
            Some(d) if jtruthy(d) => py_str(d),
            _ => n.to_string(),
        }
    }

    // ------------------------------------------------------------------ one attachment on one gun
    /// What an attachment that's new in the game does on the new gun.
    fn new_attachment(&mut self, w: &str, slot: &str, n: &str) -> Vec<Value> {
        let (c0, c1) = (comp(&mut self.b, w, None), comp(&mut self.b, w, Some((slot, n))));
        let mut chs = cfg_changes(&c0, &c1, true);
        chs.extend(recoil_changes(&c0, &c1, true));
        let info = one_line(self.b.raw_attachments.get(n).and_then(|a| a.get("info")));
        let mut out = vec![l("", tags(&format!("{CONV} {}", Diff::att_name(&self.b, w, n).to_uppercase()), true, self.b.is_test_attachment(w, slot, n)))];
        if !info.is_empty() {
            out.push(l("", line(SAME, &info, "", 1)));
        }
        out.push(l("", line(SAME, &format!("{} kill requirement!", self.b.kill_req(w, slot, n)), "", 1)));
        out.extend(render(chs, 1));
        out.extend(recoil_lines(&c0, &c1, 2));
        out
    }

    /// Changes to an attachment, as they come out on this gun -> (lines, looks keys).
    fn attachment(&mut self, w: &str, slot: &str, n: &str) -> (Vec<Value>, Vec<String>) {
        let (a0, la) = (comp(&mut self.a, w, None), comp(&mut self.a, w, Some((slot, n))));
        let (b0, lb) = (comp(&mut self.b, w, None), comp(&mut self.b, w, Some((slot, n))));
        let own = self.own(n);
        let h = if own { self.h.as_mut() } else { self.h2.as_mut() }.expect("built for the guns that changed");
        let lh = comp(h, w, Some((slot, n)));
        // what the attachment itself changes (rather than the gun under it), and what it changed / changes at all
        let fam = |c: &Change| if c.key == "ranges" { "damage".to_string() } else { c.key.clone() };
        let mine: HashSet<String> = cfg_changes(&lh, &lb, false).iter().map(fam).collect();
        let was: HashSet<String> = cfg_changes(&a0, &la, false).iter().map(fam).collect();
        let does: HashSet<String> = cfg_changes(&b0, &lb, false).iter().map(fam).collect();
        let mut said = HashSet::new();
        let mut chs = vec![];
        for mut c in cfg_changes(&la, &lb, false) {
            if !mine.contains(&fam(&c)) {
                continue;
            }
            said.insert(fam(&c));
            let (word, rest) = c.text.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((c.text.clone(), String::new()));
            if ["Increased", "Decreased", "Changed"].contains(&word.as_str()) {
                if !was.contains(&fam(&c)) {
                    c.text = format!("Now {}s {rest}", lower(&word[..word.len() - 1]));
                } else if !does.contains(&fam(&c)) {
                    c.text = format!("No longer changes {rest}");
                }
            }
            chs.push(c);
        }
        // it makes up for a change of the gun's, so the result is the same as before
        for mut c in cfg_changes(&b0, &lb, true) {
            let f = fam(&c);
            if mine.contains(&f) && !said.contains(&f) && !was.contains(&f) {
                let mut it = c.text.chars();
                let first = it.next().map(|x| x.to_lowercase().collect::<String>()).unwrap_or_default();
                c.text = format!("Now {first}{}", it.as_str());
                chs.push(c);
            }
        }
        let mut raw = vec![];
        if !py_eq(&recoil_of(&lh), &recoil_of(&lb)) {
            chs.extend(recoil_changes(&lh, &lb, false));
            raw = recoil_lines(&lh, &lb, 2);
        }
        let mut out = render(chs, 1);
        out.extend(raw);
        (out, visual_keys(&lh.stats, &lb.stats))
    }

    // ------------------------------------------------------------------ one gun
    fn gun(&mut self, w: &str) -> Vec<Value> {
        let (aw, bw) = (self.a.raw_weapons[w].clone(), self.b.raw_weapons[w].clone());
        let (ca, cb) = (comp(&mut self.a, w, None), comp(&mut self.b, w, None));
        let (mut head, mut looks, mut changes, mut blocks): (Vec<Value>, Vec<String>, Vec<Change>, Vec<Value>) = (vec![], vec![], vec![], vec![]);
        let say = |head: &mut Vec<Value>, t: String, d: String| head.push(l("", line(SAME, &t, &d, 0)));
        let (na, nb) = (Diff::gun_name(&self.a, w), Diff::gun_name(&self.b, w));
        if na != nb {
            say(&mut head, format!("Formerly named \"{na}\""), String::new());
            self.misc.push(l("", line(SAME, &format!("{na} has been renamed to \"{nb}\""), "", 0)));
        }
        let (cla, clb) = (py_str(&aw["class"]), py_str(&bw["class"]));
        if aw["class"] != bw["class"] {
            say(&mut head, format!("Moved to {}!", lower(&clb)), format!("{} -> {}", lower(&cla), lower(&clb)));
        }
        let (ra, rb) = (self.a.unlock_rank_raw(w), self.b.unlock_rank_raw(w));
        if !ra.is_null() && !rb.is_null() && !py_eq(&ra, &rb) {
            let (x, y) = (fv(Some(&ra)), fv(Some(&rb)));
            changes.push(ch("rank", if y < x { 1 } else { -1 }, format!("{} rank unlock!", verb(y > x, false)), format!("{} -> {}", py_str(&ra), py_str(&rb))));
        } else if !py_eq(&ra, &rb) {
            say(&mut head, "Changed rank unlock!".into(), format!("{} -> {}", num(Some(&ra)), num(Some(&rb))));
        }
        changes.extend(cfg_changes(&ca, &cb, false));
        let (an, other) = anim_changes(obj(aw.get("anims")), obj(bw.get("anims")));
        changes.extend(an);
        changes.extend(recoil_changes(&ca, &cb, false));
        if !same(aw["data"].get("description"), bw["data"].get("description")) {
            looks.push("Updated description!".into());
        }
        // attachments
        let mut added: Vec<(String, (Vec<String>, bool))> = vec![];
        let (mut removed, mut mounts): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut kills: Vec<((i64, i64), Vec<String>)> = vec![];
        // one attachment in several slots (a rangefinder, a laser) is listed once
        let mut seen: HashSet<(bool, String)> = HashSet::new();
        let slot_of = |wd: &Value, s: &str| obj(obj(wd.get("attachments")).get(s)).clone();
        let moved = |n: &str, p: &Value, q: &Value| -> Vec<&'static str> {
            SLOTS.iter().copied().filter(|s| slot_of(p, s).contains_key(n) && !slot_of(q, s).contains_key(n)).collect()
        };
        for slot in SLOTS {
            let (x, y) = (slot_of(&aw, slot), slot_of(&bw, slot));
            let mut plus: Vec<String> = y.keys().filter(|n| !x.contains_key(*n)).cloned().collect();
            let mut minus: Vec<String> = x.keys().filter(|n| !y.contains_key(*n)).cloned().collect();
            // one swapped for another: the new one goes in only this slot and the old one leaves only it
            // (a rangefinder added in Underbarrel and Other isn't a swap for the stock taken out of Other)
            if plus.len() == 1 && minus.len() == 1 && slot != "Ammo" && moved(&plus[0], &bw, &aw) == [slot] && moved(&minus[0], &aw, &bw) == [slot] {
                say(&mut head, format!("Replaced {} with {}!", Diff::att_name(&self.a, w, &minus[0]), Diff::att_name(&self.b, w, &plus[0])), String::new());
                plus.clear();
                minus.clear();
            }
            for n in &plus {
                if !seen.insert((true, n.clone())) {
                    continue;
                }
                if !self.a.raw_attachments.contains_key(n) && self.own(n) {
                    blocks.extend(self.new_attachment(w, slot, n));
                } else {
                    // every slot it goes in now, and whether only super testers get it
                    let slots: Vec<String> = SLOTS.iter().filter(|s| slot_of(&bw, s).contains_key(n) && !slot_of(&aw, s).contains_key(n)).map(|s| s.to_string()).collect();
                    let sup = slots.iter().any(|s| self.b.is_test_attachment(w, s, n));
                    let name = Diff::att_name(&self.b, w, n);
                    match added.iter_mut().find(|x| x.0 == name) {
                        Some(x) => x.1 = (slots, sup),
                        None => added.push((name, (slots, sup))),
                    }
                }
            }
            removed.extend(minus.iter().map(|n| Diff::att_name(&self.a, w, n)));
            for n in y.keys() {
                if !x.contains_key(n) || !seen.insert((false, n.clone())) {
                    continue;
                }
                let (g0, g1) = (self.a.raw_attachments.get(n).cloned().unwrap_or(json!({})), self.b.raw_attachments.get(n).cloned().unwrap_or(json!({})));
                let (e0, e1) = (&x[n], &y[n]);
                let name = Diff::att_name(&self.b, w, n);
                let (k0, k1) = (self.a.kill_req(w, slot, n), self.b.kill_req(w, slot, n));
                let default = self.kills(n).is_some_and(|(p, q)| py_eq(&p, &json!(k0)) && py_eq(&q, &json!(k1)));
                if k0 != k1 && !default {
                    match kills.iter_mut().find(|x| x.0 == (k0, k1)) {
                        Some(x) => x.1.push(name.clone()),
                        None => kills.push(((k0, k1), vec![name.clone()])),
                    }
                }
                let own = self.own(n);
                let mut body = vec![];
                if !same(e0.get("mods"), e1.get("mods")) || (own && !same(g0.get("mods"), g1.get("mods"))) {
                    body = self.attachment(w, slot, n).0;
                }
                if !body.is_empty() {
                    blocks.push(l("", tags(&format!("{CONV} {}", name.to_uppercase()), false, self.b.is_test_attachment(w, slot, n))));
                    blocks.extend(body);
                } else if !py_eq(e0, e1) || (own && !py_eq(&g0, &g1)) {
                    mounts.push(name);
                }
            }
        }
        let uniq = |v: Vec<String>| {
            let mut u: Vec<String> = vec![];
            for x in v {
                if !u.contains(&x) {
                    u.push(x);
                }
            }
            u
        };
        let (removed, mounts) = (uniq(removed), uniq(mounts));
        for (n, (slots, sup)) in added {
            changes.push(ch("added", 1, format!("Added {n} attachment!"), slots.join(", ") + if sup { "; supertester only" } else { "" }));
        }
        if removed.len() > 6 {
            changes.push(ch("removed", -1, format!("Removed {} attachments: {}", removed.len(), removed.join(", ")), String::new()));
        } else {
            changes.extend(removed.iter().map(|n| ch("removed", -1, format!("Removed \"{n}\""), String::new())));
        }
        for ((k0, k1), names) in kills {
            changes.push(ch("kills", if k1 < k0 { 1 } else { -1 }, format!("{} kill requirement of {}!", verb(k1 > k0, false), names.join(", ")), format!("{k0} -> {k1}")));
        }
        // which attachments can't go together
        let conf = |d: &Value| -> Vec<(String, String)> {
            let mut v: Vec<(String, String)> = d["data"]
                .get("attachmentConflict")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| p.as_array().filter(|p| p.len() == 2).map(|p| (py_str(&p[0]), py_str(&p[1]))))
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let (ca_, cb_) = (conf(&aw), conf(&bw));
        for p in cb_.iter().filter(|p| !ca_.contains(p)) {
            say(&mut head, format!("{} and {} can no longer be used together!", Diff::att_name(&self.b, w, &p.0), Diff::att_name(&self.b, w, &p.1)), String::new());
        }
        for p in ca_.iter().filter(|p| !cb_.contains(p)) {
            say(&mut head, format!("{} and {} can now be used together!", Diff::att_name(&self.a, w, &p.0), Diff::att_name(&self.a, w, &p.1)), String::new());
        }
        let vis = visual_keys(&ca.stats, &cb.stats);
        if !vis.is_empty() {
            looks.push(format!("Updated model / looks! [{}]", vis.join(", ")));
        }
        if !other.is_empty() {
            looks.push(format!("Updated animations! [{}]", other.join(", ")));
        }
        if !mounts.is_empty() {
            let names = uniq(mounts);
            looks.push(if names.len() > 8 {
                format!("Adjusted how {} attachments look or mount!", names.len())
            } else {
                format!("Adjusted how attachments look or mount! [{}]", names.join(", "))
            });
        }
        let mut out = head;
        out.extend(looks.into_iter().map(|t| l("visual", line(SAME, &t, "", 0))));
        out.extend(render(changes, 0));
        out.extend(recoil_lines(&ca, &cb, 1));
        out.extend(blocks);
        out
    }

    fn new_gun(&mut self, w: &str) -> Vec<Value> {
        let d = self.b.raw_weapons[w].clone();
        let s = comp(&mut self.b, w, None).stats.clone();
        let an = obj(d.get("anims"));
        let mut out = vec![l("", format!("{STAR} New gun!"))];
        if truthy(d["data"].get("description")) {
            out.push(l("", line(SAME, &one_line(d["data"].get("description")), "", 0)));
        }
        let rank = self.b.unlock_rank_raw(w);
        if !rank.is_null() {
            out.push(l("", line(SAME, &format!("Unlocks at rank {}!", py_str(&rank)), "", 0)));
        }
        let or1 = |k: &str| if truthy(s.get(k)) { fv(s.get(k)) } else { 1.0 };
        let mut reload: Vec<String> = vec![];
        for n in ["tacticalreload", "reload"] {
            if an.contains_key(n) {
                let t = sec(anim_seconds(an.get(n)).unwrap_or(0.0));
                if !reload.contains(&t) {
                    reload.push(t);
                }
            }
        }
        let mut rows: Vec<(String, String)> = vec![
            ("Damage".into(), profile(&points(s.get("damageGraph")))),
            ("Multipliers".into(), format!("head {}, torso {}, limb {}", mult(or1("multhead")), mult(or1("multtorso")), mult(or1("multlimb")))),
            ("Fire modes".into(), modes_text(Some(&modes_or_auto(&s)))),
            ("Fire rate".into(), as_list(s.get("firerate")).iter().map(|v| num(Some(v))).collect::<Vec<_>>().join(" / ") + " RPM"),
            ("Ammo".into(), format!("{}, {} + {}", py_str(s.get("ammotype").unwrap_or(&Value::Null)), num(s.get("magsize")), num(s.get("sparerounds")))),
            ("Reload time".into(), reload.join("/")),
        ];
        for k in [
            "pelletcount", "spread", "centerspread", "penetrationdepth", "suppression", "bulletspeed", "walkspeed", "aimspeed",
            "unaimspeed", "equipspeed", "unequipspeed", "sprintspeed", "unsprintspeed",
        ] {
            // `not in (None, False)`: 0 is False too
            if let Some(v) = s.get(k).filter(|v| !v.is_null() && !py_eq(v, &Value::Bool(false))) {
                let label = stat_def(k).map(|x| x.1).unwrap_or(k);
                let mut c = label.chars();
                let cap = c.next().map(|x| x.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()).unwrap_or_default();
                rows.push((cap, num(Some(v))));
            }
        }
        for (k, v) in rows {
            if !v.is_empty() {
                let t = format!("{SAME} {k}:");
                let tabs = (((32.0 - width(&t) as f64) / 8.0).ceil() as i64).max(1) as usize;
                out.push(l("", format!("{t}{}{v}", "\t".repeat(tabs))));
            }
        }
        let mut seen = HashSet::new();
        for slot in SLOTS {
            let es = obj(obj(d.get("attachments")).get(slot)).clone();
            let mut tuned: Vec<(String, Vec<Value>, Vec<String>)> = vec![];
            for (n, e) in &es {
                if !seen.insert(n.clone()) {
                    continue;
                }
                if !self.a.raw_attachments.contains_key(n) && self.own(n) {
                    out.extend(self.new_attachment(w, slot, n));
                } else if e.is_object() && truthy(e.get("mods")) {
                    let body = self.tuned_attachment(w, slot, n);
                    if !body.is_empty() {
                        let key = Value::Array(body.clone()).to_string();
                        match tuned.iter_mut().find(|x| x.0 == key) {
                            Some(x) => x.2.push(n.clone()),
                            None => tuned.push((key, body, vec![n.clone()])),
                        }
                    }
                }
            }
            // many doing the same (every optic takes the MK18 MJOLNIR's hip spread away): one block
            for (_, body, ns) in tuned {
                if ns.len() > 3 {
                    let what = if slot == "Optics" { "optic".to_string() } else { format!("{} attachment", lower(slot)) };
                    let head = if ns.len() == es.len() { format!("ANY {what}") } else { format!("{} {what}s", ns.len()) };
                    out.push(l("", format!("{CONV} {}", head.to_uppercase())));
                    out.extend(body);
                } else {
                    for n in &ns {
                        out.push(l("", tags(&format!("{CONV} {}", Diff::att_name(&self.b, w, n).to_uppercase()), false, self.b.is_test_attachment(w, slot, n))));
                        out.extend(body.clone());
                    }
                }
            }
        }
        out
    }

    /// A shared attachment the new gun sets up for itself (a drum for its extended magazine):
    /// what that does on it.
    fn tuned_attachment(&mut self, w: &str, slot: &str, n: &str) -> Vec<Value> {
        // only the stats the gun's own settings for it touch (not how sights look, nor what the
        // attachment does on every gun)
        let mods = obj(self.b.raw_weapons[w]["attachments"][slot][n].get("mods")).clone();
        let mut keys: HashSet<String> = HashSet::new();
        for ms in mods.values() {
            for m in ms.as_array().into_iter().flatten() {
                if let Some(p) = m.get("indexPath").filter(|p| jtruthy(p)) {
                    keys.insert(py_str(&p[0]));
                }
            }
        }
        // another firing animation counts only by the fire rate it sets (the SSG-410's Chainsaw
        // Grip bolts with "aim", as long as its own: nothing to say)
        let mut want: HashSet<String> =
            keys.iter().filter(|k| stat_def(k).is_some_and(|s| s.4 != SIGHT) && *k != "onfireanim").cloned().collect();
        if keys.contains("altreload") || keys.contains("altreloadlong") {
            want.insert("tacticalreload".into());
        }
        if keys.contains("onfireanim") {
            want.insert("firerate".into());
        }
        if keys.contains("damageGraph") || keys.contains("ranges") {
            want.insert("damage".into());
            want.insert("ranges".into());
        }
        let (c0, c1) = (comp(&mut self.b, w, None), comp(&mut self.b, w, Some((slot, n))));
        let mut chs: Vec<Change> = cfg_changes(&c0, &c1, true).into_iter().filter(|c| want.contains(&c.key)).collect();
        let mut raw = vec![];
        if keys.contains("recoil") && !py_eq(&recoil_of(&c0), &recoil_of(&c1)) {
            chs.extend(recoil_changes(&c0, &c1, true));
            raw = recoil_lines(&c0, &c1, 2);
        }
        if chs.is_empty() {
            return vec![];
        }
        let mut out = render(chs, 1);
        out.extend(raw);
        out
    }

    // ------------------------------------------------------------------ everything
    fn touched(&self, w: &str) -> bool {
        let (aw, bw) = (&self.a.raw_weapons[w], &self.b.raw_weapons[w]);
        if !py_eq(aw, bw) || !py_eq(&self.a.unlock_rank_raw(w), &self.b.unlock_rank_raw(w)) {
            return true;
        }
        for (slot, es) in obj(bw.get("attachments")) {
            let names: Vec<String> = match es {
                Value::Object(m) => m.keys().cloned().collect(),
                Value::Array(x) => x.iter().map(py_str).collect(),
                _ => vec![],
            };
            for n in names {
                if self.own(&n) && !same(self.a.raw_attachments.get(&n), self.b.raw_attachments.get(&n)) {
                    return true;
                }
                if obj(obj(aw.get("attachments")).get(slot)).contains_key(&n) {
                    let (k0, k1) = (self.a.kill_req(w, slot, &n), self.b.kill_req(w, slot, &n));
                    let default = self.kills(&n).is_some_and(|(p, q)| py_eq(&p, &json!(k0)) && py_eq(&q, &json!(k1)));
                    if !default && !(k0 == k1) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn run(mut self) -> Value {
        let mut ws: Vec<String> = self.a.raw_weapons.keys().chain(self.b.raw_weapons.keys()).cloned().collect();
        ws.sort();
        ws.dedup();
        // which guns changed: only they need the mixed data (h, h2)
        let todo: Vec<String> = ws.iter().filter(|w| self.a.raw_weapons.contains_key(*w) && self.b.raw_weapons.contains_key(*w) && self.touched(w)).cloned().collect();
        let mut weapons = Map::new();
        for w in &todo {
            let mut d = self.b.raw_weapons[w].clone();
            d["attachments"] = self.a.raw_weapons[w]["attachments"].clone();
            weapons.insert(w.clone(), d);
        }
        let mixed = |atts: &Map<String, Value>| {
            GameData::from_json(json!({"weapons": weapons.clone(), "attachments": atts.clone(), "unlock": {}}), None).expect("game data")
        };
        self.h = Some(mixed(&self.a.raw_attachments));
        self.h2 = Some(mixed(&self.b.raw_attachments));
        let mut by_class: Vec<(String, Vec<((bool, bool, f64, String), String, Vec<Value>)>)> = vec![];
        for w in &ws {
            let in_a = self.a.raw_weapons.contains_key(w);
            let in_b = self.b.raw_weapons.contains_key(w);
            let gd = if in_b { &self.b } else { &self.a };
            let mut name = Diff::gun_name(gd, w).to_uppercase();
            let sup = in_b && self.b.is_test_weapon(w);
            let ls = if !in_a {
                name = tags(&name, true, sup);
                self.new_gun(w)
            } else if !in_b {
                vec![l("", line(DOWN, "Removed from the game!", "", 0))]
            } else if todo.contains(w) {
                self.gun(w)
            } else {
                vec![]
            };
            if !ls.is_empty() && in_a {
                name = tags(&name, false, sup);
            }
            if !ls.is_empty() {
                let gd = if in_b { &self.b } else { &self.a };
                let cls = py_str(&gd.raw_weapons[w]["class"]);
                let entry = (gd.rank_key(w), name, ls);
                match by_class.iter_mut().find(|x| x.0 == cls) {
                    Some(x) => x.1.push(entry),
                    None => by_class.push((cls, vec![entry])),
                }
            }
        }
        let order: Vec<&str> = SECTION_ORDER.iter().copied().chain(CLASS_ORDER.iter().copied().filter(|c| !SECTION_ORDER.contains(c))).collect();
        by_class.sort_by(|x, y| {
            let i = |c: &str| order.iter().position(|o| *o == c).unwrap_or(order.len());
            (i(&x.0), &x.0).cmp(&(i(&y.0), &y.0))
        });
        let mut sections = vec![];
        for (c, mut entries) in by_class {
            entries.sort_by(|x, y| {
                let (p, q) = (&x.0, &y.0);
                p.0.cmp(&q.0).then(p.1.cmp(&q.1)).then(p.2.partial_cmp(&q.2).unwrap_or(std::cmp::Ordering::Equal)).then(p.3.cmp(&q.3))
            });
            sections.push(json!({"title": section_name(&c), "entries": entries.into_iter().map(|(_, n, ls)| json!({"name": n, "lines": ls})).collect::<Vec<_>>()}));
        }
        let mut names: Vec<String> = self.a.raw_attachments.keys().chain(self.b.raw_attachments.keys()).cloned().collect();
        names.sort();
        names.dedup();
        let mut atts: Vec<Value> = names.iter().filter_map(|n| self.shared_attachment(n)).collect();
        if !atts.is_empty() {
            atts.sort_by(|x, y| x["name"].as_str().cmp(&y["name"].as_str()));
            sections.push(json!({"title": "ATTACHMENTS", "entries": atts}));
        }
        let date = |gd: &GameData| gd.meta.get("exportedAt").cloned().unwrap_or(Value::Null);
        json!({"sections": sections, "misc": self.misc, "old": {"date": date(&self.a)}, "new": {"date": date(&self.b)}})
    }

    fn shared_attachment(&self, n: &str) -> Option<Value> {
        let (x, y) = (self.a.raw_attachments.get(n), self.b.raw_attachments.get(n));
        let us = self.users.get(n).cloned().unwrap_or_default();
        let (k0, k1) = (self.a.att_kills_raw(n), self.b.att_kills_raw(n));
        let moved = x.is_some_and(|v| !v.is_null()) && y.is_some_and(|v| !v.is_null()) && !k0.is_null() && !k1.is_null() && !py_eq(&k0, &k1);
        // one gun's own attachment is listed with the gun
        if (same(x, y) && !moved) || us.is_empty() || self.own(n) {
            return None;
        }
        let names: Vec<String> = us.iter().map(|w| Diff::gun_name(if self.b.raw_weapons.contains_key(w) { &self.b } else { &self.a }, w)).collect();
        let yx = if truthy(y) { y } else { x };
        let disp = yx.and_then(|v| v.get("displayname")).filter(|v| jtruthy(v)).map(py_str).unwrap_or_else(|| n.to_string());
        let title = disp.to_uppercase() + &if names.len() <= 4 { format!(" ({})", names.join(" / ")) } else { String::new() };
        let Some(y) = y.filter(|v| !v.is_null()) else {
            return Some(json!({"name": title, "lines": [l("", line(DOWN, "Removed from the game!", "", 0))]}));
        };
        let mut ls = vec![];
        let f1 = obj(y.get("fields"));
        let sup = truthy(f1.get("supertest")) || truthy(f1.get("admin"));
        let empty = json!({});
        let x = match x.filter(|v| !v.is_null()) {
            None => {
                ls.push(l("", line(UP, "Added!", "", 0)));
                &empty
            }
            Some(x) => {
                let dn = |v: &Value| v.get("displayname").filter(|v| jtruthy(v)).map(py_str).unwrap_or_else(|| n.to_string());
                if dn(x) != dn(y) {
                    ls.push(l("", line(SAME, &format!("Formerly named \"{}\"", dn(x)), "", 0)));
                }
                if !same(x.get("category"), y.get("category")) {
                    ls.push(l("", line(SAME, "Changed category!", &format!("{} -> {}", num(x.get("category")), num(y.get("category"))), 0)));
                }
                if !same(x.get("info"), y.get("info")) {
                    ls.push(l("visual", line(SAME, "Updated description!", "", 0)));
                }
                if !same(x.get("fields"), y.get("fields")) {
                    ls.push(l("visual", line(SAME, "Adjusted model / mounting!", "", 0)));
                }
                x
            }
        };
        if moved {
            let (p, q) = (fv(Some(&k0)), fv(Some(&k1)));
            ls.push(l("", line(if q < p { UP } else { DOWN }, &format!("{} kill requirement!", verb(q > p, false)), &format!("{} -> {}", py_str(&k0), py_str(&k1)), 0)));
        }
        ls.extend(shared_lines(x, y));
        let raw: Vec<Value> = ls.iter().filter(|v| v[0] == "recoil").cloned().collect();
        let mut ls: Vec<Value> = ls.into_iter().filter(|v| v[0] != "recoil").collect();
        let mark = |v: &Value| {
            let first: String = v[1].as_str().unwrap_or("").chars().take(1).collect();
            [SAME, UP, DOWN].iter().position(|m| *m == first).unwrap_or(3)
        };
        ls.sort_by_key(mark);
        if ls.is_empty() {
            return None;
        }
        let added = x.as_object().is_some_and(Map::is_empty);
        ls.extend(raw);
        Some(json!({"name": tags(&title, added, sup), "lines": ls}))
    }
}

/// The changelog between two versions of the game's data (no gun models needed).
pub fn changelog(old: GameData, new: GameData) -> Value {
    Diff::new(old, new).run()
}
