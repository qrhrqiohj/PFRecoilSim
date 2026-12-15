//! The engine against the game's own code: results made in Roblox Studio (tests/fixtures/), not by
//! this engine. The golden files (golden_sim.rs) check that the engine's answers don't change;
//! these check that they're the game's.

use std::io::Read;
use std::path::PathBuf;

use recoilsim_core::gamedata::{GameData, atts_from_json};
use recoilsim_core::plan::SimSettings;
use recoilsim_core::recoil::{AXES, Recoil};
use recoilsim_core::simulate::simulate;
use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn fixture(name: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(p).expect("fixture")).unwrap()
}

fn game_data() -> GameData {
    let f = std::fs::File::open(root().join("data/game_data.json.gz")).expect("data/game_data.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(f).read_to_string(&mut text).unwrap();
    GameData::from_json(serde_json::from_str(&text).unwrap(), None).unwrap()
}

/// The recoil as the game's JSONEncode shows it (recovery delays dropped).
fn recoil_json(r: &Recoil) -> Value {
    let mut out = Map::new();
    for (name, g) in &r.groups {
        let mut axes = Map::new();
        for (j, ax) in AXES.iter().enumerate() {
            if let Some(a) = &g.axes[j] {
                axes.insert(ax.to_string(), json!(a.rows));
            }
        }
        out.insert(name.clone(), Value::Object(axes));
    }
    Value::Object(out)
}

/// Differences, numbers equal within 1e-9 (relative or absolute; 1 == 1.0).
fn diff(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 1e-9 * x.abs().max(y.abs()).max(1.0) {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => diff(p, q, &format!("{path}/{k}"), out),
                    _ => out.push(format!("{path}/{k}: missing")),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: length {} vs {}", x.len(), y.len()));
                return;
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(p, q, &format!("{path}[{i}]"), out);
            }
        }
        _ => {
            if a != b {
                out.push(format!("{path}: {a} vs {b}"));
            }
        }
    }
}

/// What the game changed after the fixture was made (5 November 2026): the engine follows the game
/// data, so these differ from it. (gun, the stats that changed: "" for a rebalance of everything)
const CHANGED_SINCE: [(&str, &str); 3] = [("DBV12", "/damageGraph"), ("QBZ-97A", "/damageGraph"), ("M4", "")];

/// Guns with attachments compiled by the game's StatModifierInterface: recoil and stats.
#[test]
fn attachments_compile_as_the_game_does() {
    let fx = fixture("studio_compile_cases.json");
    let mut gd = game_data();
    let mut bad = vec![];
    for (case, game) in fx["cases"].as_array().unwrap().iter().zip(fx["results"].as_array().unwrap()) {
        let w = case[0].as_str().unwrap();
        let cfg = gd.compile(w, &atts_from_json(Some(&case[1]))).unwrap_or_else(|| panic!("{w} doesn't compile"));
        let mut mine = Map::new();
        for k in game.as_object().unwrap().keys() {
            let v = if k == "recoil" { recoil_json(&cfg.recoil) } else { cfg.stats.get(k).cloned().unwrap_or(Value::Null) };
            mine.insert(k.clone(), v);
        }
        let mut errs = vec![];
        diff(game, &Value::Object(mine), "", &mut errs);
        for (gun, what) in CHANGED_SINCE {
            if gun == w {
                errs.retain(|e| !e.starts_with(what));
            }
        }
        if !errs.is_empty() {
            bad.push(format!("{w} {}: {}", case[1], errs.join("; ")));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The AK47's aimed recoil path, shot by shot, against the game's own springs (variance and gun
/// translation off): look vectors from the game's RecoilSprings with a mocked clock.
#[test]
fn recoil_path_matches_the_games_springs() {
    let rows = fixture("studio_ak47_recoil_path.json")["rows"].as_array().unwrap().clone();
    let mut gd = game_data();
    let mut cfg = (*gd.compile("AK47", &vec![]).unwrap()).clone();
    cfg.recoil = cfg.recoil.without_variance();
    for (name, g) in cfg.recoil.groups.iter_mut() {
        if name == "aimTranslation" || name == "hipTranslation" {
            for a in g.axes.iter_mut().flatten() {
                for r in a.rows.iter_mut() {
                    r[2] = 0.0;
                }
            }
        }
    }
    let d = 1000.0;
    let st = SimSettings { distance: d, runs: 1, seed: Some(vec![1]), gravity: false, ..SimSettings::default() };
    let res = simulate(&cfg, &st);
    assert_eq!(res.shots, rows.len());
    let mut worst: f64 = 0.0;
    for (s, row) in rows.iter().enumerate() {
        let r: Vec<f64> = row.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        let (sx, sy) = (r[1] / -r[3] * d, r[2] / -r[3] * d);
        let i = res.idx(0, s, 0) * 2;
        worst = worst.max((res.impacts[i] - sx).hypot(res.impacts[i + 1] - sy));
    }
    assert!(worst < 1e-3, "{worst} studs off at 1000 studs");
}
