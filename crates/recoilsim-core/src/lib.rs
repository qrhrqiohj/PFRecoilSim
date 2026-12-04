//! RecoilSim's engine in Rust. Ported piece by piece from the Python engine (`recoilsim/`),
//! which stays the reference: every piece is checked against what Python gives
//! (`tools/golden.py` writes it, the tests in `tests/` compare).

pub mod rng;
