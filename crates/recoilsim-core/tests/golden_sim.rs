//! The Python engine's simulation cases (crates/golden/, from `python tools/golden.py sim`):
//! for now, that they load and hold together. Phase 1 compares the Rust simulation against them.

use std::io::Read;
use std::path::PathBuf;

use serde_json::Value;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("golden")
}

fn load(source: &str) -> Option<Value> {
    let path = golden_dir().join(format!("sim_{source}.json.gz"));
    let file = std::fs::File::open(&path).ok()?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .read_to_string(&mut text)
        .expect("gzip");
    Some(serde_json::from_str(&text).expect("json"))
}

/// An exact array of doubles as tools/golden.py writes it: shape + each value's bit pattern.
fn floats(v: &Value) -> (Vec<usize>, Vec<f64>) {
    let shape = v["shape"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as usize)
        .collect();
    let vals = v["bits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| f64::from_bits(b.as_str().unwrap().parse().unwrap()))
        .collect();
    (shape, vals)
}

#[test]
fn golden_cases_hold_together() {
    let mut any = false;
    for source in ["prod", "test"] {
        let Some(g) = load(source) else { continue };
        any = true;
        let cases = g["cases"].as_array().unwrap();
        assert!(cases.len() > 100, "{source}: only {} cases", cases.len());
        for c in cases {
            let id = c["id"].as_str().unwrap();
            let runs = c["settings"]["runs"].as_u64().unwrap() as usize;
            let shots = c["plan"]["sample_times"].as_array().unwrap().len();
            let (shape, vals) = floats(&c["result"]["impacts"]);
            assert_eq!(shape.len(), 4, "{id}");
            assert_eq!(
                (shape[0], shape[1], shape[3]),
                (runs, shots, 2),
                "{id}: impacts shape {shape:?}"
            );
            assert_eq!(vals.len(), shape.iter().product::<usize>(), "{id}");
            let (dshape, _) = floats(&c["result"]["damage"]);
            assert_eq!(dshape, shape[..3].to_vec(), "{id}: damage shape");
            assert!(
                c["compiled"]["stats"].is_object() && c["compiled"]["recoil"].is_object(),
                "{id}"
            );
        }
    }
    if !any {
        eprintln!("no golden simulation cases: run `python tools/golden.py sim` first (skipped)");
    }
}
