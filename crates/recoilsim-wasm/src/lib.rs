//! The browser's way into the Rust engine (see docs/RUST_PLAN.md). Build:
//!   cargo build -p recoilsim-wasm --target wasm32-unknown-unknown --release
//!   wasm-bindgen target/wasm32-unknown-unknown/release/recoilsim_wasm.wasm --target web --out-dir <dir>

use recoilsim_core::rng::Generator;
use wasm_bindgen::prelude::*;

/// The engine's version, to tell which build a page loaded.
#[wasm_bindgen]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// `np.random.default_rng(seed).random(n)`, seed given as its 32-bit words (least significant
/// first): the same numbers numpy gives, to check the engine's random numbers in the browser.
#[wasm_bindgen]
pub fn numpy_random(seed_words: &[u32], n: usize) -> Vec<f64> {
    let mut g = Generator::from_words(seed_words);
    let mut out = vec![0.0; n];
    g.fill_random(&mut out);
    out
}

/// `np.random.default_rng(seed).integers(low, high, size=n)`.
#[wasm_bindgen]
pub fn numpy_integers(seed_words: &[u32], low: i64, high: i64, n: usize) -> Vec<i64> {
    let mut g = Generator::from_words(seed_words);
    (0..n).map(|_| g.integers(low, high)).collect()
}
