//! The engine against its golden files (crates/golden/, made by this engine:
//! `cargo run --release -p recoilsim-core --example golden`): every answer must be exactly the
//! same, number for number. They're the check that a change to the engine (a faster way to work
//! something out, a tidy-up) doesn't change anything it answers.
//!
//! The files depend on the game data: after a data update they're made again (tools/build_site.py
//! does that when the engine hasn't changed). A test here stops with a clear message when the
//! files were made from other data.

use std::cell::RefCell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use recoilsim_core::api::Engine;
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

/// FNV-1a over the data files (examples/golden.rs `fnv`): which data the golden files are for.
fn data_hash() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in ["data/game_data.json.gz", "data/models.json.gz", "data/test/game_data.json.gz", "data/test/models.json.gz"] {
        let p = root().join(f);
        let b = std::fs::read(&p).unwrap_or_default();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        for x in name.bytes().chain([0u8]).chain(b).chain([0u8]) {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// The golden file `name` for this data, or None when there are no golden files at all.
fn golden(name: &str) -> Option<Value> {
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(root().join("crates/golden/meta.json")).ok()?).ok()?;
    assert_eq!(
        meta["data"].as_str(),
        Some(data_hash().as_str()),
        "the golden files were made from other game data: make them again with \
         `cargo run --release -p recoilsim-core --example golden` (with the engine as it was, if it changed since)"
    );
    gz_json(&root().join("crates/golden").join(name))
}

fn engine(dir: &str) -> Engine {
    let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
    let models = gz_json(&root().join(dir).join("models.json.gz"));
    Engine::new(GameData::from_json(raw, models).unwrap())
}

fn floats(v: &Value) -> Vec<f64> {
    v["bits"].as_array().unwrap().iter().map(|b| f64::from_bits(b.as_str().unwrap().parse().unwrap())).collect()
}

/// Deep JSON equality, numbers by value (1 == 1.0), every bit of every number.
fn same(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.as_f64().unwrap().to_bits() != y.as_f64().unwrap().to_bits() {
                out.push(format!("{path}: {x} vs {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: length {} vs {}", x.len(), y.len()));
                return;
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                same(p, q, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => same(p, q, &format!("{path}.{k}"), out),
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

fn no_elapsed(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("elapsed");
    }
    v
}

fn report(what: &str, bad: &[String], total: usize) {
    assert!(bad.is_empty(), "{what}: {} of {total} differ:\n{}", bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
    eprintln!("{what}: {total} cases, all the same");
}

pub fn settings_of(s: &Value) -> SimSettings {
    let mut st = SimSettings::default();
    for (k, v) in s.as_object().unwrap() {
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
        Some(p) => json!({"P": p.p, "Ra": p.ra, "w": p.w, "Rf": p.rf}),
    };
    match p {
        None => Value::Null,
        Some(ps) => json!({"hip": one(&ps.hip), "aim": one(&ps.aim)}),
    }
}

const SOURCES: [(&str, &str); 2] = [("prod", "data"), ("test", "data/test")];

/// Every gun bare and a few variations: compiled stats, shot plan, every bullet.
#[test]
fn simulations_match_golden() {
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("sim_{source}.json.gz")) else { continue };
        let mut gd = engine(dir).gd;
        let cases = g["cases"].as_array().unwrap();
        let mut bad = vec![];
        for c in cases {
            let id = c["id"].as_str().unwrap();
            let cfg = gd.compile(c["weapon"].as_str().unwrap(), &atts_from_json(c.get("attachments"))).expect(id);
            let mut errs = vec![];
            same(&Value::Object(cfg.stats.clone()), &c["compiled"]["stats"], "stats", &mut errs);
            same(&Value::Object(cfg.anims.clone()), &c["compiled"]["anims"], "anims", &mut errs);
            same(&pose_json(&cfg.pose), &c["compiled"]["pose"], "pose", &mut errs);
            let st = settings_of(&c["settings"]);
            let plan = plan_shots(&cfg, &st);
            let gp = &c["plan"];
            for (name, mine) in [("fire_times", &plan.fire_times), ("sample_times", &plan.sample_times), ("impulse_times", &plan.impulse_times), ("firerates", &plan.firerates)] {
                same(&json!(mine), &gp[name], &format!("plan.{name}"), &mut errs);
            }
            if plan.label != gp["label"].as_str().unwrap() {
                errs.push(format!("label {} vs {}", plan.label, gp["label"]));
            }
            let res = simulate(&cfg, &st);
            let r = &c["result"];
            for (name, mine) in [("impacts", &res.impacts), ("damage", &res.damage), ("travel_time", &res.travel_time)] {
                let want = floats(&r[name]);
                let differ = mine.len() != want.len() || mine.iter().zip(&want).any(|(a, b)| a.to_bits() != b.to_bits());
                if differ {
                    errs.push(format!("{name} differ"));
                }
            }
            let want_parts: Vec<i64> = r["parts"].as_array().unwrap().iter().flat_map(|s| s.as_array().unwrap().iter().flat_map(|p| p.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()))).collect();
            if res.parts.iter().map(|p| i64::from(*p)).collect::<Vec<_>>() != want_parts {
                errs.push("hit parts differ".into());
            }
            same(&json!(res.track), &r["track"], "track", &mut errs);
            same(&json!(res.target_cy), &r["target_cy"], "target_cy", &mut errs);
            if !errs.is_empty() {
                bad.push(format!("{source} {id}: {}", errs.iter().take(6).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} simulations"), &bad, cases.len());
    }
}

/// Every gun with every single attachment: the stats that differ from the bare gun.
#[test]
fn every_single_attachment_compiles_as_golden() {
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("compile_{source}.json.gz")) else { continue };
        let raw = gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data");
        let mut gd = GameData::from_json(raw, None).unwrap();
        let cases = g["cases"].as_array().unwrap();
        let mut bad = vec![];
        let mut bare_cache: std::collections::HashMap<String, serde_json::Map<String, Value>> = Default::default();
        for c in cases {
            let w = c["weapon"].as_str().unwrap();
            let (slot, att) = (c["slot"].as_str().unwrap(), c["att"].as_str().unwrap());
            let bare = bare_cache.entry(w.to_string()).or_insert_with(|| gd.compile(w, &vec![]).unwrap().stats.clone()).clone();
            let Some(cfg) = gd.compile(w, &vec![(slot.to_string(), att.to_string())]) else {
                if c.get("error").is_none() {
                    bad.push(format!("{w} + {slot} {att}: doesn't compile"));
                }
                continue;
            };
            let mut diff = serde_json::Map::new();
            for (k, v) in cfg.stats.iter() {
                if bare.get(k).is_none_or(|b| !recoilsim_core::edit::py_eq(v, b)) {
                    diff.insert(k.clone(), v.clone());
                }
            }
            let gone: Vec<&String> = bare.keys().filter(|k| !cfg.stats.contains_key(*k)).collect();
            let mut errs = vec![];
            same(&Value::Object(diff), &c["diff"], "", &mut errs);
            if json!(gone) != c["gone"] {
                errs.push(format!("gone {gone:?} vs {}", c["gone"]));
            }
            if !errs.is_empty() {
                bad.push(format!("{w} + {slot} {att}: {}", errs.iter().take(4).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} gun + attachment pairs"), &bad, cases.len());
    }
}

/// The search's scoring of one setup (as the page's helper workers are asked: edits in the settings).
#[test]
fn search_evaluations_match_golden() {
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("eval_{source}.json.gz")) else { continue };
        let mut eng = engine(dir);
        let cases = g["cases"].as_array().unwrap();
        let mut bad = vec![];
        for c in cases {
            let args = json!([c["weapon"], c["attachments"], c["settings"], c["metric"], c["runs"], c["seed"], c["want_summary"]]);
            let (j, k) = eng.eval_task(&args).expect("evaluation");
            let mut errs = vec![];
            let mut got = j.clone();
            got["K"] = match (&j["K"], &k) {
                (Value::Object(kk), Some(bits)) => {
                    let (n, g) = (kk["n"].as_u64().unwrap() as usize, kk["g"].as_u64().unwrap() as usize);
                    let rows: Vec<usize> = (0..n).map(|i| bits[i * g..(i + 1) * g].iter().filter(|b| **b != 0).count()).collect();
                    json!({"shape": [n, g], "ones": bits.iter().filter(|b| **b != 0).count(), "rows": rows})
                }
                _ => Value::Null,
            };
            same(&got, &c["result"], "", &mut errs);
            if !errs.is_empty() {
                bad.push(format!("{} {} {}: {}", c["weapon"], c["metric"], c["settings"], errs.iter().take(6).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} evaluations"), &bad, cases.len());
    }
}

/// Requests answered as golden: (path, body, code, result), in order on one engine.
fn requests_match(file: &str, what: &str) {
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("{file}_{source}.json.gz")) else { continue };
        let mut eng = engine(dir);
        let cases = g["cases"].as_array().unwrap();
        let mut bad = vec![];
        for c in cases {
            let path = c["path"].as_str().unwrap();
            let (code, got) = match eng.handle("POST", path, &c["body"]) {
                Ok(v) => (200, v),
                Err(e) => (e.code, json!({"error": e.msg})),
            };
            let mut errs = vec![];
            if u64::from(code) != c["code"].as_u64().unwrap() {
                errs.push(format!("code {code} vs {}", c["code"]));
            }
            same(&no_elapsed(got), &no_elapsed(c["result"].clone()), "", &mut errs);
            if !errs.is_empty() {
                let label = format!("{path} {} {}", c["body"].get("weapon").or(c["body"].get("name")).unwrap_or(&Value::Null), c["note"].as_str().unwrap_or(""));
                bad.push(format!("{label}: {}", errs.iter().take(6).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} {what}"), &bad, cases.len());
    }
}

/// The page's requests (/api/simulate, /api/stats, /api/oneshot_info, every gun's /api/weapon and
/// /api/model, /api/attachment_groups).
#[test]
fn page_requests_match_golden() {
    requests_match("api", "page requests");
}

/// The Recoil and Gun stats tabs (/api/gunstats*, /api/recoil*) and the page's requests on edited
/// guns, errors included.
#[test]
fn editor_requests_match_golden() {
    requests_match("editor", "editor requests");
}

/// The recoil designer: previews (/api/recoil/path) and fits (/api/recoil/fit).
#[test]
fn recoil_designer_matches_golden() {
    requests_match("recoil", "designer requests");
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
/// /api/import_sheet, /api/catalog, /api/attachments_all, batch jobs).
#[test]
fn export_requests_match_golden() {
    use recoilsim_core::batch::{BatchState, run_batch};
    use recoilsim_core::search::{LocalEvaluator, block_on};
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("export_{source}.json.gz")) else { continue };
        let eng = Rc::new(RefCell::new(engine(dir)));
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let kind = c["kind"].as_str().unwrap();
            let label: String = format!("{kind} {} {}", c["path"].as_str().unwrap_or(""), c.get("q").or(c.get("body")).map(|v| v.to_string()).unwrap_or_default()).chars().take(160).collect();
            let empty = serde_json::Map::new();
            let q = c.get("q").and_then(Value::as_object).unwrap_or(&empty);
            let mut errs = vec![];
            match kind {
                "get" | "post" | "import" => {
                    let (method, path, body) = match kind {
                        "get" => ("GET", c["path"].as_str().unwrap(), vec![]),
                        "post" => ("POST", c["path"].as_str().unwrap(), c["body"].to_string().into_bytes()),
                        _ => ("POST", "/api/import_sheet", b64(c["raw"].as_str().unwrap())),
                    };
                    let r = eng.borrow_mut().request(method, path, q, &body);
                    let mut got: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
                    if path == "/api/catalog" {
                        for k in ["source", "sources", "source_locked", "version"] {
                            got.as_object_mut().unwrap().remove(k);
                        }
                    }
                    if u64::from(r.code) != c["code"].as_u64().unwrap() {
                        errs.push(format!("code {} vs {}", r.code, c["code"]));
                    }
                    same(&got, &c["result"], "", &mut errs);
                }
                "file" => {
                    let r = eng.borrow_mut().request("POST", "/api/export/file", q, c["body"].to_string().as_bytes());
                    if u64::from(r.code) != c["code"].as_u64().unwrap() {
                        errs.push(format!("code {} vs {}", r.code, c["code"]));
                    } else if r.code == 200 {
                        if r.ctype != c["ctype"].as_str().unwrap() || Value::Object(r.extra.clone()) != c["headers"] {
                            errs.push(format!("{} {:?} vs {} {}", r.ctype, r.extra, c["ctype"], c["headers"]));
                        }
                        let got = if c["body"]["format"] == "csv" {
                            json!(String::from_utf8(r.body.clone()).unwrap())
                        } else {
                            let z = recoilsim_core::sheets::Zip::open(&r.body).unwrap();
                            Value::Object(z.names().into_iter().map(|n| (n.clone(), json!(String::from_utf8(z.read(&n).unwrap()).unwrap()))).collect())
                        };
                        if got != c["result"] {
                            errs.push("file differs, byte for byte".into());
                        }
                    }
                }
                "batch" => {
                    let st = Rc::new(RefCell::new(BatchState::default()));
                    block_on(run_batch(eng.clone(), &c["body"], &LocalEvaluator(eng.clone()), st.clone()));
                    let s = st.borrow().status(true);
                    let got: serde_json::Map<String, Value> = ["error", "guns_done", "guns_total", "rows", "table"].iter().map(|k| (k.to_string(), s[*k].clone())).collect();
                    same(&Value::Object(got), &c["result"], "", &mut errs);
                }
                _ => unreachable!(),
            }
            if !errs.is_empty() {
                bad.push(format!("{label}: {}", errs.iter().take(6).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} export cases"), &bad, cases.len());
    }
}

/// Every gun's attachments grouped by identical shooting, as the search groups them.
#[test]
fn attachment_groups_match_golden() {
    use recoilsim_core::gamedata::SLOTS;
    use recoilsim_core::search::{Setup, slot_groups_for};
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("groups_{source}.json.gz")) else { continue };
        let eng = Rc::new(RefCell::new(engine(dir)));
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let w = c["weapon"].as_str().unwrap();
            let handling = c["handling"].as_bool().unwrap();
            let got = slot_groups_for(&eng, w, &Setup::default(), &SLOTS, None, handling).unwrap();
            for s in SLOTS {
                let mine: Vec<Value> = got[s].iter().map(|x| json!({"rep": x.rep, "members": x.members, "no_effect": x.no_effect})).collect();
                if Value::Array(mine) != c["groups"][s] {
                    bad.push(format!("{w} {s} handling={handling}"));
                }
            }
        }
        report(&format!("{source} option groupings"), &bad, cases.len());
    }
}

/// Whole best-setup searches: the same setups, in the same order, with the same numbers, after
/// scoring the same number of setups.
#[test]
fn searches_match_golden() {
    use recoilsim_core::search::{LocalEvaluator, Status, block_on, run_search};
    for (source, dir) in SOURCES {
        let Some(g) = golden(&format!("search_{source}.json.gz")) else { continue };
        let eng = Rc::new(RefCell::new(engine(dir)));
        let mut bad = vec![];
        let cases = g["cases"].as_array().unwrap();
        for c in cases {
            let req = &c["request"];
            let id = format!("{} {}", req["weapon"], req["metric"]);
            let status = Rc::new(RefCell::new(Status::default()));
            let t = std::time::Instant::now();
            let got = block_on(run_search(eng.clone(), req, &LocalEvaluator(eng.clone()), status.clone()));
            let evaluated = status.borrow().evaluated;
            eprintln!("{source} {id}: {evaluated} setups in {:.2} s", t.elapsed().as_secs_f64());
            let mut errs = vec![];
            if evaluated as u64 != c["evaluated"].as_u64().unwrap() {
                errs.push(format!("evaluated {evaluated} vs {}", c["evaluated"]));
            }
            match got {
                Ok(v) => same(&v, &c["result"], "", &mut errs),
                Err(e) => {
                    if c["error"].as_str() != Some(e.as_str()) {
                        errs.push(format!("error {e} vs {}", c["error"]));
                    }
                }
            }
            if !errs.is_empty() {
                bad.push(format!("{id}: {}", errs.iter().take(8).cloned().collect::<Vec<_>>().join("; ")));
            }
        }
        report(&format!("{source} searches"), &bad, cases.len());
    }
}

/// The Kill ranges page's tables, whole.
#[test]
fn kill_profiles_match_golden() {
    for (source, dir) in SOURCES {
        let Some(want) = golden(&format!("kill_{source}.json.gz")) else { continue };
        let mut gd = engine(dir).gd;
        let t0 = std::time::Instant::now();
        let got = recoilsim_core::killprofiles::build(&mut gd, source);
        let secs = t0.elapsed().as_secs_f64();
        let mut bad = vec![];
        same(&got, &want["profiles"], "", &mut bad);
        eprintln!("{source}: kill tables in {secs:.2} s");
        report(&format!("{source} kill tables"), &bad, 1);
    }
}

/// The changelog live -> test place, whole.
#[test]
fn changelog_matches_golden() {
    let Some(want) = golden("diff.json.gz") else { return };
    let load = |dir: &str| GameData::from_json(gz_json(&root().join(dir).join("game_data.json.gz")).expect("game data"), None).unwrap();
    let t0 = std::time::Instant::now();
    let got = recoilsim_core::diff::changelog(load("data"), load("data/test"));
    eprintln!("changelog in {:.2} s", t0.elapsed().as_secs_f64());
    let mut bad = vec![];
    same(&got, &want["changelog"], "", &mut bad);
    report("changelog", &bad, 1);
}

/// np.argsort as numpy's generic code sorts (tests/data/argsort_generic.json.gz: arrays full of
/// ties and NaN, sorted by numpy with its AVX sorts off): the recoil designer sorts this way.
#[test]
fn argsort_is_numpys() {
    let cases = gz_json(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/argsort_generic.json.gz")).expect("argsort cases");
    for c in cases.as_array().unwrap() {
        let v: Vec<f64> = c["v"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect();
        let want: Vec<usize> = c["order"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
        assert_eq!(recoilsim_core::np::argsort(&v), want, "n = {}", v.len());
    }
}
