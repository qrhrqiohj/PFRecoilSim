//! The Gun stats and Recoil tabs: what every stat is (statdefs.py), checking and putting in edited
//! stats (stat_edit.py) and edited recoil (recoil_edit.py), with Python's rules for comparing
//! values (`1 == 1.0`, `True == 1`) and its error messages, so the page can't tell the engines apart.

use serde_json::{Map, Value, json};

use crate::gamedata::GameData;

// ------------------------------------------------------------------------------- Python's values
pub fn is_bool(v: &Value) -> bool {
    matches!(v, Value::Bool(_))
}

/// A number that isn't a bool (`isinstance(v, (int, float)) and not isinstance(v, bool)`).
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// An integer as Python reads it from JSON (`1`, not `1.0`).
pub fn is_int(v: &Value) -> bool {
    matches!(v, Value::Number(n) if n.is_i64() || n.is_u64())
}

/// Python's `a == b` on JSON values: bools are the integers 0 and 1, ints equal floats.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    let as_num = |v: &Value| match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w))),
        _ => match (as_num(a), as_num(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// Python's `"%.{prec}g" % x` / `f"{x:g}"`.
pub fn py_g(x: f64, prec: usize) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let p = prec.max(1);
    // the exponent after rounding to p significant digits
    let e = format!("{:.*e}", p - 1, x);
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if exp < -4 || exp >= p as i32 {
        let mut m = mant.to_string();
        if m.contains('.') {
            m = m.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, x);
        if s.contains('.') {
            s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        s
    }
}

/// Python's `float(v)` for the recoil tables (strings that read as numbers too), else `default`.
fn py_float(v: Option<&Value>, default: f64) -> f64 {
    let f = match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::String(s)) => {
            let t = s.trim().replace('_', "");
            match t.to_ascii_lowercase().as_str() {
                "inf" | "+inf" | "infinity" | "+infinity" => Some(f64::INFINITY),
                "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
                "nan" | "+nan" | "-nan" => Some(f64::NAN),
                _ => t.parse::<f64>().ok(),
            }
        }
        _ => None,
    };
    match f {
        Some(x) if x.is_finite() => x,
        _ => default,
    }
}

// ------------------------------------------------------------------------------- statdefs
pub const DAMAGE: &str = "Damage";
pub const FIRING: &str = "Firing";
pub const AMMO: &str = "Magazine & bullets";
pub const ACC: &str = "Spread & hip fire";
pub const HANDLING: &str = "Handling";
pub const MOVE: &str = "Movement";
pub const SWAY: &str = "Sway & stability";
pub const SIGHT: &str = "Sight & zoom";
pub const RELOAD: &str = "Reload & animation";
pub const OTHER: &str = "Everything else";
pub const GROUPS: [&str; 10] = [DAMAGE, FIRING, AMMO, ACC, HANDLING, MOVE, SWAY, SIGHT, RELOAD, OTHER];

/// key, label, kind, direction (1 more is better, -1 less, 0 neither), group: statdefs.STATS in order
pub const STATS: &[(&str, &str, &str, i8, &str)] = &[
    ("damageGraph", "damage profile", "graph", 1, DAMAGE),
    ("multhead", "head multi", "mult", 1, DAMAGE),
    ("multtorso", "torso multi", "mult", 1, DAMAGE),
    ("multlimb", "limb multi", "mult", 1, DAMAGE),
    ("pelletcount", "pellet count", "num", 1, DAMAGE),
    ("penetrationdepth", "penetration", "num", 1, DAMAGE),
    ("suppression", "suppression", "num", 1, DAMAGE),
    ("firerate", "fire rate", "rates", 1, FIRING),
    ("firemodes", "fire modes", "modes", 0, FIRING),
    ("variablefirerate", "separate fire rate per mode", "bool", 0, FIRING),
    ("aimedfirerate", "aimed fire rate", "rpm", 1, FIRING),
    ("burstfirerate", "burst fire rate", "rpm", 1, FIRING),
    ("firecap", "fire rate cap", "rpm", 1, FIRING),
    ("forcecap", "forced fire rate cap", "bool", 0, FIRING),
    ("burstlock", "burst lock", "bool", 0, FIRING),
    ("burstcam", "burst cam", "bool", 0, FIRING),
    ("autoburst", "auto burst length", "num", 0, FIRING),
    ("heatfireratekick", "fire rate ramp per shot", "num", 0, FIRING),
    ("heatfireratemin", "minimum fire rate", "rpm", 1, FIRING),
    ("heatfireratecap", "maximum ramped fire rate", "rpm", 1, FIRING),
    ("heatfireratespeed", "fire rate ramp speed", "num", 0, FIRING),
    ("heatfireratedamping", "fire rate ramp damping", "num", 0, FIRING),
    ("heatfirerateignorelist", "modes without fire rate ramp", "list", 0, FIRING),
    ("firedelay", "fire delay", "sec", -1, FIRING),
    ("doubleactiondelay", "double action delay", "sec", -1, FIRING),
    ("recoildelay", "recoil delay", "sec", 0, FIRING),
    ("firemodestability", "stability per fire mode", "list", 1, FIRING),
    ("loosefiring", "loose firing", "bool", 0, FIRING),
    ("doublebarrel", "double barrel", "bool", 0, FIRING),
    ("requirechamber", "cycles between shots", "bool", 0, FIRING),
    ("straightpull", "straight pull", "bool", 1, FIRING),
    ("ammotype", "ammo type", "text", 0, AMMO),
    ("magsize", "magazine size", "num", 1, AMMO),
    ("sparerounds", "ammo reserve", "num", 1, AMMO),
    ("chamber", "chambered rounds", "list", 0, AMMO),
    ("bulletspeed", "muzzle velocity", "num", 1, AMMO),
    ("bulletaccel", "bullet acceleration", "num", 0, AMMO),
    ("minexitvelocity", "minimum exit velocity", "num", 0, AMMO),
    ("hideflash", "hidden muzzle flash", "bool", 1, AMMO),
    ("pingsize0", "minimum radar ping size", "num", -1, AMMO),
    ("pingsize1", "maximum radar ping size", "num", -1, AMMO),
    ("spread", "spread", "num", -1, ACC),
    ("centerspread", "center spread", "num", -1, ACC),
    ("choke", "choke", "bool", 0, ACC),
    ("xbias", "horizontal spread shape", "num", 0, ACC),
    ("ybias", "vertical spread shape", "num", 0, ACC),
    ("hipfirespread", "hipfire spread", "num", -1, ACC),
    ("hipfirespreadrecover", "hipfire spread recovery", "num", 1, ACC),
    ("hipfirestability", "hipfire stability", "num", 1, ACC),
    ("crosssize", "crosshair size", "num", -1, ACC),
    ("crossexpansion", "crosshair expansion", "num", -1, ACC),
    ("crossspeed", "crosshair speed", "num", 1, ACC),
    ("crossdamper", "crosshair damping", "num", 0, ACC),
    ("aimspeed", "aiming speed", "num", 1, HANDLING),
    ("unaimspeed", "unaiming speed", "num", 1, HANDLING),
    ("equipspeed", "equip speed", "num", 1, HANDLING),
    ("unequipspeed", "unequip speed", "num", 1, HANDLING),
    ("equiptime", "equip time", "sec", -1, HANDLING),
    ("unequiptime", "unequip time", "sec", -1, HANDLING),
    ("equipdamping", "equip damping", "num", 0, HANDLING),
    ("unequipdamping", "unequip damping", "num", 0, HANDLING),
    ("sprintspeed", "sprint transition speed", "num", 1, HANDLING),
    ("unsprintspeed", "unsprint transition speed", "num", 1, HANDLING),
    ("sprintdamping", "sprint damping", "num", 0, HANDLING),
    ("unsprintdamping", "unsprint damping", "num", 0, HANDLING),
    ("magnifyspeed", "zoom in speed", "num", 1, HANDLING),
    ("unmagnifyspeed", "zoom out speed", "num", 1, HANDLING),
    ("pullout", "pull-out animation", "bool", 0, HANDLING),
    ("singlepullout", "single pull-out", "bool", 0, HANDLING),
    ("zoompullout", "zooms out while cycling", "bool", 0, HANDLING),
    ("walkspeed", "walkspeed", "num", 1, MOVE),
    ("aimwalkspeedmult", "aiming walkspeed multi", "mult", 1, MOVE),
    ("altaimwalkspeedmult", "alternate aiming walkspeed multi", "mult", 1, MOVE),
    ("idleswayamphipmult", "idle sway (hip)", "mult", -1, SWAY),
    ("idleswayampaimmult", "idle sway (aimed)", "mult", -1, SWAY),
    ("idleswaycyclespeed", "idle sway speed", "num", -1, SWAY),
    ("walkswayamphipmult", "walking sway (hip)", "mult", -1, SWAY),
    ("walkswayampaimmult", "walking sway (aimed)", "mult", -1, SWAY),
    ("walkswayrothipmult", "walking sway rotation (hip)", "mult", -1, SWAY),
    ("walkswayrotaimmult", "walking sway rotation (aimed)", "mult", -1, SWAY),
    ("swayamp", "scope sway", "num", -1, SWAY),
    ("swayspeed", "scope sway speed", "num", -1, SWAY),
    ("steadyspeed", "steady speed", "num", 0, SWAY),
    ("breathspeed", "breath use", "num", -1, SWAY),
    ("recoverspeed", "breath recovery", "num", 1, SWAY),
    ("standswayampmult", "standing scope sway", "mult", -1, SWAY),
    ("standswayspeedmult", "standing scope sway speed", "mult", -1, SWAY),
    ("standsteadyspeed", "standing steady speed", "num", 0, SWAY),
    ("hasnoscopebonus", "no-scope bonus", "bool", 1, SWAY),
    ("aimkickmult", "aimed kick multi", "mult", 0, SWAY),
    ("aimswingmod", "aimed swing multi", "mult", 0, SWAY),
    ("zoom", "zoom", "mult", 0, SIGHT),
    ("prezoom", "zoom before the scope", "mult", 0, SIGHT),
    ("altzoom", "alternate sight zoom", "mult", 0, SIGHT),
    ("blackscope", "black scope", "bool", 0, SIGHT),
    ("scopesize", "scope size", "num", 0, SIGHT),
    ("aimzdist", "sight distance", "num", 0, SIGHT),
    ("centermark", "center mark", "bool", 0, SIGHT),
    ("altcentermark", "alternate center mark", "bool", 0, SIGHT),
    ("restrictedads", "restricted aiming", "bool", -1, SIGHT),
    ("bolttime", "bolt time", "sec", 0, RELOAD),
    ("boltlock", "bolt locks open", "bool", 0, RELOAD),
    ("magfeed", "magazine fed", "bool", 0, RELOAD),
    ("uniquereload", "unique reload", "bool", 0, RELOAD),
    ("forcereload", "forced reload", "bool", 0, RELOAD),
    ("forceonfire", "forced firing animation", "bool", 0, RELOAD),
    ("onfirearmstay", "arms stay while firing", "bool", 0, RELOAD),
    ("onfireanim", "firing animation", "text", 0, RELOAD),
    ("altreload", "alternate reload", "text", 0, RELOAD),
    ("altreloadlong", "alternate long reload", "text", 0, RELOAD),
    ("caselessammo", "caseless ammo", "bool", 0, RELOAD),
    ("chambered", "starts chambered", "bool", 0, RELOAD),
];

pub fn stat_def(key: &str) -> Option<&'static (&'static str, &'static str, &'static str, i8, &'static str)> {
    STATS.iter().find(|s| s.0 == key)
}

/// not shown as stats: the Recoil tab's table, names, what the changelog words on its own
pub const NOT_STATS: [&str; 5] = ["recoil", "name", "displayname", "description", "attachmentConflict"];
/// animations whose length is a stat of its own
pub const ANIMS: [(&str, &str); 8] = [
    ("tacticalreload", "tactical reload time"),
    ("reload", "empty reload time"),
    ("onfire", "cycling time"),
    ("initstage", "reload start time"),
    ("reloadstage", "reload time per round"),
    ("endstage", "reload end time"),
    ("pullbolt", "bolt pull time"),
    ("selector", "fire mode switch time"),
];

pub fn anim_label(n: &str) -> Option<&'static str> {
    ANIMS.iter().find(|a| a.0 == n).map(|a| a.1)
}

/// statdefs.anim_seconds: how long one of the game's animations takes.
pub fn anim_seconds(a: Option<&Value>) -> Option<f64> {
    let a = a?.as_object()?;
    if a.is_empty() {
        return None;
    }
    let ds = a.get("ds").and_then(Value::as_f64).unwrap_or(0.0);
    let ts = a.get("ts").filter(|v| crate::value::jtruthy(v)).and_then(Value::as_f64).unwrap_or(0.5);
    let rt = match a.get("rt") {
        None | Some(Value::Null) => 0.5,
        Some(v) => v.as_f64().unwrap_or(0.0),
    };
    Some(ds * ts + rt)
}

// ------------------------------------------------------------------------------- stat_edit
/// smallest and largest value the simulator can work with
const LIMITS: &[(&str, f64, f64)] = &[
    ("firerate", 1.0, 100000.0), ("burstfirerate", 1.0, 100000.0), ("aimedfirerate", 1.0, 100000.0), ("firecap", 1.0, 100000.0),
    ("heatfireratemin", 1.0, 100000.0), ("heatfireratecap", 1.0, 100000.0),
    ("magsize", 1.0, 1000.0), ("sparerounds", 0.0, 100000.0), ("pelletcount", 1.0, 100.0), ("bulletspeed", 1.0, 1000000.0),
    ("penetrationdepth", 0.0, 10000.0), ("autoburst", 0.0, 100.0), ("multhead", 0.0, 1000.0), ("multtorso", 0.0, 1000.0), ("multlimb", 0.0, 1000.0),
    ("spread", 0.0, 10.0), ("centerspread", 0.0, 10.0), ("hipfirespread", 0.0, 10.0), ("firedelay", 0.0, 60.0), ("recoildelay", 0.0, 60.0),
    ("doubleactiondelay", 0.0, 60.0), ("aimspeed", 0.01, 10000.0), ("zoom", 0.01, 1000.0), ("walkspeed", 0.0, 10000.0),
];
const WHOLE: [&str; 4] = ["magsize", "sparerounds", "pelletcount", "autoburst"];

pub fn limits(key: &str) -> Option<(f64, f64)> {
    LIMITS.iter().find(|l| l.0 == key).map(|l| (l.1, l.2))
}

fn number(key: &str, v: &Value) -> Result<Value, String> {
    let x = match num(v) {
        Some(x) if x.is_finite() => x,
        _ => return Err("it has to be a number".into()),
    };
    let (lo, hi) = limits(key).unwrap_or((-1e9, 1e9));
    if !(lo <= x && x <= hi) {
        return Err(format!("it has to be between {} and {}", py_g(lo, 6), py_g(hi, 6)));
    }
    if WHOLE.contains(&key) {
        return Ok(json!(x.round_ties_even() as i64));
    }
    Ok(v.clone())
}

/// Is a free-form value built the same way as the game's?
fn like(v: &Value, game: &Value) -> bool {
    match game {
        Value::Object(g) => {
            if let Some(k) = ["__cf", "__v3", "__c3", "__v2"].into_iter().find(|k| g.contains_key(*k)) {
                let Some(o) = v.as_object() else { return false };
                let glen = g[k].as_array().map_or(usize::MAX, Vec::len);
                return o.len() == 1
                    && o.contains_key(k)
                    && o[k].as_array().is_some_and(|a| a.len() == glen && a.iter().all(|x| num(x).is_some_and(f64::is_finite)));
            }
            v.is_object() || v.is_array()
        }
        Value::Array(_) => v.is_array() || *v == json!({"__empty": true}),
        Value::Bool(_) => v.is_boolean() || v.is_object(),
        Value::Number(_) => num(v).is_some_and(f64::is_finite),
        Value::String(_) => v.is_string(),
        Value::Null => v.is_null(),
    }
}

/// stat_edit.clean: a checked value for one stat (Err says what's wrong with it). Null is None.
pub fn clean(key: &str, v: &Value, game: &Value) -> Result<Value, String> {
    if !v.is_null() && py_eq(v, game) && is_bool(v) == is_bool(game) {
        return Ok(game.clone());
    }
    if let Some(_anim) = key.strip_prefix('@') {
        let x = number(key, v)?;
        let x = num(&x).unwrap_or(0.0);
        if !(0.05..=120.0).contains(&x) {
            return Err("it has to be between 0.05 and 120 seconds".into());
        }
        return Ok(json!(num(v).unwrap_or(x)));
    }
    if v.is_null() {
        if ["damageGraph", "firerate", "firemodes", "magsize", "bulletspeed"].contains(&key) {
            return Err("the gun can't do without it".into());
        }
        return Ok(Value::Null);
    }
    let kind = stat_def(key).map(|s| s.2);
    match kind {
        Some("graph") => {
            let mut pts: Vec<(f64, Value)> = vec![];
            for p in v.as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let Some(p) = p.as_object() else { return Err("every point needs a damage and a range".into()) };
                let d = number("d", p.get("damage").unwrap_or(&Value::Null))?;
                let r = number("r", p.get("distance").unwrap_or(&Value::Null))?;
                let (df, rf) = (num(&d).unwrap(), num(&r).unwrap());
                if df < 0.0 || rf < 0.0 || df > 100000.0 || rf > 100000.0 {
                    return Err("damage and range have to be between 0 and 100000".into());
                }
                pts.push((rf, json!({"damage": d, "distance": r})));
            }
            if !(1..=30).contains(&pts.len()) {
                return Err("it needs 1 to 30 points".into());
            }
            pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            Ok(Value::Array(pts.into_iter().map(|p| p.1).collect()))
        }
        Some("modes") => {
            let Some(a) = v.as_array().filter(|a| (1..=8).contains(&a.len())) else {
                return Err("it needs 1 to 8 fire modes".into());
            };
            for m in a {
                let ok = *m == Value::Bool(true)
                    || (is_int(m) && num(m).is_some_and(|x| (1.0..=100.0).contains(&x)))
                    || m.as_str().is_some_and(|s| { let n = s.chars().count(); n > 0 && n <= 20 });
                if !ok {
                    return Err("a mode is AUTO, SEMI, BURST n or the game's name for it".into());
                }
            }
            Ok(v.clone())
        }
        Some("rates") => {
            if let Some(a) = v.as_array() {
                if !(1..=8).contains(&a.len()) {
                    return Err("it needs 1 to 8 rates".into());
                }
                return a.iter().map(|x| number(key, x)).collect::<Result<Vec<_>, _>>().map(Value::Array);
            }
            number(key, v)
        }
        Some("bool") => {
            if is_bool(v) || (!game.is_null() && like(v, game)) {
                Ok(v.clone())
            } else {
                Err("it's on or off".into())
            }
        }
        Some("text") => match v.as_str() {
            Some(s) if s.chars().count() <= 120 => Ok(v.clone()),
            _ => Err("it has to be text".into()),
        },
        Some("list") => {
            let ok = |x: &Value| x.is_boolean() || x.is_string() || num(x).is_some_and(f64::is_finite);
            if (v.as_array().is_some_and(|a| a.len() <= 16 && a.iter().all(ok))) || ok(v) {
                Ok(v.clone())
            } else {
                Err("it has to be a list of values".into())
            }
        }
        Some(_) => {
            // num, mult, rpm, sec
            if (game.is_boolean() && v.is_boolean()) || (game.is_string() && v.is_string()) {
                return Ok(v.clone());
            }
            number(key, v)
        }
        None => {
            if game.is_null() || !like(v, game) {
                return Err("it has to look like the game's value".into());
            }
            Ok(v.clone())
        }
    }
}

/// stat_edit.game_value: the game's own value of a stat (an "@animation"'s length).
pub fn game_value(gd: &GameData, weapon: &str, key: &str) -> Value {
    let w = &gd.raw_weapons[weapon];
    match key.strip_prefix('@') {
        Some(a) => anim_seconds(w.get("anims").and_then(|x| x.get(a))).map_or(Value::Null, |x| json!(x)),
        None => w.get("data").and_then(|d| d.get(key)).cloned().unwrap_or(Value::Null),
    }
}

pub fn editable(gd: &GameData, weapon: &str, key: &str) -> bool {
    if NOT_STATS.contains(&key) {
        return false;
    }
    let w = &gd.raw_weapons[weapon];
    match key.strip_prefix('@') {
        Some(a) => w.get("anims").and_then(Value::as_object).is_some_and(|m| m.contains_key(a)),
        None => stat_def(key).is_some() || w.get("data").and_then(Value::as_object).is_some_and(|d| d.contains_key(key)),
    }
}

/// stat_edit.sanitize: the usable part of an edit, only what differs from the game.
pub fn sanitize_stats(gd: &GameData, weapon: &str, edit: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(e) = edit.as_object() else { return out };
    for (k, v) in e {
        if !editable(gd, weapon, k) {
            continue;
        }
        let game = game_value(gd, weapon, k);
        let Ok(v) = clean(k, v, &game) else { continue };
        if !py_eq(&v, &game) || is_bool(&v) != is_bool(&game) {
            out.insert(k.clone(), v);
        }
    }
    out
}

/// stat_edit.apply, on the exporter's JSON form: (data, animations) with the edit put in.
pub fn apply_stats(data: &mut Map<String, Value>, anims: &mut Map<String, Value>, edit: &Map<String, Value>) {
    for (k, v) in edit {
        if let Some(an) = k.strip_prefix('@') {
            let Some(mut a) = anims.get(an).and_then(Value::as_object).cloned() else { continue };
            let x = num(v).unwrap_or(0.0);
            let mut rt = match a.get("rt") {
                None | Some(Value::Null) => 0.5,
                Some(r) => r.as_f64().unwrap_or(0.0),
            };
            if x <= rt + 0.02 {
                rt = x / 2.0;
                a.insert("rt".into(), json!(rt));
            }
            if let Some(ds) = a.get("ds").filter(|d| crate::value::jtruthy(d)).and_then(Value::as_f64) {
                a.insert("ts".into(), json!((x - rt) / ds));
            }
            anims.insert(an.to_string(), Value::Object(a));
        } else if v.is_null() {
            data.shift_remove(k);
        } else {
            data.insert(k.clone(), v.clone());
        }
    }
}

// ------------------------------------------------------------------------------- recoil_edit
pub const RECOIL_GROUPS: [&str; 8] = [
    "hipTranslation", "aimTranslation", "hipRotation", "aimRotation",
    "hipCameraBody", "aimCameraBody", "hipCameraHead", "aimCameraHead",
];
const AXES: [&str; 3] = ["x", "y", "z"];
pub const MAX_LAYERS: usize = 16;

fn key_digits(k: &str) -> Option<i64> {
    let t = k.trim_start_matches('#');
    (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit())).then(|| t.parse().ok()).flatten()
}

/// recoil_edit.canonical: the compiled (plain) recoil table of a gun -> the editor's form.
pub fn canonical(plain: &Value) -> Value {
    let empty = Map::new();
    let plain = plain.as_object().unwrap_or(&empty);
    let mut out = Map::new();
    for g in RECOIL_GROUPS {
        let grp = plain.get(g).filter(|v| crate::value::jtruthy(v));
        let mut go = Map::new();
        for ax in AXES {
            let rows = grp.and_then(Value::as_object).and_then(|m| m.get(ax));
            let list: Vec<Value> = match rows {
                Some(Value::Object(m)) => {
                    // Lua-style {1: [...], 2: [...]} (integer keys in Python: sorted as numbers)
                    let mut ks: Vec<(i64, &String)> = m
                        .keys()
                        .filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()))
                        .map(|k| (k.parse().unwrap_or(0), k))
                        .collect();
                    ks.sort_by_key(|x| x.0);
                    ks.into_iter().map(|(_, k)| m[k].clone()).collect()
                }
                Some(Value::Array(a)) => a.clone(),
                _ => vec![],
            };
            let rows: Vec<Value> = list
                .iter()
                .filter_map(Value::as_array)
                .map(|r| json!((0..4).map(|i| if i < r.len() { py_float(Some(&r[i]), 0.0) } else { 0.0 }).collect::<Vec<_>>()))
                .collect();
            go.insert(ax.into(), Value::Array(rows));
        }
        out.insert(g.into(), Value::Object(go));
        let rec = plain.get(&format!("{g}Recovery")).filter(|v| crate::value::jtruthy(v));
        let mut ro = Map::new();
        for ax in AXES {
            let a = rec.and_then(Value::as_object).and_then(|m| m.get(ax));
            let (mut layers, mut delay) = (vec![], 0.0);
            match a {
                Some(Value::Object(m)) => {
                    let mut ks: Vec<(i64, &String)> = m.keys().filter_map(|k| key_digits(k).map(|n| (n, k))).collect();
                    ks.sort_by_key(|x| x.0);
                    for (_, k) in ks {
                        if let Some(r) = m[k].as_array().filter(|r| r.len() >= 2) {
                            layers.push(json!([py_float(Some(&r[0]), 0.0), py_float(Some(&r[1]), 0.0)]));
                        }
                    }
                    delay = py_float(m.get("delay"), 0.0);
                }
                Some(Value::Array(rows)) => {
                    for r in rows.iter().filter_map(Value::as_array).filter(|r| r.len() >= 2) {
                        layers.push(json!([py_float(Some(&r[0]), 0.0), py_float(Some(&r[1]), 0.0)]));
                    }
                }
                _ => {}
            }
            ro.insert(ax.into(), json!({"layers": layers, "delay": delay}));
        }
        out.insert(format!("{g}Recovery"), Value::Object(ro));
    }
    Value::Object(out)
}

/// recoil_edit.sanitize: a canonical table from the page, checked.
/// Python's type(v).__name__ for a JSON value.
pub fn py_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// recoil_edit.sanitize. Errors are ValueError messages, or start "AttributeError: " (Python
/// failed on a non-table: always a 500).
pub fn sanitize_recoil(canon: &Value) -> Result<Value, String> {
    let Some(canon) = canon.as_object() else { return Err("recoil must be a table".into()) };
    let empty = Value::Object(Map::new());
    let or_empty = |v: Option<&Value>| -> Value { v.filter(|v| crate::value::jtruthy(v)).cloned().unwrap_or_else(|| empty.clone()) };
    // Python calls .get() on these: anything but a table is an AttributeError (a 500, not a 400)
    let table = |v: Value| -> Result<Value, String> {
        if v.is_object() { Ok(v) } else { Err(format!("AttributeError: '{}' object has no attribute 'get'", py_type(&v))) }
    };
    let mut out = Map::new();
    for g in RECOIL_GROUPS {
        let grp = table(or_empty(canon.get(g)))?;
        let mut go = Map::new();
        for ax in AXES {
            let rows = grp.get(ax).filter(|v| crate::value::jtruthy(v)).cloned().unwrap_or(json!([]));
            let Some(rows) = rows.as_array() else { return Err(format!("{g}.{ax} must be a list of layers")) };
            let mut clean = vec![];
            for r in rows.iter().take(MAX_LAYERS) {
                let Some(r) = r.as_array().filter(|r| r.len() == 4) else {
                    return Err(format!("{g}.{ax}: every layer needs 4 values (damping, speed, mean, variance)"));
                };
                clean.push(json!(r.iter().map(|x| py_float(Some(x), 0.0)).collect::<Vec<_>>()));
            }
            go.insert(ax.into(), Value::Array(clean));
        }
        out.insert(g.into(), Value::Object(go));
        let rec = table(or_empty(canon.get(&format!("{g}Recovery"))))?;
        let mut ro = Map::new();
        for ax in AXES {
            let a = or_empty(rec.get(ax));
            let layers = if a.is_object() { a.get("layers").filter(|v| crate::value::jtruthy(v)).cloned().unwrap_or(json!([])) } else { json!([]) };
            let mut clean = vec![];
            for r in layers.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().take(MAX_LAYERS) {
                let Some(r) = r.as_array().filter(|r| r.len() == 2) else {
                    return Err(format!("{g}Recovery.{ax}: every recovery layer needs 2 values (damping, speed)"));
                };
                clean.push(json!(r.iter().map(|x| py_float(Some(x), 0.0)).collect::<Vec<_>>()));
            }
            let delay = if a.is_object() { py_float(a.get("delay"), 0.0) } else { 0.0 };
            ro.insert(ax.into(), json!({"layers": clean, "delay": delay}));
        }
        out.insert(format!("{g}Recovery"), Value::Object(ro));
    }
    Ok(Value::Object(out))
}

/// recoil_edit.to_raw: canonical -> the exporter's JSON form.
pub fn recoil_to_raw(canon: &Value) -> Value {
    let mut raw = Map::new();
    for g in RECOIL_GROUPS {
        let mut go = Map::new();
        for ax in AXES {
            let rows = canon[g][ax].as_array().cloned().unwrap_or_default();
            go.insert(ax.into(), if rows.is_empty() { json!({"__empty": true}) } else { Value::Array(rows) });
        }
        raw.insert(g.into(), Value::Object(go));
        let mut rec = Map::new();
        for ax in AXES {
            let a = &canon[format!("{g}Recovery")][ax];
            let mut d = Map::new();
            for (i, r) in a["layers"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                d.insert(format!("#{}", i + 1), r.clone());
            }
            d.insert("delay".into(), a["delay"].clone());
            rec.insert(ax.into(), Value::Object(d));
        }
        raw.insert(format!("{g}Recovery"), Value::Object(rec));
    }
    Value::Object(raw)
}

fn fmt4(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.to_string() }
}

/// recoil_edit.to_lua: the game's recoil export text.
pub fn recoil_to_lua(canon: &Value) -> String {
    let f = |v: &Value| fmt4(v.as_f64().unwrap_or(0.0));
    let rows_text = |rows: &Value| -> String {
        rows.as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|r| format!("{{{}}}", r.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().map(f).collect::<Vec<_>>().join(", ")))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = vec!["-- Argument order:\tDamping, Speed, Mean, Variance".to_string(), "gunData.recoil = {}".to_string()];
    for (i, g) in RECOIL_GROUPS.iter().enumerate() {
        let mut lines = vec![format!("gunData.recoil[\"{g}\"] = {{")];
        for ax in AXES {
            lines.push(format!("\t[\"{ax}\"] = {{{}}};", rows_text(&canon[*g][ax])));
        }
        lines.push("}".into());
        lines.push(format!("gunData.recoil[\"{g}Recovery\"] = {{"));
        for ax in AXES {
            let a = &canon[format!("{g}Recovery")][ax];
            let body = rows_text(&a["layers"]);
            lines.push(format!("\t[\"{ax}\"] = {{{body}{}delay = {}}};", if body.is_empty() { "" } else { "; " }, f(&a["delay"])));
        }
        lines.push("}".into());
        parts.push(format!("{}{}", if i > 0 { "\n" } else { "" }, lines.join("\n")));
    }
    parts.join("\n") + "\n"
}

// --- reading the recoil text without regular expressions, exactly as recoil_edit's do
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// `["name"]` (either quote, \w+ inside) at i -> (name, index after "]")
fn bracket_name(t: &[char], i: usize, only_axis: bool) -> Option<(String, usize)> {
    if t.get(i) != Some(&'[') {
        return None;
    }
    let mut j = skip_ws(t, i + 1);
    if !matches!(t.get(j), Some('"') | Some('\'')) {
        return None;
    }
    j += 1;
    let s = j;
    if only_axis {
        if !matches!(t.get(j), Some('x') | Some('y') | Some('z')) {
            return None;
        }
        j += 1;
    } else {
        while j < t.len() && is_word(t[j]) {
            j += 1;
        }
        if j == s {
            return None;
        }
    }
    let name: String = t[s..j].iter().collect();
    if !matches!(t.get(j), Some('"') | Some('\'')) {
        return None;
    }
    j = skip_ws(t, j + 1);
    if t.get(j) != Some(&']') {
        return None;
    }
    Some((name, j + 1))
}

/// `\s*=\s*\{` at i -> index after "{"
fn eq_brace(t: &[char], i: usize) -> Option<usize> {
    let j = skip_ws(t, i);
    if t.get(j) != Some(&'=') {
        return None;
    }
    let j = skip_ws(t, j + 1);
    (t.get(j) == Some(&'{')).then_some(j + 1)
}

fn block(t: &[char], start: usize) -> Result<(Vec<char>, usize), String> {
    let (mut depth, mut i) = (1, start);
    while i < t.len() && depth > 0 {
        if t[i] == '{' {
            depth += 1;
        } else if t[i] == '}' {
            depth -= 1;
        }
        i += 1;
    }
    if depth > 0 {
        return Err("unbalanced braces".into());
    }
    Ok((t[start..i - 1].to_vec(), i))
}

/// The number pattern `[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?` at i -> its end
fn num_at(t: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    if matches!(t.get(j), Some('-') | Some('+')) {
        j += 1;
    }
    let d0 = j;
    while j < t.len() && t[j].is_ascii_digit() {
        j += 1;
    }
    if j > d0 {
        if t.get(j) == Some(&'.') {
            j += 1;
            while j < t.len() && t[j].is_ascii_digit() {
                j += 1;
            }
        }
    } else if t.get(j) == Some(&'.') && t.get(j + 1).is_some_and(char::is_ascii_digit) {
        j += 1;
        while j < t.len() && t[j].is_ascii_digit() {
            j += 1;
        }
    } else {
        return None;
    }
    if matches!(t.get(j), Some('e') | Some('E')) {
        let mut k = j + 1;
        if matches!(t.get(k), Some('-') | Some('+')) {
            k += 1;
        }
        let e0 = k;
        while k < t.len() && t[k].is_ascii_digit() {
            k += 1;
        }
        if k > e0 {
            j = k;
        }
    }
    Some(j)
}

fn find_nums(t: &[char]) -> Vec<f64> {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        match num_at(t, i) {
            Some(j) => {
                let s: String = t[i..j].iter().collect();
                out.push(s.parse::<f64>().unwrap_or(0.0));
                i = j;
            }
            None => i += 1,
        }
    }
    out
}

/// recoil_edit.from_lua: read the game's recoil text.
pub fn recoil_from_lua(text: &str) -> Result<Value, String> {
    // comments out
    let mut clean = String::with_capacity(text.len());
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            clean.push('\n');
        }
        clean.push_str(match line.find("--") {
            Some(i) => &line[..i],
            None => line,
        });
    }
    let t: Vec<char> = clean.chars().collect();
    let pat: Vec<char> = "gunData".chars().collect();
    let mut found: Vec<(String, Vec<(String, (Vec<Value>, Option<f64>))>)> = vec![];
    let mut i = 0;
    while i < t.len() {
        let m = (|| {
            if !t[i..].starts_with(&pat) {
                return None;
            }
            let mut j = i + pat.len();
            if t.get(j) != Some(&'.') {
                return None;
            }
            j += 1;
            let r: Vec<char> = "recoil".chars().collect();
            if !t[j..].starts_with(&r) {
                return None;
            }
            j = skip_ws(&t, j + r.len());
            let (name, j) = bracket_name(&t, j, false)?;
            Some((name, eq_brace(&t, j)?))
        })();
        let Some((name, end)) = m else {
            i += 1;
            continue;
        };
        let (body, _) = block(&t, end)?;
        let mut axes: Vec<(String, (Vec<Value>, Option<f64>))> = vec![];
        let mut k = 0;
        while k < body.len() {
            let am = bracket_name(&body, k, true).and_then(|(ax, j)| eq_brace(&body, j).map(|e| (ax, e)));
            let Some((ax, e)) = am else {
                k += 1;
                continue;
            };
            let (ab, _) = block(&body, e)?;
            // every innermost {...}
            let mut layers = vec![];
            let mut p = 0;
            while p < ab.len() {
                if ab[p] == '{' {
                    let mut q = p + 1;
                    while q < ab.len() && ab[q] != '{' && ab[q] != '}' {
                        q += 1;
                    }
                    if q < ab.len() && ab[q] == '}' {
                        layers.push(json!(find_nums(&ab[p + 1..q])));
                        p = q + 1;
                        continue;
                    }
                }
                p += 1;
            }
            // delay\s*=\s*(number)
            let mut delay = None;
            let dw: Vec<char> = "delay".chars().collect();
            let mut p = 0;
            while p < ab.len() {
                if ab[p..].starts_with(&dw) {
                    let q = skip_ws(&ab, p + dw.len());
                    if ab.get(q) == Some(&'=') {
                        let q = skip_ws(&ab, q + 1);
                        if let Some(z) = num_at(&ab, q) {
                            delay = Some(ab[q..z].iter().collect::<String>().parse::<f64>().unwrap_or(0.0));
                            break;
                        }
                    }
                }
                p += 1;
            }
            match axes.iter_mut().find(|a| a.0 == ax) {
                Some(a) => a.1 = (layers, delay),
                None => axes.push((ax, (layers, delay))),
            }
            k = e;
        }
        match found.iter_mut().find(|f| f.0 == name) {
            Some(f) => f.1 = axes,
            None => found.push((name, axes)),
        }
        i = end;
    }
    if found.is_empty() {
        return Err("no gunData.recoil[\"...\"] tables found".into());
    }
    let get = |g: &str| found.iter().find(|f| f.0 == g).map(|f| &f.1);
    let mut canon = Map::new();
    for g in RECOIL_GROUPS {
        let Some(fg) = get(g) else { return Err(format!("{g} is missing")) };
        let Some(fr) = get(&format!("{g}Recovery")) else { return Err(format!("{g}Recovery is missing")) };
        let ax_of = |f: &Vec<(String, (Vec<Value>, Option<f64>))>, ax: &str| f.iter().find(|a| a.0 == ax).map(|a| a.1.clone()).unwrap_or((vec![], None));
        let mut go = Map::new();
        let mut ro = Map::new();
        for ax in AXES {
            go.insert(ax.into(), Value::Array(ax_of(fg, ax).0));
            let (layers, delay) = ax_of(fr, ax);
            // `found[...][1] or 0.0`
            ro.insert(ax.into(), json!({"layers": layers, "delay": delay.filter(|d| *d != 0.0).unwrap_or(0.0)}));
        }
        canon.insert(g.into(), Value::Object(go));
        canon.insert(format!("{g}Recovery"), Value::Object(ro));
    }
    sanitize_recoil(&Value::Object(canon))
}

/// GameData.base_recoil: the game's own recoil table of a gun, canonical.
pub fn base_recoil(gd: &GameData, weapon: &str) -> Value {
    let raw = gd.raw_weapons[weapon].get("data").and_then(|d| d.get("recoil")).cloned().unwrap_or(Value::Null);
    let plain = if raw.is_null() { json!({}) } else { crate::value::to_plain(&crate::value::from_json(&raw)) };
    canonical(&plain)
}
