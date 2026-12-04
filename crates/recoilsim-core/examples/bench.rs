//! Times the engine on a few guns: `cargo run -p recoilsim-core --release --example bench`.
use std::io::Read;
use std::time::Instant;

use recoilsim_core::evaluate::evaluate;
use recoilsim_core::gamedata::GameData;
use recoilsim_core::plan::SimSettings;
use recoilsim_core::simulate::simulate;

fn gz(path: &str) -> serde_json::Value {
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut s).unwrap();
    serde_json::from_str(&s).unwrap()
}

fn main() {
    let t = Instant::now();
    let raw = gz("data/game_data.json.gz");
    let models = gz("data/models.json.gz");
    let mut gd = GameData::from_json(raw, Some(models)).unwrap();
    println!("load: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    for (w, runs) in [("AK12", 200), ("AK12", 3000), ("M4A1", 200), ("M4A1", 3000), ("REMINGTON 870", 200), ("REMINGTON 870", 3000)] {
        let cfg = gd.compile(w, &vec![]).unwrap();
        let st = SimSettings { runs, seed: Some(vec![1]), gravity: false, ..SimSettings::default() };
        let n = if runs > 1000 { 10 } else { 50 };
        let t = Instant::now();
        for _ in 0..n {
            std::hint::black_box(simulate(&cfg, &st));
        }
        println!("{w} simulate {runs} runs: {:.2} ms", t.elapsed().as_secs_f64() * 1e3 / n as f64);
    }
    let s = serde_json::Map::new();
    for (w, metric) in [("AK12", "accuracy"), ("M4A1", "ttk"), ("REMINGTON 870", "stk_torso"), ("INTERVENTION", "stk_torso")] {
        let n = 30;
        let t = Instant::now();
        for i in 0..n {
            std::hint::black_box(evaluate(&mut gd, w, &vec![], &s, metric, 200, Some(vec![i]), false).unwrap());
        }
        println!("{w} evaluate {metric} 200 runs: {:.2} ms", t.elapsed().as_secs_f64() * 1e3 / n as f64);
    }
    let t = Instant::now();
    let mut k = 0;
    for w in gd.weapon_names() {
        for slot in recoilsim_core::gamedata::SLOTS {
            for a in gd.slot_attachments(&w, slot) {
                std::hint::black_box(gd.compile(&w, &vec![(slot.to_string(), a)]));
                k += 1;
            }
        }
    }
    println!("compile (with gun model pose): {:.3} ms each over {k}", t.elapsed().as_secs_f64() * 1e3 / k as f64);
}
