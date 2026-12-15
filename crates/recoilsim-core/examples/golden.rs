//! The golden files: what this Rust engine answers for a fixed set of cases, written to
//! `crates/golden/`. The tests (`tests/golden_sim.rs`) and the WebAssembly build
//! (`crates/recoilsim-wasm/check_node.js`) must give the very same answers.
//!
//!     cargo run --release -p recoilsim-core --example golden
//!
//! Make them again when the game data changes (the answers depend on it), and after a change
//! to the engine that is meant to change its answers. Before an engine change that shouldn't,
//! run the tests against the files as they are: that's what they're for.
//! `crates/golden/meta.json` records which data and which engine code made them
//! (`tools/build_site.py` checks it).
use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use recoilsim_core::api::Engine;
use recoilsim_core::batch::{BatchState, default_excludes_for, run_batch};
use recoilsim_core::edit::{base_recoil, recoil_to_lua, sanitize_recoil};
use recoilsim_core::gamedata::{GameData, SLOTS, atts_from_json};
use recoilsim_core::plan::{SimSettings, plan_shots};
use recoilsim_core::search::{LocalEvaluator, Setup, Status, block_on, run_search, slot_groups_for};
use recoilsim_core::simulate::simulate;
use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn gz_json(path: &Path) -> Option<Value> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file).read_to_string(&mut text).ok()?;
    Some(serde_json::from_str(&text).expect("json"))
}

fn write_gz(name: &str, v: &Value) {
    let path = root().join("crates/golden").join(name);
    let f = std::fs::File::create(&path).expect("golden file");
    let mut z = flate2::write::GzEncoder::new(f, flate2::Compression::new(6));
    z.write_all(v.to_string().as_bytes()).unwrap();
    z.finish().unwrap();
}

/// FNV-1a (64-bit) over files, text with CRLF read as LF: which data and engine code made the
/// files (tools/build_site.py works it out the same way).
pub fn fnv(files: &[PathBuf]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in files {
        let mut b = std::fs::read(f).unwrap_or_default();
        if !f.extension().is_some_and(|e| e == "gz") {
            let mut out = Vec::with_capacity(b.len());
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
                    i += 1;
                    continue;
                }
                out.push(b[i]);
                i += 1;
            }
            b = out;
        }
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        for x in name.bytes().chain([0u8]).chain(b).chain([0u8]) {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

pub fn engine_files() -> Vec<PathBuf> {
    let core = root().join("crates/recoilsim-core");
    let mut files: Vec<PathBuf> = std::fs::read_dir(core.join("src")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "rs")).collect();
    files.sort();
    files.push(core.join("Cargo.toml"));
    files.push(root().join("Cargo.lock"));
    files
}

pub fn data_files() -> Vec<PathBuf> {
    ["data/game_data.json.gz", "data/models.json.gz", "data/test/game_data.json.gz", "data/test/models.json.gz"].iter().map(|f| root().join(f)).collect()
}

fn load(dir: &str, models: bool) -> Option<GameData> {
    let raw = gz_json(&root().join(dir).join("game_data.json.gz"))?;
    let m = if models { gz_json(&root().join(dir).join("models.json.gz")) } else { None };
    Some(GameData::from_json(raw, m).unwrap())
}

fn floats(v: &[f64]) -> Value {
    json!({"shape": [v.len()], "bits": v.iter().map(|x| x.to_bits().to_string()).collect::<Vec<_>>()})
}

fn b64(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for ch in data.chunks(3) {
        let n = (u32::from(ch[0]) << 16) | (u32::from(*ch.get(1).unwrap_or(&0)) << 8) | u32::from(*ch.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= ch.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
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

fn offered(gd: &GameData, w: &str, slot: &str, att: &str) -> bool {
    gd.slot_attachments(w, slot).iter().any(|a| a == att)
}

fn filter_atts(gd: &GameData, w: &str, atts: &Value) -> Value {
    Value::Object(atts.as_object().unwrap().iter().filter(|(s, a)| a.as_str().is_some_and(|a| offered(gd, w, s, a))).map(|(s, a)| (s.clone(), a.clone())).collect())
}

/// An edited gun (Recoil tab): every kick layer's kick and variance 30 % bigger.
fn scaled_recoil(gd: &GameData, w: &str) -> Value {
    let mut rec = base_recoil(gd, w);
    if let Some(groups) = rec.as_object_mut() {
        for g in groups.values_mut() {
            let Some(axes) = g.as_object_mut() else { continue };
            for ax in axes.values_mut() {
                let Some(rows) = ax.as_array_mut() else { continue };
                for row in rows.iter_mut() {
                    if let Some(r) = row.as_array_mut() {
                        for x in r.iter_mut().skip(2) {
                            if let Some(f) = x.as_f64() {
                                *x = json!(f * 1.3);
                            }
                        }
                    }
                }
            }
        }
    }
    rec
}

fn answer(eng: &mut Engine, path: &str, body: &Value) -> (u16, Value) {
    match eng.handle("POST", path, body) {
        Ok(v) => (200, v),
        Err(e) => (e.code, json!({"error": e.msg})),
    }
}

// ------------------------------------------------------------------------------ simulations
fn sim_cases(gd: &mut GameData) -> Vec<Value> {
    let mut cases: Vec<(String, String, Value, Value)> = gd.weapon_names().into_iter().map(|w| (format!("bare/{w}"), w, json!({}), json!({}))).collect();
    let more = [
        ("hip/AK12", "AK12", json!({}), json!({"aiming": false})),
        ("crouch-controller/AK12", "AK12", json!({}), json!({"stance": "crouch", "controller": true})),
        ("drop/INTERVENTION", "INTERVENTION", json!({}), json!({"gravity": true, "distance": 300})),
        ("atts/AK12", "AK12", json!({"Barrel": "Compensator", "Underbarrel": "Vertical Grip"}), json!({})),
        ("burst/M16A3", "M16A3", json!({}), json!({"firemode_index": 1})),
        ("shotgun-hip/REMINGTON 870", "REMINGTON 870", json!({}), json!({"aiming": false, "distance": 10})),
        ("track/AK12", "AK12", json!({}), json!({"record_track": true, "runs": 1})),
    ];
    for (id, w, a, s) in more {
        if gd.has_weapon(w) {
            cases.push((id.into(), w.into(), a, s));
        }
    }
    let mut out = vec![];
    for (id, w, atts, extra) in cases {
        let mut settings = json!({"distance": 50.0, "aiming": true, "runs": 3, "seed": 1234, "gravity": false});
        for (k, v) in extra.as_object().unwrap() {
            settings[k] = v.clone();
        }
        let Some(cfg) = gd.compile(&w, &atts_from_json(Some(&atts))) else {
            eprintln!("  {id}: doesn't compile, left out");
            continue;
        };
        let st = settings_of(&settings);
        let plan = plan_shots(&cfg, &st);
        let res = simulate(&cfg, &st);
        let parts: Vec<Vec<Vec<i64>>> = (0..res.runs)
            .map(|r| (0..res.shots).map(|s| (0..res.pellets).map(|p| i64::from(res.parts[res.idx(r, s, p)])).collect()).collect())
            .collect();
        out.push(json!({
            "id": id, "weapon": w, "attachments": atts, "settings": settings,
            "compiled": {"stats": cfg.stats, "anims": cfg.anims, "pose": pose_json(&cfg.pose)},
            "plan": {"fire_times": plan.fire_times, "sample_times": plan.sample_times, "impulse_times": plan.impulse_times,
                     "firerates": plan.firerates, "label": plan.label},
            "result": {"impacts": floats(&res.impacts), "parts": parts, "damage": floats(&res.damage),
                       "travel_time": floats(&res.travel_time), "track": res.track, "target_cy": res.target_cy},
        }));
    }
    out
}

/// Every gun with every single attachment: the stats that differ from the bare gun.
fn compile_cases(gd: &mut GameData) -> Vec<Value> {
    let mut out = vec![];
    for w in gd.weapon_names() {
        let bare = gd.compile(&w, &vec![]).unwrap().stats.clone();
        for slot in SLOTS {
            for a in gd.slot_attachments(&w, slot) {
                let Some(cfg) = gd.compile(&w, &vec![(slot.to_string(), a.clone())]) else {
                    out.push(json!({"weapon": w, "slot": slot, "att": a, "error": "doesn't compile"}));
                    continue;
                };
                let mut diff = Map::new();
                for (k, v) in cfg.stats.iter() {
                    if bare.get(k).is_none_or(|b| !recoilsim_core::edit::py_eq(v, b)) {
                        diff.insert(k.clone(), v.clone());
                    }
                }
                let gone: Vec<&String> = bare.keys().filter(|k| !cfg.stats.contains_key(*k)).collect();
                out.push(json!({"weapon": w, "slot": slot, "att": a, "diff": diff, "gone": gone}));
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------ the search
fn eval_cases(eng: &mut Engine) -> Vec<Value> {
    let mut cases = vec![
        ("AK12", json!({}), json!({}), "accuracy", 200, 11, false),
        ("AK12", json!({"Barrel": "Compensator"}), json!({"compensation": 60}), "accuracy", 200, 11, true),
        ("AK12", json!({}), json!({"aiming": false, "distance": 30}), "ttk", 150, 12, true),
        ("M4A1", json!({}), json!({"health": 100}), "damage", 120, 13, true),
        ("M4A1", json!({}), json!({}), "dps", 120, 13, false),
        ("M4A1", json!({}), json!({"aim_point": "head"}), "headshots", 120, 14, true),
        ("MP5K", json!({}), json!({"distance": 80, "drop": true}), "hits", 120, 15, false),
        ("REMINGTON 870", json!({}), json!({"distance": 10}), "stk_torso", 300, 16, true),
        ("REMINGTON 870", json!({}), json!({}), "stk_auto", 300, 16, false),
        ("INTERVENTION", json!({}), json!({}), "stk_torso", 300, 17, true),
        ("INTERVENTION", json!({}), json!({}), "stk_head", 300, 17, false),
        ("AK12", json!({}), json!({}), "stk_head", 200, 18, true),
        ("M16A3", json!({}), json!({"firemode_index": 1}), "accuracy", 150, 19, true),
        ("AK47", json!({"Ammo": "Armor Piercing"}), json!({"shots": 10}), "ttk", 150, 20, true),
        // more shotguns and First STK goals: the one-shot profiles' paths
        ("KS-23M", json!({}), json!({}), "stk_limb", 200, 24, true),
        ("REMINGTON 870", json!({}), json!({"distance": 30, "oneshot_chance": 50}), "stk_auto", 200, 25, true),
    ];
    if eng.gd.has_weapon("AK12") {
        let rec = scaled_recoil(&eng.gd, "AK12");
        let stats = json!({"firerate": 750, "magsize": 40, "hipfirespread": 0.05});
        cases.push(("AK12", json!({}), json!({"recoil_overrides": {"AK12": rec.clone()}}), "accuracy", 150, 21, true));
        cases.push(("AK12", json!({"Barrel": "Compensator"}), json!({"stat_overrides": {"AK12": stats.clone()}}), "ttk", 150, 22, true));
        cases.push(("AK12", json!({}), json!({"recoil_overrides": {"AK12": rec}, "stat_overrides": {"AK12": stats}, "aiming": false}), "accuracy", 150, 23, false));
    }
    let mut out = vec![];
    for (w, atts, settings, metric, runs, seed, ws) in cases {
        if !eng.gd.has_weapon(w) {
            continue;
        }
        let atts = filter_atts(&eng.gd, w, &atts);
        let args = json!([w, atts, settings, metric, runs, seed, ws]);
        let (j, k) = eng.eval_task(&args).expect("evaluation");
        let mut result = j.clone();
        result["K"] = match (&j["K"], &k) {
            (Value::Object(kk), Some(bits)) => {
                let (n, g) = (kk["n"].as_u64().unwrap() as usize, kk["g"].as_u64().unwrap() as usize);
                let rows: Vec<usize> = (0..n).map(|i| bits[i * g..(i + 1) * g].iter().filter(|b| **b != 0).count()).collect();
                json!({"shape": [n, g], "ones": bits.iter().filter(|b| **b != 0).count(), "rows": rows})
            }
            _ => Value::Null,
        };
        out.push(json!({"weapon": w, "attachments": atts, "settings": settings, "metric": metric, "runs": runs, "seed": seed,
                        "want_summary": ws, "result": result}));
    }
    out
}

fn group_cases(eng: &Rc<RefCell<Engine>>) -> Vec<Value> {
    let names = eng.borrow().gd.weapon_names();
    let mut out = vec![];
    for w in names {
        for handling in [false, true] {
            let g = slot_groups_for(eng, &w, &Setup::default(), &SLOTS, None, handling).unwrap();
            let groups: Map<String, Value> = SLOTS
                .iter()
                .map(|s| (s.to_string(), Value::Array(g[*s].iter().map(|x| json!({"rep": x.rep, "members": x.members, "no_effect": x.no_effect})).collect())))
                .collect();
            out.push(json!({"weapon": w, "handling": handling, "groups": groups}));
        }
    }
    out
}

/// The searches whose place in the list `pick` takes: (place, case).
fn search_cases(eng: &Rc<RefCell<Engine>>, pick: fn(usize) -> bool) -> Vec<(usize, Value)> {
    // most are smaller than the site's searches (every search there is the full size) so the
    // files are quick to make: the search's logic is the same at any size
    let quick = json!({"exhaustive_max": 300, "max_combos": 300, "runs_search": 80, "runs_final": 500,
                       "keep_per_slot": 3, "refine_starts": 2, "expand_top": 0});
    let standard = json!({"exhaustive_max": 1200, "max_combos": 1200, "runs_search": 150, "runs_final": 1500,
                          "keep_per_slot": 5, "refine_starts": 3, "expand_top": 5});
    let mut cases = vec![
        ("AK12", "accuracy", "quick", json!({})),
        ("REMINGTON 870", "stk_torso", "quick", json!({})),
        ("M4A1", "ttk", "quick", json!({"tiebreak": ["recoil", "handling"], "locked": {"Optics": ""}})),
        ("INTERVENTION", "stk_head", "quick", json!({})),
        ("MP5K", "damage", "quick", json!({"lists": ["combined"], "settings": {"distance": 30, "health": 100, "aiming": false}})),
        ("SL-8", "accuracy", "quick", json!({})),
        ("KS-23M", "stk_limb", "quick", json!({"skip_restricted": true})),
        ("GSH-18", "hits", "quick", json!({"skip_restricted": false, "locked": {"Barrel": "Compensator"}})),
        ("AK12", "accuracy", "standard", json!({})),
        ("AK12", "accuracy", "full", json!({})),
        ("REMINGTON 870", "stk_auto", "full", json!({"lists": ["combined"]})),
    ];
    if eng.borrow().gd.has_weapon("AK12") {
        let rec = scaled_recoil(&eng.borrow().gd, "AK12");
        cases.push(("AK12", "accuracy", "quick", json!({"settings": {"distance": 50, "health": 100, "aiming": true,
            "recoil_overrides": {"AK12": rec}, "stat_overrides": {"AK12": {"firerate": 750, "magsize": 40, "hipfirespread": 0.05}}}})));
    }
    let mut out = vec![];
    for (i, (w, metric, depth, extra)) in cases.into_iter().enumerate() {
        if !pick(i) || !eng.borrow().gd.has_weapon(w) {
            continue;
        }
        let exclude = default_excludes_for(&eng.borrow().gd, w, None);
        let mut req = json!({"weapon": w, "metric": metric, "settings": {"distance": 50, "health": 100, "aiming": true}, "locked": {},
                             "exclude": exclude, "top_n": 10});
        let size = match depth {
            "quick" => quick.clone(),
            "standard" => standard.clone(),
            _ => json!({}),
        };
        for (k, v) in size.as_object().unwrap().iter().chain(extra.as_object().unwrap()) {
            req[k] = v.clone();
        }
        if let Some(b) = req["locked"].get("Barrel").and_then(Value::as_str)
            && !offered(&eng.borrow().gd, w, "Barrel", b)
        {
            req["locked"] = json!({});
        }
        let status = Rc::new(RefCell::new(Status::default()));
        let t = Instant::now();
        let r = block_on(run_search(eng.clone(), &req, &LocalEvaluator(eng.clone()), status.clone()));
        let evaluated = status.borrow().evaluated;
        eprintln!("  search {w} {metric} {depth}: {evaluated} setups, {:.1} s", t.elapsed().as_secs_f64());
        let (error, result) = match r {
            Ok(v) => (Value::Null, v),
            Err(e) => (json!(e), Value::Null),
        };
        out.push((i, json!({"request": req, "error": error, "evaluated": evaluated, "result": result})));
    }
    out
}

// ------------------------------------------------------------------------------ the page's requests
fn api_cases(eng: &mut Engine) -> Vec<Value> {
    let mut reqs: Vec<(&str, Value)> = vec![
        ("/api/stats", json!({"weapon": "AK12", "attachments": {}, "distance": 50, "health": 100, "aiming": true})),
        ("/api/stats", json!({"weapon": "REMINGTON 870", "attachments": {}, "distance": 20, "health": 100, "aiming": false})),
        ("/api/stats", json!({"weapon": "INTERVENTION", "attachments": {}, "distance": 120, "health": 100, "aiming": true})),
        ("/api/simulate", json!({"weapon": "AK12", "attachments": {}, "runs": 300, "return_runs": 1, "settings": {"distance": 50, "seed": 5, "aiming": true}})),
        ("/api/simulate", json!({"weapon": "AK12", "attachments": {"Barrel": "Compensator"}, "runs": 200, "return_runs": 2,
                                 "settings": {"distance": 60, "seed": 6, "aiming": false, "compensation": 50}})),
        ("/api/simulate", json!({"weapon": "M4A1", "attachments": {}, "runs": 1, "track": true, "settings": {"distance": 50, "seed": 7, "compensation": 40}})),
        ("/api/simulate", json!({"weapon": "REMINGTON 870", "attachments": {}, "runs": 100, "settings": {"distance": 15, "seed": 8}})),
        ("/api/simulate", json!({"weapon": "M16A3", "attachments": {}, "runs": 1, "track": true,
                                 "settings": {"distance": 50, "seed": 9, "trigger_holds": [[0, 0.3], [0.5, null]], "track_end": 2}})),
        ("/api/oneshot_info", json!({"weapon": "REMINGTON 870", "attachments": {}})),
        ("/api/attachment_groups", json!({"weapon": "AK12"})),
        ("/api/attachment_groups", json!({"weapon": "AK12", "locked": {"Barrel": "Compensator", "Optics": ""}})),
        ("/api/attachment_groups", json!({"weapon": "REMINGTON 870", "locked": {"Other": null}})),
        ("/api/attachment_groups", json!({"weapon": "MP5K", "locked": {"Underbarrel": "Vertical Grip", "Ammo": ""}})),
        ("/api/attachment_groups", json!({"weapon": "NTW-20", "locked": {}})),
    ];
    let names = eng.gd.weapon_names();
    for w in &names {
        reqs.push(("/api/weapon", json!({"name": w})));
    }
    // the 3D view: bare, and every slot filled two different ways (options picked round-robin)
    for (i, w) in names.iter().enumerate() {
        let opts = eng.gd.attachment_options(w);
        reqs.push(("/api/model", json!({"weapon": w, "attachments": {}})));
        for k in 0..2 {
            let mut atts = Map::new();
            for (j, s) in SLOTS.iter().enumerate() {
                if let Some(Value::Array(o)) = opts.get(*s)
                    && !o.is_empty()
                {
                    atts.insert(s.to_string(), o[(i * 7 + k * 3 + j) % o.len()]["name"].clone());
                }
            }
            reqs.push(("/api/model", json!({"weapon": w, "attachments": atts})));
        }
    }
    let mut out = vec![];
    for (path, body) in reqs {
        let w = body.get("weapon").or(body.get("name")).and_then(Value::as_str).unwrap_or("");
        if !eng.gd.has_weapon(w) {
            continue;
        }
        let (code, result) = answer(eng, path, &body);
        out.push(json!({"path": path, "body": body, "code": code, "result": result}));
    }
    out
}

const STAT_TEXT: &str = r#"-- a stats export someone changed by hand
gunData.magsize = 45
gunData.firerate = {600, 900}
gunData.firemodes = {"BINARY", 2, true}
gunData.mainoffset = CFrame.new(0.5, -1, -1.2) * CFrame.Angles(math.rad(5), 0, 0)
gunData.aimoffset = cf(0.1, 0.2, 0.3, 1, 0, 0, 0, 1, 0, 0, 0, 1) + v3(1, 1, 1)
gunData.foo = v3(1, 2)
gunData["bar"] = {a = 1; [2] = "x", [3.7] = true}
gunData.multhead = 1/0
gunData.walkspeed = 0x10
gunData.spread = .5e1
--[[ a block
comment ]]
gunData.name = "x"
gunData.damageGraph = {{damage = 40, distance = 0}, {distance = 100, damage = 30}}
gunData.zoom = -math.huge
gunData.aimspeed = foo
gunData.hipfirespread = (0.1 + 0.2) * 2
gunData.sparerounds = 1e999
gunData.crosssize = 'single'
gunData.color = Color3.fromRGB(255, 128, 0)
gunData.str = [[long
string]]
gunData.esc = "a\"b\n"
gunData.list = {1, 2.5, "three", false}
gunData.nested = {inner = {deep = {1, 2}}, [1] = 5}
gunData.empty = {}
gunData.neg = -(-3)
gunData.recoil = {}
gunData.multtorso = 2 - 0.5 * 2
gunData.firecap = 1e3
"#;

/// The Recoil and Gun stats tabs for every gun (their text forms both ways, the blank gun), and
/// the page's requests on edited guns. Every case carries its edits in its settings.
fn editor_cases(eng: &mut Engine) -> Vec<Value> {
    let mut reqs: Vec<(String, Value, String)> = vec![];
    let mut add = |path: &str, body: Value, note: &str, settings: Value| {
        let mut b = body;
        b["settings"] = if settings.is_null() { json!({}) } else { settings };
        reqs.push((path.to_string(), b, note.to_string()));
    };
    let names = eng.gd.weapon_names();
    for w in &names {
        add("/api/gunstats", json!({"weapon": w, "attachments": {}}), "", Value::Null);
        add("/api/gunstats/lua", json!({"weapon": w}), "", Value::Null);
        let text = recoilsim_core::statlua::to_lua(&eng.gd, None, w, None).0;
        add("/api/gunstats/parse", json!({"weapon": w, "text": text}), "round trip", Value::Null);
        add("/api/gunstats/blank", json!({"weapon": w}), "", Value::Null);
        add("/api/recoil", json!({"weapon": w}), "", Value::Null);
        let rec = base_recoil(&eng.gd, w);
        add("/api/recoil/lua", json!({"recoil": rec}), w, Value::Null);
        let lua = recoil_to_lua(&sanitize_recoil(&rec).unwrap_or(rec.clone()));
        add("/api/recoil/parse", json!({"text": lua}), w, Value::Null);
    }
    for (i, w) in names.iter().enumerate() {
        let opts = eng.gd.attachment_options(w);
        let mut atts = Map::new();
        for (j, s) in SLOTS.iter().enumerate() {
            if let Some(Value::Array(o)) = opts.get(*s)
                && !o.is_empty()
            {
                atts.insert(s.to_string(), o[(i * 5 + j) % o.len()]["name"].clone());
            }
        }
        add("/api/gunstats", json!({"weapon": w, "attachments": atts}), "attachments", Value::Null);
    }
    let parse_texts: [(&str, &str); 8] = [
        ("empty", ""),
        ("recoil only", "gunData.recoil = {camera = {}}"),
        ("nothing", "local x = 5\nprint(x)"),
        ("mixed", STAT_TEXT),
        ("unterminated", "gunData.magsize = 30\ngunData.description = \"oops\ngunData.firerate = 700"),
        ("bad table", "gunData.firemodes = {true 3}\ngunData.magsize = 31"),
        ("dup", "gunData.magsize = 10\ngunData.magsize = 20\ngunData.magsize = ("),
        ("limits", "gunData.firerate = 0\ngunData.magsize = 30.6\ngunData.pelletcount = 200\ngunData.multlimb = 1"),
    ];
    for w in ["AK12", "M4A1", "REMINGTON 870", "INTERVENTION", "MP5K", "NTW-20"] {
        if !eng.gd.has_weapon(w) {
            continue;
        }
        let mut anims: Vec<String> = eng.gd.raw_weapons[w].get("anims").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
        anims.sort();
        let rec = scaled_recoil(&eng.gd, w);
        let cf = json!({"__cf": [0.5, -1, -1.2, 2, 0, 0, 0, 1, 0, 0, 0, 1]});
        let mut stats = json!({"firerate": 750, "magsize": 40, "hipfirespread": 0.05, "multhead": 2.5, "mainoffset": cf,
                               "damageGraph": [{"damage": 50, "distance": 0}, {"damage": 20, "distance": 150}],
                               "firemodes": [true, 3, 1], "walkspeed": 18, "description": "edited", "zoom": 2});
        if let (Some(first), Some(last)) = (anims.first(), anims.last()) {
            stats[format!("@{first}")] = json!(1.75);
            stats[format!("@{last}")] = json!(0.06);
        }
        let blank = Value::Object(recoilsim_core::statlua::blank(&eng.gd, w));
        let both = json!({"recoil_overrides": {w: rec}, "stat_overrides": {w: stats}});
        let bodies = [
            ("/api/gunstats", json!({"attachments": {}})),
            ("/api/gunstats/lua", json!({"extra": {"newthing": 5, "magsize": 9, "bad key": 1}})),
            ("/api/gunstats/blank", json!({})),
            ("/api/weapon", json!({"name": w})),
            ("/api/oneshot_info", json!({"attachments": {}})),
            ("/api/stats", json!({"attachments": {}, "distance": 40, "health": 100, "aiming": true})),
            ("/api/simulate", json!({"attachments": {}, "runs": 150, "return_runs": 1, "settings": {}})),
            ("/api/model", json!({"attachments": {}})),
        ];
        for (path, body) in bodies {
            let mut b = json!({"weapon": w});
            for (k, v) in body.as_object().unwrap() {
                b[k] = v.clone();
            }
            let mut sets = both.clone();
            if path == "/api/simulate" {
                sets["distance"] = json!(40);
                sets["seed"] = json!(11);
            }
            add(path, b.clone(), "edited", sets);
            if ["/api/gunstats", "/api/gunstats/lua", "/api/stats", "/api/weapon"].contains(&path) {
                add(path, b, "blank", json!({"stat_overrides": {w: blank.clone()}}));
            }
        }
        for (name, text) in parse_texts {
            add("/api/gunstats/parse", json!({"weapon": w, "text": text}), name, Value::Null);
        }
        let game_anim = anims.first().map(|a| format!("@{a}")).unwrap_or_else(|| "@reload".into());
        let checks: Vec<(String, Value)> = vec![
            ("firerate".into(), json!(0)), ("firerate".into(), json!("abc")), ("firerate".into(), json!([600, 800])),
            ("magsize".into(), json!(30.6)),
            ("damageGraph".into(), json!([{"damage": 30, "distance": 50}, {"damage": 40, "distance": 0}])),
            ("damageGraph".into(), json!([])), ("damageGraph".into(), json!([5])),
            ("firemodes".into(), json!([true, 3, "BURST"])), ("firemodes".into(), json!([0])),
            (game_anim.clone(), json!(0.01)), (game_anim, json!(2)), ("suppression".into(), json!(1)), ("suppression".into(), json!(true)),
            ("mainoffset".into(), json!({"__cf": vec![0; 12]})), ("mainoffset".into(), json!(5)), ("description".into(), json!("x".repeat(130))),
            ("magsize".into(), Value::Null), ("pelletcount".into(), Value::Null), ("unknownkey".into(), json!(5)), ("chamber".into(), json!(true)),
            ("aimspeed".into(), json!(0.001)), ("zoom".into(), json!(1e9)), ("multhead".into(), json!(true)), ("firerate".into(), json!(600.0)),
        ];
        for (key, value) in checks {
            let note: String = format!("{key}={value}").chars().take(60).collect();
            add("/api/gunstats/check", json!({"weapon": w, "key": key, "value": value}), &note, Value::Null);
        }
    }
    add("/api/recoil/parse", json!({"text": ""}), "empty", Value::Null);
    add("/api/recoil/parse", json!({"text": "gunData.recoil.camera = {x = {{1, 2, 3, 4}}}"}), "partial", Value::Null);
    add("/api/recoil/lua", json!({"recoil": {"camera": {"x": [[1, 2, 3]]}}}), "short layer", Value::Null);
    add("/api/recoil/lua", json!({"recoil": {"camera": {"x": "no"}}}), "not a list", Value::Null);
    add("/api/recoil/lua", json!({"recoil": [1]}), "not a table", Value::Null);
    add("/api/recoil/lua", json!({"recoil": {"cameraRecovery": {"y": {"layers": [[1, 2]], "delay": 0.25}}}}), "recovery only", Value::Null);
    let mut out = vec![];
    for (path, body, note) in reqs {
        let (code, result) = answer(eng, &path, &body);
        out.push(json!({"path": path, "body": body, "note": note, "code": code, "result": result}));
    }
    out
}

// ------------------------------------------------------------------------------ exports and sheets
/// JSON as the page reads it back (JSON.parse): integers past 2^53 arrive as floats.
fn as_page_reads(v: &Value) -> Value {
    match v {
        Value::Number(n) if !n.is_f64() => {
            let f = n.as_f64().unwrap();
            if f.abs() >= 9_007_199_254_740_992.0 { json!(f) } else { v.clone() }
        }
        Value::Array(a) => Value::Array(a.iter().map(as_page_reads).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), as_page_reads(x))).collect()),
        _ => v.clone(),
    }
}

fn export_cases(eng: &Rc<RefCell<Engine>>) -> Vec<Value> {
    let mut out = vec![];
    let empty = Map::new();
    let req = |method: &str, path: &str, q: &Map<String, Value>, body: &[u8]| eng.borrow_mut().request(method, path, q, body);
    let parse = |b: &[u8]| -> Value { serde_json::from_slice(b).unwrap_or(Value::Null) };
    for path in ["/api/catalog", "/api/attachments_all"] {
        let r = req("GET", path, &empty, &[]);
        let mut result = parse(&r.body);
        if path == "/api/catalog" {
            for k in ["source", "sources", "source_locked", "version"] {
                result.as_object_mut().unwrap().remove(k);
            }
        }
        out.push(json!({"kind": "get", "path": path, "code": r.code, "result": result}));
    }
    let names = eng.borrow().gd.weapon_names();
    let q: Map<String, Value> = [("name".to_string(), json!(names[0]))].into_iter().collect();
    let r = req("GET", "/api/weapon", &q, &[]);
    out.push(json!({"kind": "get", "path": "/api/weapon", "q": q, "code": r.code, "result": parse(&r.body)}));
    let mut sheets = vec![];
    for body in [
        json!({}),
        json!({"classes": ["ASSAULT RIFLE", "SHOTGUN"], "distances": [10, 33.3, 80], "health": 150}),
        json!({"groups": ["basics", "stk"], "distances": [0, 120]}),
        json!({"groups": ["damage", "handling", "ballistics", "firing", "ranges"]}),
        json!({"classes": []}),
    ] {
        let r = req("POST", "/api/export/stats", &empty, body.to_string().as_bytes());
        let payload = parse(&r.body);
        sheets.push(as_page_reads(&payload));
        out.push(json!({"kind": "post", "path": "/api/export/stats", "body": body, "code": r.code, "result": payload}));
    }
    let mixed: Value = serde_json::from_str(r#"{"name": "Mixed: [types]?", "columns": [{"name": "Text", "type": "text", "d": null}, {"name": "Pct0", "type": "pct", "d": 0},
        {"name": "Pct", "type": "pct", "d": null}, {"name": "Num", "type": "num", "d": 3}, {"name": "Ms", "type": "ms", "d": 0}, {"name": "Int", "type": "int", "d": null},
        {"name": "Bool", "type": "text", "d": null}],
        "rows": [["a, \"b\"\nc", 0.4567, 0.12345, 1.23456, 1234.5, 7, true], [null, null, 1, 2, 3.0, 1e+20, false],
                 ["<&>", 1, 0.5, 1e-07, 0.1, -3, ""], ["", 0.0, 1.5e+16, 123456789.123, 2.5, 0, null], ["x"]]}"#).unwrap();
    let single = json!({"name": "one", "columns": [{"name": "Only", "type": "text", "d": null}], "rows": [[""], ["v"], [null]]});
    let mut mixed2 = mixed.clone();
    mixed2["name"] = json!("mixed: [types]?");
    for body in [
        json!({"format": "csv", "name": "gun stats/2026", "sheets": [sheets[1]]}),
        json!({"format": "xlsx", "name": "every gun", "sheets": [sheets[0], sheets[1], sheets[1]]}),
        json!({"format": "csv", "sheets": [mixed]}),
        json!({"format": "xlsx", "name": "mixed", "sheets": [mixed, single, mixed2]}),
        json!({"format": "csv", "name": "!!!", "sheets": [single]}),
        json!({"format": "xlsx", "sheets": []}),
        json!({"format": "csv", "sheets": []}),
    ] {
        let r = req("POST", "/api/export/file", &empty, body.to_string().as_bytes());
        let mut case = json!({"kind": "file", "body": body, "code": r.code});
        if r.code == 200 {
            case["ctype"] = json!(r.ctype);
            case["headers"] = Value::Object(r.extra.clone());
            case["result"] = if body["format"] == "csv" {
                json!(String::from_utf8(r.body.clone()).unwrap())
            } else {
                let z = recoilsim_core::sheets::Zip::open(&r.body).unwrap();
                Value::Object(z.names().into_iter().map(|n| (n.clone(), json!(String::from_utf8(z.read(&n).unwrap()).unwrap()))).collect())
            };
            // and the file read back in
            let base = body.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("recoilsim");
            let name = format!("{base}.{}", body["format"].as_str().unwrap());
            let q: Map<String, Value> = [("name".to_string(), json!(name))].into_iter().collect();
            let back = req("POST", "/api/import_sheet", &q, &r.body);
            out.push(json!({"kind": "import", "q": q, "raw": b64(&r.body), "code": back.code, "result": parse(&back.body)}));
        } else {
            case["result"] = parse(&r.body);
        }
        out.push(case);
    }
    let texts: Vec<(&str, Vec<u8>)> = vec![
        ("plain.csv", b"Gun,Damage,Hit rate,Note\r\nAK12,33.5,45.2%,fine\r\nM4A1,30,40%,\r\n\r\nMP5K,22.25,12.5%,\"quoted, comma\"\r\n".to_vec()),
        ("tabs.tsv", "\u{feff}Name\tKills\tRatio\nA\t1\t0.5\nB\t2\t1e3\nC\t\t.25\n".as_bytes().to_vec()),
        ("semi.txt", b"a;b;c\n1;2;3\n4;x;6\n".to_vec()),
        ("quotes.csv", b"h1,h2\n\"multi\nline\",\"say \"\"hi\"\"\"\n\"open,\"x\n\"tail\"y,z\n".to_vec()),
        ("ragged.CSV", b"x,y\n1\n2,3,4,5\n,,\n".to_vec()),
        ("unterminated.csv", b"a,b\n1,\"never closed\n".to_vec()),
        ("empty.csv", b"\n\n  \n".to_vec()),
        ("only header.csv", b"just,a,header\n".to_vec()),
        ("cr.csv", b"a,b\r1,2\r".to_vec()),
        ("signs.csv", b"n,p\n+5,-1.50%\n-0.5,+2%\n1E5,3.%\n".to_vec()),
        // an .xlsx as Excel writes it (shared strings, booleans, a formula, rich text, a prefixed namespace)
        ("by hand.xlsx", std::fs::read(root().join("crates/recoilsim-core/tests/data/by_hand.xlsx")).expect("tests/data/by_hand.xlsx")),
        ("junk.xlsx", b"PK\x03\x04 not really a zip".to_vec()),
    ];
    for (name, raw) in texts {
        let q: Map<String, Value> = [("name".to_string(), json!(name))].into_iter().collect();
        let r = req("POST", "/api/import_sheet", &q, &raw);
        out.push(json!({"kind": "import", "q": q, "raw": b64(&raw), "code": r.code, "result": parse(&r.body)}));
    }
    // every-gun jobs on a few guns, with small searches
    let guns: Vec<&str> = ["AK12", "REMINGTON 870", "M4A1", "INTERVENTION", "MP5K"].into_iter().filter(|w| eng.borrow().gd.has_weapon(w)).collect();
    let sizes = json!({"exhaustive_max": 150, "max_combos": 150, "runs_search": 60, "runs_final": 200, "beam": 4, "polish_rounds": 1});
    for mut body in [
        json!({"kind": "stats", "weapons": guns, "runs": 60, "settings": {"distance": 40, "health": 100}, "firemode_pref": "semi"}),
        json!({"kind": "stats", "weapons": &guns[..2], "runs": 5, "classes": ["SHOTGUN"], "groups": ["basics"], "distances": [5, 25]}),
        json!({"kind": "best", "weapons": &guns[..3], "metric": "accuracy", "lists": ["combined", "spread"], "per_gun": 2,
               "settings": {"distance": 50}, "locks": {"Optics": "", "Ammo": "Hollow Point"}}),
        json!({"kind": "best", "weapons": &guns[..2], "metric": "stk_auto", "lists": ["combined"], "per_gun": 1, "settings": {"distance": 30}}),
        json!({"kind": "best", "weapons": &guns[1..3], "metric": "ttk", "per_gun": 1, "lists": ["climb"], "shotguns": "metric",
               "exclude_tokens": ["", "Compensator"], "settings": {"distance": 60, "aiming": false}}),
    ] {
        body["search_sizes"] = sizes.clone();
        let st = Rc::new(RefCell::new(BatchState::default()));
        block_on(run_batch(eng.clone(), &body, &LocalEvaluator(eng.clone()), st.clone()));
        let s = st.borrow().status(true);
        let result: Map<String, Value> = ["error", "guns_done", "guns_total", "rows", "table"].iter().map(|k| (k.to_string(), s[*k].clone())).collect();
        out.push(json!({"kind": "batch", "body": body, "result": result}));
    }
    out
}

// ------------------------------------------------------------------------------ the recoil designer
fn recoil_cases(eng: &mut Engine) -> Vec<Value> {
    let mut pick: Vec<String> = ["AK12", "M4A1", "REMINGTON 870", "MP5K", "INTERVENTION", "M60"].iter().filter(|w| eng.gd.has_weapon(w)).map(|w| w.to_string()).collect();
    if pick.is_empty() {
        pick = eng.gd.weapon_names().into_iter().take(4).collect();
    }
    let gun = pick[0].clone();
    let mut out = vec![];
    let mut ask = |eng: &mut Engine, path: &str, body: Value, note: &str| -> Value {
        let t = Instant::now();
        let (code, result) = answer(eng, path, &body);
        out.push(json!({"path": path, "body": body, "note": note, "code": code, "result": result, "seconds": (t.elapsed().as_secs_f64() * 1000.0).round() / 1000.0}));
        result
    };
    for w in &pick {
        for aiming in [true, false] {
            ask(eng, "/api/recoil/path", json!({"weapon": w, "aiming": aiming, "distance": 50, "sigma": true, "track": true, "runs": 40}), "own");
        }
    }
    let base = answer(eng, "/api/recoil", &json!({"weapon": gun})).1["recoil"].clone();
    ask(eng, "/api/recoil/path", json!({"weapon": gun, "recoil": base, "shots": 12, "distance": 0.2, "fps": 144, "trigger_rpm": 400}), "short, close, slow");
    ask(eng, "/api/recoil/path", json!({"weapon": gun, "shots": "500", "firemode_index": 1, "controller": true, "runs": "3", "sigma": 1}), "clamped");
    let mut edited = base.clone();
    edited["aimCameraBody"]["x"] = json!([[0.6, 30, 1.2, 0.3], [2.0, 4.0, 0.4, 0.1]]);
    edited["aimCameraBodyRecovery"]["x"] = json!({"layers": [[0.85, 15]], "delay": 0.12});
    ask(eng, "/api/recoil/path", json!({"weapon": gun, "recoil": edited, "sigma": true, "track": true}), "edited");
    ask(eng, "/api/recoil/path", json!({"weapon": gun, "recoil": {"aimCameraBody": "nope"}}), "bad recoil");
    let climb: Vec<Value> = std::iter::once(json!([0, 0])).chain((1..15).map(|i| json!([0.05 * f64::from(i), 0.4 * f64::from(i)]))).collect();
    let zig: Vec<Value> = std::iter::once(json!([0, 0])).chain((1..12).map(|i| json!([if i % 4 < 2 { 0.6 } else { -0.6 }, 0.3 * f64::from(i)]))).collect();
    let third = pick.get(2).cloned().unwrap_or(gun.clone());
    let fits = [
        (json!({"points": climb}), "auto"),
        (json!({"points": climb, "feel": "smooth", "layers": 2}), "smooth, 2 layers"),
        (json!({"points": climb, "variance": 0.3}), "variance"),
        (json!({"points": zig, "feel": "free", "layers": "3", "smooth": 1.2}), "zig-zag, free"),
        (json!({"points": [null, [0, 0.5], null, [0.2, 1.4], null, null, [0.1, 2.5], null], "weights": [1, 2, null, 0.5]}), "free shots"),
        (json!({"points": &climb[..10], "spread": [null, [0.05, 0.05], null, [0.2, 0.1], null, null, null, null, null, [0.4, 0.3]], "layers": 1,
                "recovery": {"damping": 1.2, "speed": 30, "delay": 0.2, "snap": null}}), "spread rings, snap off"),
        (json!({"points": &climb[..8], "locked": {"x": [[0.5, 40, 0.8, 0.1, 0.85, 15]], "y": [[0.5, 40, 0.1]]}, "recovery": {"snap": 0}}), "locked"),
        (json!({"points": &climb[..8], "springs": {"x": [[0.8, 22, 0.85, 15], [2.3, 3.6]], "y": [[1.0, 12, 1.0, 12]]}, "variance": 0.2}), "refit springs"),
        (json!({"points": &climb[..6], "aiming": false, "weapon": third, "recovery": {"delay": 0, "snap": 1.5}}), "hip"),
        (json!({"points": [[0, 0]]}), "one shot"),
        (json!({"points": [[0, 0], null, null]}), "one placed"),
    ];
    for (extra, note) in fits {
        let mut body = json!({"weapon": gun, "aiming": true, "distance": 50, "fps": 60});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        ask(eng, "/api/recoil/fit", body, note);
    }
    out
}

/// One data set's golden files, its parts side by side (each thread loads its own game data).
fn one_source(src: &'static str, dir: &'static str) {
    if load(dir, false).is_none() {
        eprintln!("no {src} data, skipped");
        return;
    }
    let parts: [fn(&'static str, &'static str); 5] = [
        |src, dir| {
            let t = Instant::now();
            let sims = sim_cases(&mut load(dir, true).unwrap());
            write_gz(&format!("sim_{src}.json.gz"), &json!({"source": src, "cases": sims}));
            let comp = compile_cases(&mut load(dir, false).unwrap());
            write_gz(&format!("compile_{src}.json.gz"), &json!({"source": src, "cases": comp}));
            eprintln!("{src}: {} simulations, {} gun + attachment pairs ({:.1} s)", sims.len(), comp.len(), t.elapsed().as_secs_f64());
        },
        |src, dir| {
            let t = Instant::now();
            let ev = eval_cases(&mut Engine::new(load(dir, true).unwrap()));
            write_gz(&format!("eval_{src}.json.gz"), &json!({"source": src, "cases": ev}));
            let gr = group_cases(&Rc::new(RefCell::new(Engine::new(load(dir, true).unwrap()))));
            write_gz(&format!("groups_{src}.json.gz"), &json!({"source": src, "cases": gr}));
            eprintln!("{src}: {} evaluations, {} option groupings ({:.1} s)", ev.len(), gr.len(), t.elapsed().as_secs_f64());
        },
        |src, dir| {
            let t = Instant::now();
            // the longest (the REMINGTON 870's full search, 10th) on a thread of its own
            let picks: [fn(usize) -> bool; 2] = [|i| i == 10, |i| i != 10];
            let mut se: Vec<(usize, Value)> = std::thread::scope(|sc| {
                let hs: Vec<_> = picks.map(|p| sc.spawn(move || search_cases(&Rc::new(RefCell::new(Engine::new(load(dir, true).unwrap()))), p))).into();
                hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            se.sort_by_key(|x| x.0);
            let se: Vec<Value> = se.into_iter().map(|x| x.1).collect();
            write_gz(&format!("search_{src}.json.gz"), &json!({"source": src, "cases": se}));
            eprintln!("{src}: {} searches ({:.1} s)", se.len(), t.elapsed().as_secs_f64());
        },
        |src, dir| {
            let t = Instant::now();
            let ap = api_cases(&mut Engine::new(load(dir, true).unwrap()));
            write_gz(&format!("api_{src}.json.gz"), &json!({"source": src, "cases": ap}));
            let ed = editor_cases(&mut Engine::new(load(dir, true).unwrap()));
            write_gz(&format!("editor_{src}.json.gz"), &json!({"source": src, "cases": ed}));
            let ex = export_cases(&Rc::new(RefCell::new(Engine::new(load(dir, true).unwrap()))));
            write_gz(&format!("export_{src}.json.gz"), &json!({"source": src, "cases": ex}));
            let rc = recoil_cases(&mut Engine::new(load(dir, true).unwrap()));
            write_gz(&format!("recoil_{src}.json.gz"), &json!({"source": src, "cases": rc}));
            eprintln!("{src}: {} page requests, {} editor, {} export, {} designer ({:.1} s)", ap.len(), ed.len(), ex.len(), rc.len(), t.elapsed().as_secs_f64());
        },
        |src, dir| {
            let t = Instant::now();
            let kp = recoilsim_core::killprofiles::build(&mut load(dir, true).unwrap(), src);
            let secs = t.elapsed().as_secs_f64();
            write_gz(&format!("kill_{src}.json.gz"), &json!({"source": src, "seconds": (secs * 10.0).round() / 10.0, "profiles": kp}));
            eprintln!("{src}: kill tables ({secs:.1} s)");
        },
    ];
    std::thread::scope(|sc| {
        for part in parts {
            sc.spawn(move || part(src, dir));
        }
    });
}

fn main() {
    let t0 = Instant::now();
    std::fs::create_dir_all(root().join("crates/golden")).unwrap();
    // the two data sets side by side (each thread loads its own)
    std::thread::scope(|sc| {
        for (src, dir) in [("prod", "data"), ("test", "data/test")] {
            sc.spawn(move || one_source(src, dir));
        }
    });
    if let (Some(old), Some(new)) = (load("data", false), load("data/test", false)) {
        let t = Instant::now();
        let ch = recoilsim_core::diff::changelog(old, new);
        let secs = t.elapsed().as_secs_f64();
        write_gz("diff.json.gz", &json!({"seconds": (secs * 10.0).round() / 10.0, "changelog": ch}));
        eprintln!("changelog ({secs:.1} s)");
    }
    let meta = json!({"engine": fnv(&engine_files()), "data": fnv(&data_files()),
                      "note": "made by `cargo run --release -p recoilsim-core --example golden`"});
    std::fs::write(root().join("crates/golden/meta.json"), serde_json::to_string_pretty(&meta).unwrap() + "\n").unwrap();
    let _ = std::fs::remove_file(root().join("crates/golden/engine_hash.txt"));
    eprintln!("golden files written in {:.1} s", t0.elapsed().as_secs_f64());
}
