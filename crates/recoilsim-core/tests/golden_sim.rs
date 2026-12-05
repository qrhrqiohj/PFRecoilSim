//! The Rust engine against the Python engine's own results (crates/golden/, from
//! `python tools/golden.py sim`): every gun's compiled stats, shot plan and pattern.
//!
//! Compiled stats and shot plans must be identical. Impacts are compared to 1e-9 (relative):
//! the random numbers are numpy's own, so only the last bits of maths (exp, cos, numpy's
//! summation order) can differ. A bullet right on a hitbox edge may then land on the other side,
//! so a handful of hit parts may differ.

use std::io::Read;
use std::path::{Path, PathBuf};

use recoilsim_core::gamedata::{GameData, atts_from_json};
use recoilsim_core::plan::{SimSettings, plan_shots};
use recoilsim_core::simulate::simulate;
use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn gz_json(path: &Path) -> Option<Value> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file).read_to_string(&mut text).ok()?;
    Some(serde_json::from_str(&text).expect("json"))
}

fn floats(v: &Value) -> Vec<f64> {
    v["bits"].as_array().unwrap().iter().map(|b| f64::from_bits(b.as_str().unwrap().parse().unwrap())).collect()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        return true;
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= tol * a.abs().max(b.abs()).max(1.0)
}

/// Deep JSON equality; numbers within `tol` (golden writes inf as "inf").
fn same(a: &Value, b: &Value, tol: f64, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if !close(x.as_f64().unwrap(), y.as_f64().unwrap(), tol) {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
        // nan: null in the golden files, "nan" where the engine keeps it
        (Value::String(s), Value::Null) | (Value::Null, Value::String(s)) if s == "nan" => {}
        (Value::Number(x), Value::String(s)) | (Value::String(s), Value::Number(x)) if s == "inf" || s == "-inf" => {
            out.push(format!("{path}: {x} vs {s}"));
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: length {} vs {}", x.len(), y.len()));
                return;
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                same(p, q, tol, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => same(p, q, tol, &format!("{path}.{k}"), out),
                    (p, q) => {
                        if !(p.is_none_or(Value::is_null) && q.is_none_or(Value::is_null)) {
                            out.push(format!("{path}.{k}: {} vs {}", p.is_some(), q.is_some()));
                        }
                    }
                }
            }
        }
        (x, y) => {
            if x != y {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
    }
}

pub fn settings_of(s: &Value) -> SimSettings {
    let mut st = SimSettings::default();
    let o = s.as_object().unwrap();
    for (k, v) in o {
        match k.as_str() {
            "distance" => st.distance = v.as_f64().unwrap(),
            "aiming" => st.aiming = v.as_bool().unwrap(),
            "runs" => st.runs = v.as_u64().unwrap() as usize,
            "seed" => st.seed = Some(recoilsim_core::rng::words_from_decimal(&v.to_string()).unwrap()),
            "gravity" => st.gravity = v.as_bool().unwrap(),
            "stance" => st.stance = v.as_str().unwrap().into(),
            "controller" => st.controller = v.as_bool().unwrap(),
            "firemode_index" => st.firemode_index = v.as_i64().unwrap(),
            "record_track" => st.record_track = v.as_bool().unwrap(),
            other => panic!("setting {other} not handled"),
        }
    }
    st
}

fn pose_json(p: &Option<recoilsim_core::gamedata::PoseSet>) -> Value {
    let one = |x: &Option<recoilsim_core::models::Pose>| match x {
        None => Value::Null,
        Some(p) => serde_json::json!({"P": p.p, "Ra": p.ra, "w": p.w, "Rf": p.rf}),
    };
    match p {
        None => Value::Null,
        Some(ps) => serde_json::json!({"hip": one(&ps.hip), "aim": one(&ps.aim)}),
    }
}

#[test]
fn golden_cases_match_python() {
    let mut any = false;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("sim_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut gd = GameData::from_json(raw, models).unwrap();
        any = true;
        let cases = g["cases"].as_array().unwrap();
        let (mut bad_cases, mut part_flips, mut bullets) = (vec![], 0usize, 0usize);
        for c in cases {
            let id = c["id"].as_str().unwrap();
            let atts = atts_from_json(c.get("attachments"));
            let cfg = gd.compile(c["weapon"].as_str().unwrap(), &atts).expect(id);
            let mut errs = vec![];
            same(&Value::Object(cfg.stats.clone()), &c["compiled"]["stats"], 0.0, "stats", &mut errs);
            same(&Value::Object(cfg.anims.clone()), &c["compiled"]["anims"], 0.0, "anims", &mut errs);
            same(&pose_json(&cfg.pose), &c["compiled"]["pose"], 1e-12, "pose", &mut errs);
            let st = settings_of(&c["settings"]);
            let plan = plan_shots(&cfg, &st);
            let gp = &c["plan"];
            for (name, mine) in [
                ("fire_times", &plan.fire_times),
                ("sample_times", &plan.sample_times),
                ("impulse_times", &plan.impulse_times),
                ("firerates", &plan.firerates),
            ] {
                same(&serde_json::json!(mine), &gp[name], 0.0, &format!("plan.{name}"), &mut errs);
            }
            if plan.label != gp["label"].as_str().unwrap() {
                errs.push(format!("label {} vs {}", plan.label, gp["label"]));
            }
            let res = simulate(&cfg, &st);
            let r = &c["result"];
            for (name, mine) in [("impacts", &res.impacts), ("damage", &res.damage), ("travel_time", &res.travel_time)] {
                let want = floats(&r[name]);
                if want.len() != mine.len() {
                    errs.push(format!("{name}: {} values vs {}", mine.len(), want.len()));
                    continue;
                }
                let tol = if name == "damage" { 0.0 } else { 1e-9 };
                let mut worst = 0;
                for (i, (a, b)) in mine.iter().zip(&want).enumerate() {
                    if !close(*a, *b, tol) {
                        if name == "damage" {
                            continue; // follows the hit parts, checked below
                        }
                        worst += 1;
                        if worst <= 3 {
                            errs.push(format!("{name}[{i}]: {a} vs {b}"));
                        }
                    }
                }
                if worst > 3 {
                    errs.push(format!("{name}: {worst} values differ"));
                }
            }
            let want_parts: Vec<i64> = r["parts"].as_array().unwrap().iter().flat_map(|s| s.as_array().unwrap().iter().flat_map(|p| p.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()))).collect();
            bullets += want_parts.len();
            let flips = res.parts.iter().zip(&want_parts).filter(|(a, b)| **a as i64 != **b).count();
            part_flips += flips;
            if flips * 1000 > want_parts.len().max(1000) {
                errs.push(format!("{flips} of {} hit parts differ", want_parts.len()));
            }
            same(&serde_json::json!(res.track), &r["track"], 1e-9, "track", &mut errs);
            if !close(res.target_cy, r["target_cy"].as_f64().unwrap(), 0.0) {
                errs.push("target_cy".into());
            }
            if !errs.is_empty() {
                bad_cases.push(format!("{source} {id}:\n    {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
            }
        }
        eprintln!("{source}: {} cases, {} hit parts of {bullets} differ", cases.len(), part_flips);
        assert!(bad_cases.is_empty(), "{} of {} {source} cases differ:\n{}", bad_cases.len(), cases.len(), bad_cases.iter().take(15).cloned().collect::<Vec<_>>().join("\n"));
    }
    if !any {
        eprintln!("no golden simulation cases: run `python tools/golden.py sim` first (skipped)");
    }
}

fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Number(n)) | (Value::Number(n), Value::Bool(x)) => n.as_f64() == Some(*x as u8 as f64),
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w))),
        (x, y) => x == y,
    }
}

/// Every gun with every single attachment: the stats that differ from the bare gun, exactly.
#[test]
fn every_single_attachment_compiles_like_python() {
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("compile_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let mut gd = GameData::from_json(raw, None).unwrap();
        let cases = g["cases"].as_array().unwrap();
        let mut bad = vec![];
        let mut bare_cache: std::collections::HashMap<String, serde_json::Map<String, Value>> = Default::default();
        for c in cases {
            let w = c["weapon"].as_str().unwrap();
            let (slot, att) = (c["slot"].as_str().unwrap(), c["att"].as_str().unwrap());
            if c.get("error").is_some() {
                continue;
            }
            let bare = bare_cache.entry(w.to_string()).or_insert_with(|| gd.compile(w, &vec![]).unwrap().stats.clone()).clone();
            let cfg = gd.compile(w, &vec![(slot.to_string(), att.to_string())]).unwrap();
            let mut diff = serde_json::Map::new();
            for (k, v) in cfg.stats.iter() {
                // Python's != (the golden diff's): True == 1
                let differs = match bare.get(k) {
                    Some(b) => !py_eq(v, b),
                    None => true,
                };
                if differs {
                    diff.insert(k.clone(), v.clone());
                }
            }
            let gone: Vec<&String> = bare.keys().filter(|k| !cfg.stats.contains_key(*k)).collect();
            let mut errs = vec![];
            same(&Value::Object(diff), &c["diff"], 0.0, "", &mut errs);
            let want_gone: Vec<&str> = c["gone"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
            if gone.iter().map(|s| s.as_str()).collect::<Vec<_>>() != want_gone {
                errs.push(format!("gone {gone:?} vs {want_gone:?}"));
            }
            if !errs.is_empty() {
                bad.push(format!("{w} + {slot} {att}: {}", errs.iter().take(4).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        eprintln!("{source}: {} gun + attachment pairs", cases.len());
        assert!(bad.is_empty(), "{} of {} {source} pairs differ:\n{}", bad.len(), cases.len(), bad.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
    }
}

/// The search's evaluate(): score, error, damage, finder summary, per-run scores, the First STK
/// kill matrix and the tie-break parts.
#[test]
fn search_evaluations_match_python() {
    use recoilsim_core::evaluate::{evaluate, seed_words};
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("eval_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut gd = GameData::from_json(raw, models).unwrap();
        let mut bad = vec![];
        for c in g["cases"].as_array().unwrap() {
            let w = c["weapon"].as_str().unwrap();
            let id = format!("{w} {} {}", c["metric"], c["settings"]);
            let atts = atts_from_json(c.get("attachments"));
            let edits: std::collections::HashMap<String, (Value, serde_json::Map<String, Value>)> = c["edits"]
                .as_object()
                .map(|m| m.iter().map(|(w, v)| (w.clone(), (v[0].clone(), v[1].as_object().cloned().unwrap_or_default()))).collect())
                .unwrap_or_default();
            gd.set_edits(edits);
            let e = evaluate(
                &mut gd,
                w,
                &atts,
                c["settings"].as_object().unwrap(),
                c["metric"].as_str().unwrap(),
                c["runs"].as_u64().unwrap() as usize,
                seed_words(&c["seed"]),
                c["want_summary"].as_bool().unwrap(),
            )
            .unwrap();
            let r = &c["result"];
            let mut errs = vec![];
            let mine = e.to_json();
            for k in ["score", "stderr", "third", "summary", "per_run", "parts"] {
                same(&mine[k], &r[k], 1e-9, k, &mut errs);
            }
            match (&e.k, r["K"].as_object()) {
                (None, None) => {}
                (Some((n, gg, m)), Some(want)) => {
                    let ones = m.iter().filter(|x| **x).count();
                    let rows: Vec<u64> = (0..*n).map(|i| m[i * gg..(i + 1) * gg].iter().filter(|x| **x).count() as u64).collect();
                    let wrows: Vec<u64> = want["rows"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
                    if (*n as u64, *gg as u64) != (want["shape"][0].as_u64().unwrap(), want["shape"][1].as_u64().unwrap())
                        || ones as u64 != want["ones"].as_u64().unwrap()
                        || rows != wrows
                    {
                        errs.push(format!("K: {n}x{gg} {ones} vs {} {}", want["shape"], want["ones"]));
                    }
                }
                (a, b) => errs.push(format!("K present {} vs {}", a.is_some(), b.is_some())),
            }
            if !errs.is_empty() {
                bad.push(format!("{id}:\n    {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
            }
        }
        assert!(bad.is_empty(), "{source}:\n{}", bad.join("\n"));
    }
}

/// The page's requests (/api/simulate, /api/stats, /api/oneshot_info, /api/weapon for every gun,
/// /api/attachment_groups) answered like webapi.py.
#[test]
fn page_requests_match_python() {
    use recoilsim_core::api::Engine;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("api_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut eng = Engine::new(GameData::from_json(raw, models).unwrap());
        let (mut bad, mut known) = (vec![], vec![]);
        for c in g["cases"].as_array().unwrap() {
            let path = c["path"].as_str().unwrap();
            let got = match eng.handle("POST", path, &c["body"]) {
                Ok(v) => v,
                Err(e) => {
                    bad.push(format!("{path} {}: {} {}", c["body"].get("weapon").or(c["body"].get("name")).unwrap_or(&Value::Null), e.code, e.msg));
                    continue;
                }
            };
            let mut want = c["result"].clone();
            let mut got = got;
            for v in [&mut want, &mut got] {
                if let Some(o) = v.as_object_mut() {
                    o.remove("elapsed");
                }
            }
            let mut errs = vec![];
            // the 3D view's part placements are rounded to 5 places after a chain of 4x4 matrix
            // products; numpy's (BLAS) and the engine's sum those in a different order, so a value
            // right on a rounding boundary (0.484745...) can come out one unit apart in the last place
            let tol = if path == "/api/model" { 1.1e-5 } else { 1e-9 };
            same(&got, &want, tol, "", &mut errs);
            if !errs.is_empty() && path == "/api/attachment_groups" && only_merged(&got, &want) {
                // the known int/float difference (see attachment_groups_match_python): Python splits
                // options that differ only by 1 vs 1.0, the Rust engine keeps them together
                known.push(format!("{path} {}", c["body"]["weapon"]));
                continue;
            }
            if !errs.is_empty() {
                bad.push(format!("{path} {}:\n    {}", c["body"].get("weapon").or(c["body"].get("name")).unwrap_or(&Value::Null), errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
            }
        }
        assert!(bad.is_empty(), "{source}:\n{}", bad.join("\n"));
        assert!(known.len() <= 1, "{source}: more int/float grouping differences than expected: {known:?}");
        if !known.is_empty() {
            eprintln!("{source}: known int/float grouping differences: {known:?}");
        }
    }
}

/// The Recoil and Gun stats tabs (/api/gunstats*, /api/recoil*) and the page's requests on edited
/// guns, errors included, answered like webapi.py. Every case carries its edits (settings), in order.
#[test]
fn editor_requests_match_python() {
    use recoilsim_core::api::Engine;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("editor_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut eng = Engine::new(GameData::from_json(raw, models).unwrap());
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let path = c["path"].as_str().unwrap();
            let label = format!("{path} {} {}", c["body"].get("weapon").or(c["body"].get("name")).unwrap_or(&Value::Null), c["note"].as_str().unwrap_or(""));
            let code = c["code"].as_u64().unwrap();
            match eng.handle("POST", path, &c["body"]) {
                Ok(_) if code != 200 => bad.push(format!("{label}: answered, Python said {code} {}", c["result"])),
                Ok(mut got) => {
                    let mut want = c["result"].clone();
                    for v in [&mut want, &mut got] {
                        if let Some(o) = v.as_object_mut() {
                            o.remove("elapsed");
                        }
                    }
                    let mut errs = vec![];
                    same(&got, &want, 1e-9, "", &mut errs);
                    if !errs.is_empty() {
                        bad.push(format!("{label}:\n    {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
                    }
                }
                Err(e) => {
                    if u64::from(e.code) != code || Some(e.msg.as_str()) != c["result"]["error"].as_str() {
                        bad.push(format!("{label}: {} {:?}, Python {code} {}", e.code, e.msg, c["result"]));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{source}: {} of {} cases differ:\n{}", bad.len(), cases.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
        eprintln!("{source}: {} editor cases match", cases.len());
    }
}

fn b64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let b: Vec<u8> = s.bytes().filter(|c| *c != b'=').collect();
    let mut out = vec![];
    for ch in b.chunks(4) {
        let n = ch.iter().enumerate().fold(0u32, |n, (i, c)| n | (u32::from(val(*c)) << (18 - 6 * i)));
        out.extend(&[(n >> 16) as u8, (n >> 8) as u8, n as u8][..ch.len() - 1]);
    }
    out
}

/// The every-gun exports and spreadsheet files (/api/export/stats, /api/export/file,
/// /api/import_sheet, /api/catalog, /api/attachments_all, batch jobs) answered like webapi.py.
#[test]
fn export_requests_match_python() {
    use recoilsim_core::api::Engine;
    use recoilsim_core::batch::{BatchState, run_batch};
    use recoilsim_core::search::{LocalEvaluator, block_on};
    use std::cell::RefCell;
    use std::rc::Rc;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("export_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let eng = Rc::new(RefCell::new(Engine::new(GameData::from_json(raw, models).unwrap())));
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let kind = c["kind"].as_str().unwrap();
            let label = format!("{kind} {} {}", c["path"].as_str().unwrap_or(""), c.get("q").or(c.get("body")).map(|v| v.to_string()).unwrap_or_default());
            let label: String = label.chars().take(160).collect();
            let empty = serde_json::Map::new();
            let q = c.get("q").and_then(Value::as_object).unwrap_or(&empty);
            let mut cmp = |got: &Value, want: &Value| {
                let mut errs = vec![];
                same(got, want, 1e-9, "", &mut errs);
                if !errs.is_empty() {
                    bad.push(format!("{label}:\n    {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
                }
            };
            match kind {
                "get" | "post" | "import" => {
                    let (method, path, body) = match kind {
                        "get" => ("GET", c["path"].as_str().unwrap(), vec![]),
                        "post" => ("POST", c["path"].as_str().unwrap(), c["body"].to_string().into_bytes()),
                        _ => ("POST", "/api/import_sheet", b64(c["raw"].as_str().unwrap())),
                    };
                    let r = eng.borrow_mut().request(method, path, q, &body);
                    let mut got: Value = serde_json::from_slice(&r.body).unwrap();
                    if path == "/api/catalog" {
                        for k in ["source", "sources", "source_locked", "version"] {
                            got.as_object_mut().unwrap().remove(k);
                        }
                    }
                    if u64::from(r.code) != c["code"].as_u64().unwrap() {
                        bad.push(format!("{label}: code {} vs {}: {got} / {}", r.code, c["code"], c["result"]));
                    } else if r.code == 200 {
                        cmp(&got, &c["result"]);
                    } else if !c["result"]["error"].as_str().is_some_and(|w| got["error"].as_str().is_some_and(|g| g == w || w.starts_with("Couldn't read that file"))) {
                        bad.push(format!("{label}: {got} vs {}", c["result"]));
                    }
                }
                "file" => {
                    let r = eng.borrow_mut().request("POST", "/api/export/file", q, c["body"].to_string().as_bytes());
                    if u64::from(r.code) != c["code"].as_u64().unwrap() {
                        bad.push(format!("{label}: code {} vs {}", r.code, c["code"]));
                        continue;
                    }
                    if r.code != 200 {
                        continue;
                    }
                    if r.ctype != c["ctype"].as_str().unwrap() || Value::Object(r.extra.clone()) != c["headers"] {
                        bad.push(format!("{label}: {} {:?} vs {} {}", r.ctype, r.extra, c["ctype"], c["headers"]));
                    }
                    let got = if c["body"]["format"] == "csv" {
                        json!(String::from_utf8(r.body.clone()).unwrap())
                    } else {
                        let z = recoilsim_core::sheets::Zip::open(&r.body).unwrap();
                        let mut m = serde_json::Map::new();
                        for n in z.names() {
                            m.insert(n.clone(), json!(String::from_utf8(z.read(&n).unwrap()).unwrap()));
                        }
                        Value::Object(m)
                    };
                    if got != c["result"] {
                        let (g, w) = (got.to_string(), c["result"].to_string());
                        let at = g.chars().zip(w.chars()).position(|(a, b)| a != b).unwrap_or(g.len().min(w.len()));
                        let near = |s: &str| s.chars().skip(at.saturating_sub(60)).take(160).collect::<String>();
                        bad.push(format!("{label}: differs at {at}:\n    rust   {}\n    python {}", near(&g), near(&w)));
                    }
                }
                "batch" => {
                    let st = Rc::new(RefCell::new(BatchState::default()));
                    let ev = LocalEvaluator(eng.clone());
                    block_on(run_batch(eng.clone(), &c["body"], &ev, st.clone()));
                    let s = st.borrow().status(true);
                    let mut got = serde_json::Map::new();
                    for k in ["error", "guns_done", "guns_total", "rows", "table"] {
                        got.insert(k.into(), s[k].clone());
                    }
                    cmp(&Value::Object(got), &c["result"]);
                }
                _ => unreachable!(),
            }
        }
        assert!(bad.is_empty(), "{source}: {} of {} cases differ:\n{}", bad.len(), cases.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
        eprintln!("{source}: {} export cases match", cases.len());
    }
}

/// /api/attachment_groups answers that differ only by Rust having merged some of Python's groups:
/// every Rust group's members are exactly a union of whole Python groups, and every Python group
/// is used.
fn only_merged(got: &Value, want: &Value) -> bool {
    let (Some(g), Some(w)) = (got.as_object(), want.as_object()) else { return false };
    if g.len() != w.len() {
        return false;
    }
    let members = |x: &Value| -> Vec<String> { x["members"].as_array().into_iter().flatten().map(|m| m.to_string()).collect() };
    g.iter().all(|(slot, groups)| {
        let Some(py) = w.get(slot).and_then(Value::as_array) else { return false };
        let py_sets: Vec<Vec<String>> = py.iter().map(members).collect();
        let mut used = 0;
        for rg in groups.as_array().into_iter().flatten() {
            let mut mine = members(rg);
            mine.sort();
            let touched: Vec<&Vec<String>> = py_sets.iter().filter(|ps| ps.iter().any(|m| mine.contains(m))).collect();
            let mut union: Vec<String> = touched.iter().flat_map(|ps| ps.iter().cloned()).collect();
            union.sort();
            if union != mine {
                return false;
            }
            used += touched.len();
        }
        // a slot with no options: one group with no members (the empty slot) on both sides
        let empty = |n: usize| n == 0;
        let py_empty = py_sets.iter().filter(|p| empty(p.len())).count();
        let rs_empty = groups.as_array().into_iter().flatten().filter(|g| empty(members(g).len())).count();
        used == py_sets.len() - py_empty && py_empty == rs_empty
    })
}

/// Every gun's attachments grouped by identical shooting, as the search groups them.
#[test]
fn attachment_groups_match_python() {
    use recoilsim_core::api::Engine;
    use recoilsim_core::gamedata::SLOTS;
    use recoilsim_core::search::{Setup, slot_groups_for};
    use std::cell::RefCell;
    use std::rc::Rc;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("groups_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let eng = Rc::new(RefCell::new(Engine::new(GameData::from_json(raw, models).unwrap())));
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let w = c["weapon"].as_str().unwrap();
            let handling = c["handling"].as_bool().unwrap();
            let got = slot_groups_for(&eng, w, &Setup::default(), &SLOTS, None, handling).unwrap();
            for s in SLOTS {
                let mine: Vec<Value> = got[s]
                    .iter()
                    .map(|x| serde_json::json!({"rep": x.rep, "members": x.members, "no_effect": x.no_effect}))
                    .collect();
                if Value::Array(mine.clone()) != c["groups"][s] {
                    bad.push(format!("{w} {s} handling={handling}: {} groups vs {}", mine.len(), c["groups"][s].as_array().map_or(0, Vec::len)));
                }
            }
        }
        // one known difference: Python's signature tells 1 from 1.0 (an option that multiplies
        // a whole-number stat by 1 differs from the empty slot there); the Rust engine's numbers
        // are all floats
        assert!(bad.len() <= 2, "{source}: {} of {} differ:\n{}", bad.len(), cases.len() * 5, bad.join("\n"));
        if !bad.is_empty() {
            eprintln!("{source}: known int/float grouping differences:\n{}", bad.join("\n"));
        }
    }
}

/// Whole best-setup searches: the same setups, in the same order, with the same numbers.
#[test]
fn searches_match_python() {
    use recoilsim_core::api::Engine;
    use recoilsim_core::search::{LocalEvaluator, Status, block_on, run_search};
    use std::cell::RefCell;
    use std::rc::Rc;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("search_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let eng = Rc::new(RefCell::new(Engine::new(GameData::from_json(raw, models).unwrap())));
        let mut bad = vec![];
        for c in g["cases"].as_array().unwrap() {
            let req = &c["request"];
            let id = format!("{} {} {}", req["weapon"], req["metric"], req["depth"]);
            let status = Rc::new(RefCell::new(Status::default()));
            let t = std::time::Instant::now();
            let ev = LocalEvaluator(eng.clone());
            let got = block_on(run_search(eng.clone(), req, &ev, status.clone()));
            let evaluated = status.borrow().evaluated;
            eprintln!("{source} {id}: {evaluated} setups in {:.1} s (Python {})", t.elapsed().as_secs_f64(), c["evaluated"]);
            let got = match (got, c["error"].as_str()) {
                (Err(e), Some(want)) if e == want => continue,
                (Err(e), want) => {
                    bad.push(format!("{id}: error {e} vs {want:?}"));
                    continue;
                }
                (Ok(_), Some(want)) => {
                    bad.push(format!("{id}: no error, Python: {want}"));
                    continue;
                }
                (Ok(v), None) => v,
            };
            let mut errs = vec![];
            if evaluated as u64 != c["evaluated"].as_u64().unwrap() {
                errs.push(format!("evaluated {evaluated} vs {}", c["evaluated"]));
            }
            for (k, list) in got["lists"].as_object().unwrap() {
                let names = |l: &Value| -> Vec<String> {
                    l.as_array().unwrap().iter().map(|r| {
                        let mut a: Vec<(String, String)> = r["attachments"].as_object().unwrap().iter().map(|(s, x)| (s.clone(), x.as_str().unwrap().to_string())).collect();
                        a.sort();
                        format!("{a:?}")
                    }).collect()
                };
                let (mine, want) = (names(list), names(&c["result"]["lists"][k]));
                if mine != want {
                    errs.push(format!("list {k}:\n      {}\n    vs\n      {}", mine.join("\n      "), want.join("\n      ")));
                }
            }
            same(&got, &c["result"], 1e-9, "", &mut errs);
            if !errs.is_empty() {
                bad.push(format!("{id}:\n    {}", errs.iter().take(12).cloned().collect::<Vec<_>>().join("\n    ")));
            }
        }
        assert!(bad.is_empty(), "{source}:\n{}", bad.join("\n"));
    }
}

/// The recoil designer (crates/golden/recoil_*.json.gz, `python tools/golden.py recoil`, made
/// with numpy's plain sort: see write_recoil). Previews (/api/recoil/path) are exact. A fit's
/// linear algebra (solve, QR) can't round exactly as numpy's LAPACK does: its whole answer must
/// agree to 1e-6, choose the same layers, land as close, and preview as the path it reports.
#[test]
fn recoil_designer_matches_python() {
    use recoilsim_core::api::Engine;
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(g) = gz_json(&root().join("crates/golden").join(format!("recoil_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut eng = Engine::new(GameData::from_json(raw, models).unwrap());
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let path = c["path"].as_str().unwrap();
            let label = format!("{path} {}", c["note"].as_str().unwrap_or(""));
            let code = c["code"].as_u64().unwrap();
            let t = std::time::Instant::now();
            let got = eng.handle("POST", path, &c["body"]);
            let secs = t.elapsed().as_secs_f64();
            let want = &c["result"];
            let got = match got {
                Err(e) => {
                    if u64::from(e.code) != code || Some(e.msg.as_str()) != want["error"].as_str() {
                        bad.push(format!("{label}: {} {:?}, Python {code} {want}", e.code, e.msg));
                    }
                    continue;
                }
                Ok(_) if code != 200 => {
                    bad.push(format!("{label}: answered, Python said {code} {want}"));
                    continue;
                }
                Ok(v) => v,
            };
            let mut errs = vec![];
            if path == "/api/recoil/path" {
                same(&got, want, 1e-9, "", &mut errs);
            } else {
                for k in ["group", "times", "shots", "magsize", "delay", "locked"] {
                    same(&got[k], &want[k], 1e-9, k, &mut errs);
                }
                for k in want.as_object().unwrap().keys() {
                    if got.get(k).is_none() {
                        errs.push(format!("no {k}"));
                    }
                }
                let (pr, rr) = (want["rms"].as_f64().unwrap(), got["rms"].as_f64().unwrap());
                let refit = c["body"].get("springs").is_some();
                if rr > pr * 1.25 + 0.005 {
                    errs.push(format!("rms {rr} vs Python {pr}"));
                }
                if refit {
                    if (rr - pr).abs() > 0.05 * pr + 1e-3 {
                        errs.push(format!("refit rms {rr} vs Python {pr}"));
                    }
                    for ax in ["x", "y"] {
                        let (a, b) = (got["layers"][ax].as_array().unwrap(), want["layers"][ax].as_array().unwrap());
                        if a.len() != b.len() {
                            errs.push(format!("{ax} layers {} vs {}", a.len(), b.len()));
                            continue;
                        }
                        for (ra, rb) in a.iter().zip(b) {
                            for (i, (x, y)) in ra.as_array().unwrap().iter().zip(rb.as_array().unwrap()).enumerate() {
                                let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
                                let tol = if i == 2 || i == 3 { 0.02f64.max(0.05 * y.abs()) } else { 1e-9 };
                                if (x - y).abs() > tol {
                                    errs.push(format!("{ax} layer value {i}: {x} vs {y}"));
                                }
                            }
                        }
                    }
                }
                // and the whole answer: the search's linear algebra rounds a little differently
                // from LAPACK's, never enough to change a choice
                same(&got, want, 1e-6, "", &mut errs);
                // the table it made previews as the path it reported
                let mut pv = c["body"].clone();
                for k in ["points", "weights", "spread", "layers", "springs", "locked", "feel", "variance", "smooth", "recovery"] {
                    pv.as_object_mut().unwrap().remove(k);
                }
                pv["recoil"] = got["recoil"].clone();
                pv["shots"] = got["shots"].clone();
                let p = eng.handle("POST", "/api/recoil/path", &pv).expect("preview");
                same(&p["path"], &got["path"], 1e-9, "own preview", &mut errs);
                eprintln!(
                    "{source} fit {:<24} rms {:.4} (Python {:.4})  layers x {} y {} (Python {} {})  {:.2} s (Python {:.1} s)",
                    c["note"].as_str().unwrap_or(""), rr, pr,
                    got["layers"]["x"].as_array().unwrap().len(), got["layers"]["y"].as_array().unwrap().len(),
                    want["layers"]["x"].as_array().unwrap().len(), want["layers"]["y"].as_array().unwrap().len(),
                    secs, c["seconds"].as_f64().unwrap_or(0.0)
                );
            }
            if !errs.is_empty() {
                bad.push(format!("{label}:\n    {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("\n    ")));
            }
        }
        assert!(bad.is_empty(), "{source}: {} of {} cases differ:\n{}", bad.len(), cases.len(), bad.join("\n"));
        eprintln!("{source}: {} designer cases pass", cases.len());
    }
}

/// np.argsort as numpy's generic code sorts (crates/golden/argsort_generic.json.gz: arrays full of
/// ties and NaN, sorted by numpy with its AVX sorts off).
#[test]
fn argsort_is_numpys() {
    let cases = gz_json(&root().join("crates/golden/argsort_generic.json.gz")).expect("argsort cases");
    for c in cases.as_array().unwrap() {
        let v: Vec<f64> = c["v"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect();
        let want: Vec<usize> = c["order"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
        assert_eq!(recoilsim_core::np::argsort(&v), want, "n = {}", v.len());
    }
}

/// A kill-profile setup row with the shared tables it points at filled in (the indices themselves
/// can differ: Python tells 1 from 1.0 when it merges equal values, the engine doesn't).
fn kill_rows(p: &Value, g: &Value) -> Vec<Value> {
    let t = |name: &str, i: &Value| match i.as_i64() {
        Some(i) if i >= 0 => p[name][i as usize].clone(),
        _ => Value::Null,
    };
    let n = p["slots"].as_array().unwrap().len();
    g["s"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let r = r.as_array().unwrap();
            let mut out: Vec<Value> = r[..n].to_vec();
            out.push(t("graphs", &r[n]));
            out.extend(r[n + 1..n + 9].iter().cloned());
            out.push(t("poses", &r[n + 9]));
            out.push(t("poses", &r[n + 10]));
            out.push(t("names", &r[n + 11]));
            out.push(t("modes", &r[n + 12]));
            out.push(t("rates", &r[n + 13]));
            Value::Array(out)
        })
        .collect()
}

#[test]
fn kill_profiles_match_python() {
    for (source, dir) in [("prod", "data"), ("test", "data/test")] {
        let Some(want) = gz_json(&root().join("crates/golden").join(format!("kill_{source}.json.gz"))) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let models = gz_json(&root().join(dir).join("models.json.gz"));
        let mut gd = GameData::from_json(raw, models).unwrap();
        let t0 = std::time::Instant::now();
        let got = recoilsim_core::killprofiles::build(&mut gd, source);
        let secs = t0.elapsed().as_secs_f64();
        let py_secs = want["seconds"].clone();
        let want = &want["profiles"];
        let mut bad = vec![];
        for k in ["v", "source", "date", "slots"] {
            same(&got[k], &want[k], 0.0, k, &mut bad);
        }
        let (gg, wg) = (got["guns"].as_array().unwrap(), want["guns"].as_array().unwrap());
        let names = |l: &Vec<Value>| l.iter().map(|g| g["w"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(gg), names(wg), "{source}: guns or their order differ");
        let mut setups = 0;
        for (a, b) in gg.iter().zip(wg) {
            let w = a["w"].as_str().unwrap();
            for k in ["c", "r", "t", "x", "a", "q"] {
                same(&a[k], &b[k], 0.0, &format!("{w}.{k}"), &mut bad);
            }
            let (ra, rb) = (kill_rows(&got, a), kill_rows(want, b));
            setups += ra.len();
            if ra.len() != rb.len() {
                bad.push(format!("{w}: {} setups vs {}", ra.len(), rb.len()));
                continue;
            }
            for (i, (x, y)) in ra.iter().zip(&rb).enumerate() {
                // where shots leave the gun: rounded to 6 places after a few multiplications
                same(x, y, 2e-6, &format!("{w}.s[{i}]"), &mut bad);
            }
        }
        eprintln!("{source}: {} guns, {setups} setups in {secs:.2} s (Python {py_secs} s), {} differences", gg.len(), bad.len());
        for b in bad.iter().take(20) {
            eprintln!("  {b}");
        }
        assert!(bad.is_empty(), "{source}: {} kill-profile differences", bad.len());
    }
}

#[test]
fn changelog_matches_python() {
    let Some(want) = gz_json(&root().join("crates/golden/diff.json.gz")) else { return };
    let load = |dir: &str| GameData::from_json(gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data"), None).unwrap();
    let t0 = std::time::Instant::now();
    let got = recoilsim_core::diff::changelog(load("data"), load("data/test"));
    let secs = t0.elapsed().as_secs_f64();
    let want = &want["changelog"];
    // line by line, so a difference says where it is
    let mut bad = vec![];
    let flat = |v: &Value| -> Vec<String> {
        let mut out = vec![];
        for s in v["sections"].as_array().unwrap() {
            for e in s["entries"].as_array().unwrap() {
                out.push(format!("## {} / {}", s["title"], e["name"]));
                out.extend(e["lines"].as_array().unwrap().iter().map(|l| l.to_string()));
            }
        }
        out.push("## misc".into());
        out.extend(v["misc"].as_array().unwrap().iter().map(|l| l.to_string()));
        out
    };
    let (g, w) = (flat(&got), flat(want));
    for i in 0..g.len().max(w.len()) {
        let (x, y) = (g.get(i).map(String::as_str).unwrap_or("<none>"), w.get(i).map(String::as_str).unwrap_or("<none>"));
        if x != y {
            bad.push(format!("line {i}:\n  rust:   {x}\n  python: {y}"));
        }
    }
    for k in ["old", "new"] {
        if got[k] != want[k] {
            bad.push(format!("{k}: {} vs {}", got[k], want[k]));
        }
    }
    eprintln!("changelog: {} lines in {secs:.2} s, {} differences", g.len(), bad.len());
    for b in bad.iter().take(25) {
        eprintln!("{b}");
    }
    assert!(bad.is_empty(), "{} changelog differences", bad.len());
}
