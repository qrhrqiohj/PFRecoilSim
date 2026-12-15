//! The Rust generator against numpy's own numbers (tests/data/numpy_rng.json, written once by
//! numpy 2.2.3; numpy isn't needed to run this): every value must be identical, bit for bit.

use recoilsim_core::rng::{Generator, words_from_decimal};
use serde_json::Value;

fn cases() -> Vec<Value> {
    let text = include_str!("data/numpy_rng.json");
    let v: Value = serde_json::from_str(text).expect("numpy_rng.json");
    v["cases"].as_array().unwrap().clone()
}

fn gen_for(c: &Value) -> Generator {
    Generator::from_words(&words_from_decimal(c["seed"].as_str().unwrap()).unwrap())
}

fn u64s(v: &Value) -> Vec<u64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn raw_outputs_match_numpy() {
    for c in cases() {
        let mut g = gen_for(&c);
        let got: Vec<u64> = (0..8).map(|_| g.bits.next_u64()).collect();
        assert_eq!(got, u64s(&c["raw"]), "seed {}", c["seed"]);
    }
}

#[test]
fn doubles_match_numpy() {
    for c in cases() {
        let mut g = gen_for(&c);
        let got: Vec<u64> = (0..8).map(|_| g.random().to_bits()).collect();
        assert_eq!(got, u64s(&c["random"]), "seed {}", c["seed"]);
    }
}

#[test]
fn integers_match_numpy() {
    for c in cases() {
        for (key, high) in [("integers_100000", 100_000), ("integers_3000", 3000)] {
            let mut g = gen_for(&c);
            let got: Vec<i64> = (0..9).map(|_| g.integers(0, high)).collect();
            let want: Vec<i64> = c[key].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
            assert_eq!(got, want, "seed {} {key}", c["seed"]);
        }
    }
}

#[test]
fn mixed_draws_match_numpy() {
    for c in cases() {
        let mut g = gen_for(&c);
        for step in c["mixed"].as_array().unwrap() {
            let (kind, want) = (step[0].as_str().unwrap(), &step[1]);
            match kind {
                "int" => assert_eq!(g.integers(0, 100_000), want.as_i64().unwrap(), "seed {}", c["seed"]),
                "int1" => assert_eq!(g.integers(0, 1), want.as_i64().unwrap(), "seed {}", c["seed"]),
                "double" => assert_eq!(
                    g.random().to_bits(),
                    want.as_str().unwrap().parse::<u64>().unwrap(),
                    "seed {}",
                    c["seed"]
                ),
                _ => panic!("unknown step {kind}"),
            }
        }
    }
}

#[test]
fn small_seeds_via_u64_match_words() {
    for seed in [
        0u64,
        1,
        2,
        5,
        99,
        7919,
        123_456_789,
        u64::from(u32::MAX),
        (1u64 << 32) + 3,
    ] {
        let mut a = Generator::new(seed);
        let mut b = Generator::from_words(&words_from_decimal(&seed.to_string()).unwrap());
        for _ in 0..4 {
            assert_eq!(a.random().to_bits(), b.random().to_bits(), "seed {seed}");
        }
    }
}
