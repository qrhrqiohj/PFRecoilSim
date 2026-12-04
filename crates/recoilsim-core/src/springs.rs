//! The game's damped springs, evaluated in closed form (Vector3Spring / Spring), as
//! recoilsim/springs.py has them.

use crate::pyround;

/// (pp, pv, vp, vv, pt, vt): p' = pp p + pv v + pt T, v' = vp p + vv v + vt T.
#[inline]
pub fn spring_coeffs(d: f64, s: f64, dt: f64) -> [f64; 6] {
    if s == 0.0 {
        return [1.0, dt, 0.0, 1.0, 0.0, 0.0];
    }
    let x = s * dt;
    let d2 = d * d;
    let (w, co, si);
    if d2 < 1.0 {
        w = (1.0 - d2).sqrt();
        let e = (-d * x).exp() / w;
        co = e * (w * x).cos();
        si = e * (w * x).sin();
    } else if d2 == 1.0 {
        co = (-d * x).exp();
        w = 1.0;
        si = co * x;
    } else {
        w = (d2 - 1.0).sqrt();
        let a = ((-d + w) * x).exp() / (2.0 * w);
        let b = ((-d - w) * x).exp() / (2.0 * w);
        co = a + b;
        si = a - b;
    }
    let pp = w * co + d * si;
    let pt = 1.0 - pp;
    let pv = si / s;
    let vp = -s * si;
    let vt = s * si;
    let vv = w * co - d * si;
    [pp, pv, vp, vv, pt, vt]
}

/// A deterministic scalar spring (heat fire rate, crosshair).
#[derive(Clone, Debug)]
pub struct ScalarSpring {
    pub p: f64,
    pub v: f64,
    pub d: f64,
    pub s: f64,
    pub t: f64,
    pub time: f64,
}

impl ScalarSpring {
    pub fn new(p: f64, d: f64, s: f64, target: Option<f64>) -> Self {
        ScalarSpring { p, v: 0.0, d, s, t: target.unwrap_or(p), time: 0.0 }
    }
    pub fn advance(&mut self, time: f64) {
        let dt = time - self.time;
        if dt > 0.0 {
            let [pp, pv, vp, vv, pt, vt] = spring_coeffs(self.d, self.s, dt);
            let (p, v) = (self.p, self.v);
            self.p = pp * p + pv * v + pt * self.t;
            self.v = vp * p + vv * v + vt * self.t;
            self.time = time;
        }
    }
    pub fn pos(&mut self, time: f64) -> f64 {
        self.advance(time);
        self.p
    }
}

/// A batch of independent 3-axis springs with target 0: p, v are (runs, layers, 3) row-major,
/// d, s are (layers, 3).
#[derive(Clone, Debug)]
pub struct VecSpringArray {
    pub runs: usize,
    pub layers: usize,
    pub p: Vec<f64>,
    pub v: Vec<f64>,
    pub d: Vec<f64>,
    pub s: Vec<f64>,
    pub time: f64,
    coeffs: Vec<[f64; 6]>,
    coeff_key: (u64, u64),
}

impl VecSpringArray {
    pub fn new(runs: usize, layers: usize) -> Self {
        let n = runs * layers * 3;
        VecSpringArray {
            runs,
            layers,
            p: vec![0.0; n],
            v: vec![0.0; n],
            d: vec![1.0; layers * 3],
            s: vec![1.0; layers * 3],
            time: 0.0,
            coeffs: vec![[0.0; 6]; layers * 3],
            coeff_key: (u64::MAX, 0),
        }
    }

    pub fn set_params(&mut self, layer: usize, axis: usize, d: f64, s: f64) {
        self.d[layer * 3 + axis] = d;
        self.s[layer * 3 + axis] = s;
        self.coeff_key = (u64::MAX, 0);
    }

    pub fn advance(&mut self, time: f64) {
        let dt = time - self.time;
        if dt <= 0.0 {
            return;
        }
        let dtr = pyround::round(dt, 12);
        if self.coeff_key.0 != dtr.to_bits() {
            for (k, c) in self.coeffs.iter_mut().enumerate() {
                *c = spring_coeffs(self.d[k], self.s[k], dtr);
            }
            self.coeff_key = (dtr.to_bits(), 0);
        }
        let ls = self.layers * 3;
        for r in 0..self.runs {
            let base = r * ls;
            for (k, c) in self.coeffs.iter().enumerate() {
                let i = base + k;
                let (p, v) = (self.p[i], self.v[i]);
                // target 0: pt * 0 adds nothing (as numpy's + 0.0)
                self.p[i] = c[0] * p + c[1] * v + c[4] * 0.0;
                self.v[i] = c[2] * p + c[3] * v + c[5] * 0.0;
            }
        }
        self.time = time;
    }

    /// Sum over layers for one run -> [x, y, z] (after advancing to `time`).
    #[inline]
    pub fn run_sum(&self, r: usize) -> [f64; 3] {
        let base = r * self.layers * 3;
        let mut out = [self.p[base], self.p[base + 1], self.p[base + 2]];
        for l in 1..self.layers {
            let b = base + l * 3;
            out[0] += self.p[b];
            out[1] += self.p[b + 1];
            out[2] += self.p[b + 2];
        }
        out
    }
}
