//! Runs a best-setup search natively on every core (one engine per thread), as the page would:
//!   cargo run -p recoilsim-core --release --example searchcli -- <weapon> <metric> [exhaustive_max] [data dir]
//! Prints the time, how many setups were simulated, and the top of the "combined" list.
use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Instant;

use recoilsim_core::api::Engine;
use recoilsim_core::batch::default_excludes_for;
use recoilsim_core::gamedata::GameData;
use recoilsim_core::search::{BoxFut, EvalOut, Evaluator, Status, block_on, run_search};
use serde_json::{Value, json};

fn gz(path: &str) -> Value {
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut s).unwrap();
    serde_json::from_str(&s).unwrap()
}

type Job = (usize, Value, mpsc::Sender<(usize, Result<(Value, Option<Vec<u8>>), String>)>);

struct Pool(Vec<mpsc::Sender<Job>>);

impl Pool {
    fn new(dir: &str, n: usize) -> Pool {
        let mut txs = vec![];
        for _ in 0..n {
            let (tx, rx) = mpsc::channel::<Job>();
            let dir = dir.to_string();
            std::thread::spawn(move || {
                let mut eng = Engine::new(GameData::from_json(gz(&format!("{dir}/game_data.json.gz")), Some(gz(&format!("{dir}/models.json.gz")))).unwrap());
                for (i, a, back) in rx {
                    let _ = back.send((i, eng.eval_task(&a).map_err(|e| e.msg)));
                }
            });
            txs.push(tx);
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
        let r = got.into_iter().map(|r| {
            let (j, k) = r.unwrap()?;
            EvalOut::from_json(&j, k.as_deref())
        }).collect();
        Box::pin(std::future::ready(r))
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (weapon, metric) = (a[0].clone(), a[1].clone());
    let exhaustive: Option<i64> = a.get(2).and_then(|x| x.parse().ok()).filter(|&x| x > 0);
    let dir = a.get(3).cloned().unwrap_or_else(|| "data".into());
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let gd = GameData::from_json(gz(&format!("{dir}/game_data.json.gz")), Some(gz(&format!("{dir}/models.json.gz")))).unwrap();
    let exclude = default_excludes_for(&gd, &weapon, None);
    let eng = Rc::new(RefCell::new(Engine::new(gd)));
    let mut req = json!({"weapon": weapon, "metric": metric, "settings": {}, "locked": {}, "exclude": exclude, "top_n": 10, "lists": ["combined"]});
    if let Some(x) = exhaustive {
        req["exhaustive_max"] = json!(x);
    }
    let pool = Pool::new(&dir, threads);
    let status = Rc::new(RefCell::new(Status::default()));
    let t = Instant::now();
    let r = block_on(run_search(eng, &req, &pool, status.clone())).unwrap();
    let st = status.borrow();
    println!("{weapon} {metric} exhaustive={} : {} setups, {:.1} s on {threads} threads, combinations {}",
             r["exhaustive"], st.evaluated, t.elapsed().as_secs_f64(), r["combinations"]);
    for (i, e) in r["lists"]["combined"].as_array().unwrap().iter().take(5).enumerate() {
        let band = e["summary"]["oneshot_band"].as_str().unwrap_or("");
        println!("  #{} score {:.4} {band} climb {:.4} spread {:.4} {}", i + 1, e["score"].as_f64().unwrap_or(f64::NAN),
                 e["climb"].as_f64().unwrap_or(f64::NAN), e["spread"].as_f64().unwrap_or(f64::NAN), e["attachments"]);
    }
}
