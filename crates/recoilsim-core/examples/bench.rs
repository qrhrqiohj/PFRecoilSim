//! Times the engine, part by part, natively:
//!
//!     cargo run -p recoilsim-core --release --example bench [-- [--quick] [out.json]]
//!
//! Loading, compiling, simulating, the search's scoring of one setup (every kind of goal), whole
//! searches (one thread, and every core as the page's helper workers do), the Kill ranges tables,
//! the changelog, every-gun exports, the recoil designer and the page's requests. Each small step is
//! the median of many runs. `--quick` leaves out the whole searches. With a file name the times
//! are written there too (JSON, milliseconds), to compare two versions of the engine.
use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Instant;

use recoilsim_core::api::Engine;
use recoilsim_core::batch::default_excludes_for;
use recoilsim_core::evaluate::evaluate;
use recoilsim_core::gamedata::{GameData, SLOTS};
use recoilsim_core::plan::SimSettings;
use recoilsim_core::search::{BoxFut, EvalOut, Evaluator, LocalEvaluator, Status, block_on, run_search};
use recoilsim_core::simulate::simulate;
use serde_json::{Map, Value, json};

fn gz(path: &str) -> Value {
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut s).unwrap();
    serde_json::from_str(&s).unwrap()
}

fn load() -> GameData {
    GameData::from_json(gz("data/game_data.json.gz"), Some(gz("data/models.json.gz"))).unwrap()
}

struct Out {
    rows: Vec<(String, f64)>,
}

impl Out {
    fn put(&mut self, name: &str, ms: f64, note: &str) {
        println!("  {name:<46} {:>10.3} ms  {note}", ms);
        self.rows.push((name.to_string(), ms));
    }
}

/// The median of `reps` runs of f, in ms.
fn median(reps: usize, mut f: impl FnMut(usize)) -> f64 {
    let mut t: Vec<f64> = (0..reps)
        .map(|i| {
            let s = Instant::now();
            f(i);
            s.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    t.sort_by(f64::total_cmp);
    t[reps / 2]
}

type Job = (usize, Value, mpsc::Sender<(usize, Result<(Value, Option<Vec<u8>>), String>)>);

/// Helper threads scoring setups, one engine each (the page's helper workers).
struct Pool(Vec<mpsc::Sender<Job>>);

impl Pool {
    fn new(n: usize) -> Pool {
        let (ready_tx, ready_rx) = mpsc::channel();
        let txs = (0..n)
            .map(|_| {
                let (tx, rx) = mpsc::channel::<Job>();
                let ready = ready_tx.clone();
                std::thread::spawn(move || {
                    let mut eng = Engine::new(load());
                    ready.send(()).unwrap();
                    for (i, a, back) in rx {
                        let _ = back.send((i, eng.eval_task(&a).map_err(|e| e.msg)));
                    }
                });
                tx
            })
            .collect();
        for _ in 0..n {
            ready_rx.recv().unwrap();
        }
        Pool(txs)
    }
}

impl Evaluator for Pool {
    fn eval<'a>(&'a self, args: Vec<Value>, status: Rc<RefCell<Status>>) -> BoxFut<'a, Result<Vec<EvalOut>, String>> {
        let (tx, rx) = mpsc::channel();
        let n = args.len();
        for (i, a) in args.into_iter().enumerate() {
            self.0[i % self.0.len()].send((i, a, tx.clone())).unwrap();
        }
        drop(tx);
        let mut got: Vec<Option<Result<(Value, Option<Vec<u8>>), String>>> = (0..n).map(|_| None).collect();
        for (i, r) in rx {
            got[i] = Some(r);
            status.borrow_mut().item_done();
        }
        let r = got
            .into_iter()
            .map(|r| {
                let (j, k) = r.unwrap()?;
                EvalOut::from_json(&j, k.as_deref())
            })
            .collect();
        Box::pin(std::future::ready(r))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|a| a == "--quick");
    let out_file = args.iter().find(|a| !a.starts_with("--")).cloned();
    let mut o = Out { rows: vec![] };

    println!("loading and compiling");
    o.put("load game data + models", median(5, |_| drop(std::hint::black_box(load()))), "");
    let mut gd = load();
    let names = gd.weapon_names();
    let t = Instant::now();
    for w in &names {
        std::hint::black_box(gd.compile(w, &vec![]));
    }
    let n_guns = names.len();
    o.put("compile every bare gun (total)", t.elapsed().as_secs_f64() * 1e3, &format!("{n_guns} guns"));
    let mut pairs = vec![];
    for w in &names {
        for slot in SLOTS {
            for a in gd.slot_attachments(w, slot) {
                pairs.push((w.clone(), slot.to_string(), a));
            }
        }
    }
    let mut fresh = load();
    let t = Instant::now();
    for (w, s, a) in &pairs {
        std::hint::black_box(fresh.compile(w, &vec![(s.clone(), a.clone())]));
    }
    o.put("compile one setup (with pose), each", t.elapsed().as_secs_f64() * 1e3 / pairs.len() as f64, &format!("over {} gun + attachment pairs", pairs.len()));

    println!("simulating (seeded, no drop)");
    for w in ["AK12", "M4A1", "REMINGTON 870", "INTERVENTION"] {
        let cfg = gd.compile(w, &vec![]).unwrap();
        for runs in [200, 3000] {
            let st = SimSettings { runs, seed: Some(vec![1]), gravity: false, ..SimSettings::default() };
            let ms = median(if runs > 1000 { 9 } else { 41 }, |_| drop(std::hint::black_box(simulate(&cfg, &st))));
            o.put(&format!("simulate {w} {runs} runs"), ms, "");
        }
    }

    println!("scoring one setup (as the search does; compiled setup cached)");
    let evals: [(&str, &str, Value, usize, bool); 16] = [
        ("AK12", "accuracy", json!({}), 200, false),
        ("AK12", "ttk", json!({}), 200, false),
        ("AK12", "damage", json!({}), 200, false),
        ("AK12", "dps", json!({}), 200, false),
        ("AK12", "headshots", json!({}), 200, false),
        ("AK12", "hits", json!({}), 200, false),
        ("AK12", "stk_head", json!({}), 200, false),
        ("M4A1", "ttk", json!({}), 200, false),
        ("INTERVENTION", "stk_torso", json!({}), 200, false),
        ("REMINGTON 870", "stk_torso", json!({}), 200, false),
        ("REMINGTON 870", "stk_auto", json!({}), 200, false),
        ("REMINGTON 870", "stk_auto", json!({"distance": 30, "oneshot_chance": 50}), 200, false),
        ("KS-23M", "stk_limb", json!({}), 200, false),
        // a search's final scoring: more runs and the summary
        ("AK12", "accuracy", json!({}), 3000, true),
        ("REMINGTON 870", "stk_torso", json!({}), 3000, true),
        ("REMINGTON 870", "stk_auto", json!({}), 3000, true),
    ];
    for (w, metric, settings, runs, summary) in evals {
        let s: Map<String, Value> = settings.as_object().unwrap().clone();
        let reps = if runs > 1000 { 9 } else { 41 };
        let ms = median(reps, |i| drop(std::hint::black_box(evaluate(&mut gd, w, &vec![], &s, metric, runs, Some(vec![i as u32]), summary).unwrap())));
        let extra = if s.is_empty() { String::new() } else { format!(" {}", Value::Object(s.clone())) };
        o.put(&format!("score {w} {metric} {runs} runs{}", if summary { " + summary" } else { "" }), ms, &extra);
    }
    // a setup the search hasn't seen: compiled first (the search's real case)
    let mut eng = Engine::new(load());
    let ak = pairs.iter().filter(|p| p.0 == "AK12").cloned().collect::<Vec<_>>();
    let t = Instant::now();
    for (i, (w, s, a)) in ak.iter().enumerate() {
        let args = json!([w, {s: a}, {}, "accuracy", 200, i, false]);
        std::hint::black_box(eng.eval_task(&args).unwrap());
    }
    o.put("eval_task AK12 accuracy, new setup each", t.elapsed().as_secs_f64() * 1e3 / ak.len() as f64, &format!("{} setups (compile + score + JSON)", ak.len()));

    if !quick {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let pool = Pool::new(threads);
        println!("whole searches (the site's sizes), on 1 thread and on {threads}");
        for (w, metric) in [("AK12", "accuracy"), ("M4A1", "ttk"), ("INTERVENTION", "stk_head"), ("REMINGTON 870", "stk_torso"), ("REMINGTON 870", "stk_auto"), ("KS-23M", "stk_limb")] {
            let exclude = default_excludes_for(&gd, w, None);
            let req = json!({"weapon": w, "metric": metric, "settings": {"distance": 50, "health": 100, "aiming": true},
                             "locked": {}, "exclude": exclude, "top_n": 10});
            for (label, many) in [("1 thread", false), ("all threads", true)] {
                let eng = Rc::new(RefCell::new(Engine::new(load())));
                let status = Rc::new(RefCell::new(Status::default()));
                let t = Instant::now();
                if many {
                    block_on(run_search(eng, &req, &pool, status.clone())).unwrap();
                } else {
                    block_on(run_search(eng.clone(), &req, &LocalEvaluator(eng), status.clone())).unwrap();
                }
                let n = status.borrow().evaluated;
                o.put(&format!("search {w} {metric}, {label}"), t.elapsed().as_secs_f64() * 1e3, &format!("{n} setups"));
            }
        }
    }

    println!("whole pages");
    let t = Instant::now();
    std::hint::black_box(recoilsim_core::killprofiles::build(&mut load(), "prod"));
    o.put("Kill ranges tables, every gun (prod)", t.elapsed().as_secs_f64() * 1e3, "");
    let raw = |d: &str| GameData::from_json(gz(&format!("{d}/game_data.json.gz")), None).unwrap();
    if std::path::Path::new("data/test/game_data.json.gz").exists() {
        let (a, b) = (raw("data"), raw("data/test"));
        let t = Instant::now();
        std::hint::black_box(recoilsim_core::diff::changelog(a, b));
        o.put("changelog live -> test place", t.elapsed().as_secs_f64() * 1e3, "");
    }
    let mut eng = Engine::new(load());
    let empty = Map::new();
    let t = Instant::now();
    let r = eng.request("POST", "/api/export/stats", &empty, b"{}");
    assert_eq!(r.code, 200);
    o.put("every-gun stats sheet (/api/export/stats)", t.elapsed().as_secs_f64() * 1e3, "");
    let mut req = |path: &str, body: Value, reps: usize| median(reps, |_| assert_eq!(eng.request("POST", path, &empty, body.to_string().as_bytes()).code, 200));
    o.put("/api/stats AK12", req("/api/stats", json!({"weapon": "AK12", "attachments": {}, "distance": 50, "health": 100, "aiming": true}), 21), "");
    o.put("/api/simulate AK12 300 runs", req("/api/simulate", json!({"weapon": "AK12", "attachments": {}, "runs": 300, "return_runs": 1, "settings": {"distance": 50}}), 21), "");
    o.put("/api/oneshot_info REMINGTON 870", req("/api/oneshot_info", json!({"weapon": "REMINGTON 870", "attachments": {}}), 21), "");
    o.put("/api/attachment_groups AK12", req("/api/attachment_groups", json!({"weapon": "AK12"}), 5), "");
    o.put("/api/weapon AK12", req("/api/weapon", json!({"name": "AK12"}), 21), "");
    o.put("/api/model AK12", req("/api/model", json!({"weapon": "AK12", "attachments": {}}), 21), "");
    o.put("/api/recoil/path AK12 (40 runs, sigma)", req("/api/recoil/path", json!({"weapon": "AK12", "aiming": true, "distance": 50, "sigma": true, "track": true, "runs": 40}), 11), "");
    let climb: Vec<Value> = std::iter::once(json!([0, 0])).chain((1..15).map(|i| json!([0.05 * f64::from(i), 0.4 * f64::from(i)]))).collect();
    o.put("/api/recoil/fit AK12 (auto)", req("/api/recoil/fit", json!({"weapon": "AK12", "aiming": true, "distance": 50, "fps": 60, "points": climb}), 3), "");

    if let Some(f) = out_file {
        let m: Map<String, Value> = o.rows.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        std::fs::write(&f, serde_json::to_string_pretty(&Value::Object(m)).unwrap()).unwrap();
        println!("written to {f}");
    }
}
