//! RecoilSim's engine in Rust (see docs/RUST_PLAN.md): the same game model as the Python engine
//! in recoilsim/, which stays the reference. tools/golden.py writes what Python gives; the tests
//! in tests/ check this crate gives the same.

pub mod analysis;
pub mod batch;
pub mod diff;
pub mod api;
pub mod edit;
pub mod evaluate;
pub mod gamedata;
pub mod killprofiles;
pub mod models;
pub mod modifiers;
pub mod np;
pub mod plan;
pub mod pyround;
pub mod recoil;
pub mod recoil_fit;
pub mod rng;
pub mod search;
pub mod sheets;
pub mod simulate;
pub mod springs;
pub mod statlua;
pub mod value;
