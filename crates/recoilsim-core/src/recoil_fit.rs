//! recoilsim/recoil_fit.py: the recoil designer. It turns a pattern the user lays out (where
//! each shot of the magazine should land, and how widely) into a recoil table the game can use,
//! and previews a table's average path, spread and motion. See the Python module's notes for
//! the method: candidate springs measured in closed form, a beam search per direction, kicks
//! solved with a few Gauss-Newton steps on the simulator, variances by non-negative least
//! squares.
//!
//! The linear algebra (solve, QR, products) is written out here, so it can't round exactly as
//! numpy's LAPACK / BLAS does: the fit agrees closely, not to the last bit (the golden test
//! compares it with a tolerance). Paths, spreads and tracks of a given table are exact.

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::{Map, Value, json};

use crate::api::{Engine, clean};
use crate::edit::{MAX_LAYERS, base_recoil, sanitize_recoil};
use crate::gamedata::Config;
use crate::plan::SimSettings;
use crate::pyround::{np_round, round};
use crate::recoil::{AXES, Axis, Group, Recoil};
use crate::simulate::simulate;
use crate::springs::spring_coeffs;
use crate::value::jtruthy;

const SEL_RIDGE: f64 = 1e-5;
const FREE_W: f64 = 0.03;
const SMOOTH_W: f64 = 0.3;
const KICK_RIDGE: f64 = 1e-4;
const UNIT: f64 = 0.01;
const REC_RANGE: ((f64, f64), (f64, f64)) = ((0.3, 3.0), (3.0, 90.0));

/// An error as webapi answers it: (status, message). ValueError -> 400, others 500.
pub type FitError = (u16, String);

fn value_err(m: impl Into<String>) -> FitError {
    (400, m.into())
}

/// Python's float(v) of a JSON value.
fn pyf(v: &Value) -> Result<f64, FitError> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase().replace('_', "");
            match t.as_str() {
                "inf" | "+inf" | "infinity" | "+infinity" => Ok(f64::INFINITY),
                "-inf" | "-infinity" => Ok(f64::NEG_INFINITY),
                "nan" | "+nan" | "-nan" => Ok(f64::NAN),
                _ => t.parse().map_err(|_| value_err(format!("could not convert string to float: '{s}'"))),
            }
        }
        Value::Null => Err((500, "TypeError: float() argument must be a string or a real number, not 'NoneType'".into())),
        _ => Err((500, "TypeError: float() argument must be a string or a real number".into())),
    }
}

/// Python's int(v) of a JSON value.
fn pyint(v: &Value) -> Result<i64, FitError> {
    match v {
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(i),
            None => {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.is_finite() { Ok(f.trunc() as i64) } else { Err(value_err("cannot convert float to integer")) }
            }
        },
        Value::Bool(b) => Ok(*b as i64),
        Value::String(s) => s.trim().replace('_', "").parse().map_err(|_| value_err(format!("invalid literal for int() with base 10: '{s}'"))),
        _ => Err((500, "TypeError: int() argument must be a string or a real number".into())),
    }
}

/// `req.get(k) or default` as a float
fn get_f(req: &Value, k: &str, default: f64) -> Result<f64, FitError> {
    match req.get(k) {
        Some(v) if jtruthy(v) => pyf(v),
        _ => Ok(default),
    }
}

// ------------------------------------------------------------------------------- the feels

/// the springs each feel may use: (damping range, speed range)
fn feel_ranges(feel: &str) -> &'static [((f64, f64), (f64, f64))] {
    match feel {
        "smooth" => &[((0.9, 4.0), (1.5, 90.0))],
        "free" => &[((0.1, 5.0), (1.0, 200.0))],
        _ => &[((0.3, 1.4), (8.0, 90.0)), ((1.0, 4.0), (1.5, 8.0))],
    }
}

// np.geomspace(1.5, 90.0, 12) and np.geomspace(1.2, 160.0, 14), as numpy makes them
const GEO_SMOOTH: [f64; 12] = [
    1.5, 2.1764133076357037, 3.1578499237691893, 4.581857731738437, 6.648010760699384, 9.645879392594331,
    13.995613515927534, 20.30682633639387, 29.464031382916524, 42.750606665583675, 62.02865950431734, 90.0,
];
const GEO_FREE: [f64; 14] = [
    1.2, 1.7483890260902093, 2.547386822127226, 3.711519304178378, 5.407649684622871, 7.878896137945674,
    11.479479621073958, 16.72549682892659, 24.368895926334872, 35.50525851294858, 51.73083696044606,
    75.37135637675478, 109.81537697554363, 160.0,
];

fn grid(feel: &str) -> Vec<(f64, f64)> {
    let mut out = vec![];
    match feel {
        "smooth" => {
            for d in [0.9, 1.0, 1.3, 1.8, 2.5, 3.5] {
                out.extend(GEO_SMOOTH.iter().map(|s| (d, *s)));
            }
        }
        "free" => {
            for d in [0.12, 0.2, 0.3, 0.45, 0.6, 0.8, 1.0, 1.3, 1.8, 2.6] {
                out.extend(GEO_FREE.iter().map(|s| (d, *s)));
            }
        }
        _ => {
            for d in [0.3, 0.45, 0.6, 0.8, 1.0, 1.3] {
                out.extend([9.0, 12.0, 16.0, 22.0, 30.0, 42.0, 60.0, 85.0].iter().map(|s| (d, *s)));
            }
            for d in [1.0, 1.3, 1.7, 2.3, 3.0, 4.0] {
                out.extend([1.5, 2.0, 2.7, 3.6, 4.8, 6.4, 7.9].iter().map(|s| (d, *s)));
            }
        }
    }
    out
}

/// `_project`: the nearest spring this feel allows.
fn project(feel: &str, d: f64, s: f64) -> (f64, f64) {
    let mut best: Option<(f64, f64, f64)> = None;
    for &((d0, d1), (s0, s1)) in feel_ranges(feel) {
        let (dd, ss) = (d.max(d0).min(d1), s.max(s0).min(s1));
        let cost = (dd / d).ln().abs() + (ss / s).ln().abs();
        if best.is_none_or(|b| cost < b.0) {
            best = Some((cost, dd, ss));
        }
    }
    let b = best.unwrap();
    (b.1, b.2)
}

fn project_rec(dr: f64, sr: f64) -> (f64, f64) {
    let ((a, b), (c, e)) = REC_RANGE;
    (dr.max(a).min(b), sr.max(c).min(e))
}

// ------------------------------------------------------------------------------- small linear algebra

/// A dense row-major matrix.
#[derive(Clone, Debug)]
struct Mat {
    r: usize,
    c: usize,
    d: Vec<f64>,
}

impl Mat {
    fn zeros(r: usize, c: usize) -> Mat {
        Mat { r, c, d: vec![0.0; r * c] }
    }
    /// columns side by side (np.stack(cols, axis=1))
    fn from_cols(cols: &[Vec<f64>], rows: usize) -> Mat {
        let mut m = Mat::zeros(rows, cols.len());
        for (j, col) in cols.iter().enumerate() {
            for i in 0..rows {
                m.d[i * m.c + j] = col[i];
            }
        }
        m
    }
    #[inline]
    fn at(&self, i: usize, j: usize) -> f64 {
        self.d[i * self.c + j]
    }
    #[inline]
    fn set(&mut self, i: usize, j: usize, v: f64) {
        self.d[i * self.c + j] = v;
    }
    fn col(&self, j: usize) -> Vec<f64> {
        (0..self.r).map(|i| self.at(i, j)).collect()
    }
    /// every row times w[row]
    fn scale_rows(&self, w: &[f64]) -> Mat {
        let mut m = self.clone();
        for i in 0..m.r {
            for j in 0..m.c {
                m.d[i * m.c + j] *= w[i];
            }
        }
        m
    }
    /// A^T A
    fn gram(&self) -> Mat {
        let mut g = Mat::zeros(self.c, self.c);
        for a in 0..self.c {
            for b in a..self.c {
                let mut s = 0.0;
                for i in 0..self.r {
                    s += self.at(i, a) * self.at(i, b);
                }
                g.set(a, b, s);
                g.set(b, a, s);
            }
        }
        g
    }
    /// A^T v
    fn t_mul(&self, v: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; self.c];
        for i in 0..self.r {
            let vi = v[i];
            for j in 0..self.c {
                out[j] += self.at(i, j) * vi;
            }
        }
        out
    }
    /// A v
    fn mul(&self, v: &[f64]) -> Vec<f64> {
        (0..self.r).map(|i| (0..self.c).map(|j| self.at(i, j) * v[j]).sum()).collect()
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// np.linalg.solve (LU with partial pivoting, as LAPACK's gesv)
fn lin_solve(mut a: Mat, mut b: Vec<f64>) -> Vec<f64> {
    let n = a.r;
    for k in 0..n {
        let mut p = k;
        let mut best = a.at(k, k).abs();
        for i in k + 1..n {
            let v = a.at(i, k).abs();
            if v > best {
                best = v;
                p = i;
            }
        }
        if p != k {
            for j in 0..n {
                a.d.swap(k * n + j, p * n + j);
            }
            b.swap(k, p);
        }
        let piv = a.at(k, k);
        for i in k + 1..n {
            let f = a.at(i, k) / piv;
            if f != 0.0 {
                for j in k + 1..n {
                    let v = a.at(i, j) - f * a.at(k, j);
                    a.set(i, j, v);
                }
                b[i] -= f * b[k];
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut s = b[i];
        for j in i + 1..n {
            s -= a.at(i, j) * x[j];
        }
        x[i] = s / a.at(i, i);
    }
    x
}

/// The thin Q of a Householder QR (np.linalg.qr's "reduced" Q): orthonormal columns even when
/// the matrix is rank deficient.
fn qr_q(a: &Mat) -> Mat {
    let (m, n) = (a.r, a.c);
    let mut r = a.clone();
    let mut vs: Vec<Vec<f64>> = vec![];
    for k in 0..n.min(m) {
        let x: Vec<f64> = (k..m).map(|i| r.at(i, k)).collect();
        let norm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut v = x.clone();
        let alpha = if x[0] >= 0.0 { -norm } else { norm };
        v[0] -= alpha;
        let vn = v.iter().map(|t| t * t).sum::<f64>().sqrt();
        if vn > 0.0 {
            for t in v.iter_mut() {
                *t /= vn;
            }
            for j in k..n {
                let s: f64 = (k..m).map(|i| v[i - k] * r.at(i, j)).sum();
                for i in k..m {
                    let val = r.at(i, j) - 2.0 * v[i - k] * s;
                    r.set(i, j, val);
                }
            }
        } else {
            v.iter_mut().for_each(|t| *t = 0.0);
        }
        vs.push(v);
    }
    // Q = H_0 H_1 ... H_{n-1} applied to the first n columns of I
    let mut q = Mat::zeros(m, n);
    for j in 0..n.min(m) {
        q.set(j, j, 1.0);
    }
    for k in (0..vs.len()).rev() {
        let v = &vs[k];
        for j in 0..n {
            let s: f64 = (k..m).map(|i| v[i - k] * q.at(i, j)).sum();
            if s != 0.0 {
                for i in k..m {
                    let val = q.at(i, j) - 2.0 * v[i - k] * s;
                    q.set(i, j, val);
                }
            }
        }
    }
    q
}

/// `_wls`: weighted least squares with a little ridge -> (m, weighted mean square error)
fn wls(a: &Mat, y: &[f64], w: &[f64], ridge: f64) -> (Vec<f64>, f64) {
    let sw: Vec<f64> = w.iter().map(|x| x.sqrt()).collect();
    let aw = a.scale_rows(&sw);
    let yw: Vec<f64> = y.iter().zip(&sw).map(|(a, b)| a * b).collect();
    let mut g = aw.gram();
    let n = g.r;
    let trace: f64 = (0..n).map(|i| g.at(i, i)).sum();
    let lam = ridge * (trace / n.max(1) as f64 + 1e-12);
    for i in 0..n {
        let v = g.at(i, i) + lam;
        g.set(i, i, v);
    }
    let m = lin_solve(g, aw.t_mul(&yw));
    let r: Vec<f64> = aw.mul(&m).iter().zip(&yw).map(|(a, b)| a - b).collect();
    let wsum = crate::np::sum(w);
    (m.clone(), dot(&r, &r) / wsum.max(1e-9))
}

/// `_nnls`: min ||A q - b||, q >= 0 (projected coordinate descent)
fn nnls(a: &Mat, b: &[f64], iters: usize) -> Vec<f64> {
    let n = a.c;
    let mut q = vec![0.0; n];
    let g = a.gram();
    let h = a.t_mul(b);
    let diag: Vec<f64> = (0..n).map(|i| g.at(i, i).max(1e-18)).collect();
    for _ in 0..iters {
        let prev = q.clone();
        for j in 0..n {
            let gj: f64 = (0..n).map(|t| g.at(j, t) * q[t]).sum::<f64>() - h[j];
            q[j] = 0.0f64.max(q[j] - gj / diag[j]);
        }
        let dmax = q.iter().zip(&prev).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        let qmax = q.iter().map(|a| a.abs()).fold(0.0, f64::max);
        if dmax <= 1e-10 * (1.0 + qmax) {
            break;
        }
    }
    q
}

/// Python's sorted() by value (stable), NaN last
fn stable_argsort(v: &[f64]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| match (v[a].is_nan(), v[b].is_nan()) {
        (false, false) => v[a].partial_cmp(&v[b]).unwrap(),
        (x, y) => x.cmp(&y),
    });
    idx
}

fn nelder_mead(f: &mut dyn FnMut(&[f64]) -> f64, x0: &[f64], step: f64, iters: usize) -> (Vec<f64>, f64) {
    let n = x0.len();
    let mut pts: Vec<Vec<f64>> = vec![x0.to_vec()];
    for i in 0..n {
        let mut p = x0.to_vec();
        p[i] += step;
        pts.push(p);
    }
    let mut vals: Vec<f64> = pts.iter().map(|p| f(p)).collect();
    for _ in 0..iters {
        let order = crate::np::argsort(&vals);
        pts = order.iter().map(|&i| pts[i].clone()).collect();
        vals = order.iter().map(|&i| vals[i]).collect();
        let mut c = vec![0.0; n];
        for p in &pts[..n] {
            for (ci, pi) in c.iter_mut().zip(p) {
                *ci += pi;
            }
        }
        c.iter_mut().for_each(|x| *x /= n as f64);
        let worst = pts[n].clone();
        let xr: Vec<f64> = c.iter().zip(&worst).map(|(c, w)| c + (c - w)).collect();
        let fr = f(&xr);
        if fr < vals[0] {
            let xe: Vec<f64> = c.iter().zip(&worst).map(|(c, w)| c + 2.0 * (c - w)).collect();
            let fe = f(&xe);
            if fe < fr {
                pts[n] = xe;
                vals[n] = fe;
            } else {
                pts[n] = xr;
                vals[n] = fr;
            }
        } else if fr < vals[n - 1] {
            pts[n] = xr;
            vals[n] = fr;
        } else {
            let xc: Vec<f64> = c.iter().zip(&worst).map(|(c, w)| c + 0.5 * (w - c)).collect();
            let fc = f(&xc);
            if fc < vals[n] {
                pts[n] = xc;
                vals[n] = fc;
            } else {
                for i in 1..pts.len() {
                    let p0 = pts[0].clone();
                    pts[i] = p0.iter().zip(&pts[i]).map(|(a, b)| a + 0.5 * (b - a)).collect();
                    vals[i] = f(&pts[i]);
                }
            }
        }
    }
    let mut i = 0;
    for j in 1..vals.len() {
        if vals[j] < vals[i] || (vals[j].is_nan() && !vals[i].is_nan()) {
            i = j;
        }
    }
    (pts[i].clone(), vals[i])
}

// ------------------------------------------------------------------------------- the runner

type Rows = Vec<Vec<f64>>;
/// a camera group's pitch ("x") and yaw ("y") layers, 6-value rows
type RowsXY = [Rows; 2];

/// Runs average paths for recoil tables of one gun / scenario (`_Runner`).
struct Runner {
    cfg: Rc<Config>,
    mag: i64,
    n: usize,
    st: SimSettings,
    group: String,
    times: Option<Vec<f64>>,
    sample_t: Vec<f64>,
    impulse_t: Vec<f64>,
}

impl Runner {
    fn new(eng: &mut Engine, req: &Value) -> Result<Runner, FitError> {
        let weapon = req.get("weapon").and_then(Value::as_str).ok_or((500, "KeyError: 'weapon'".to_string()))?;
        let aiming = req.get("aiming").map(jtruthy).unwrap_or(true);
        let cfg = eng.gd.compile(weapon, &vec![]).ok_or((500, format!("KeyError: '{weapon}'")))?;
        let mag = match cfg.stats.get("magsize") {
            Some(v) if jtruthy(v) => pyint(v)?,
            _ => 30,
        };
        let n = match req.get("shots") {
            Some(v) if jtruthy(v) => pyint(v)?,
            _ => mag,
        };
        let n = n.clamp(2, 300) as usize;
        let trigger_rpm = match req.get("trigger_rpm") {
            Some(v) if jtruthy(v) => Some(pyf(v)?),
            _ => None,
        };
        let st = SimSettings {
            distance: get_f(req, "distance", 50.0)?.max(1.0),
            aiming,
            runs: 1,
            seed: Some(vec![1]),
            gravity: false,
            shots: Some(n as i64),
            firemode_index: match req.get("firemode_index") {
                Some(v) if jtruthy(v) => pyint(v)?,
                _ => 0,
            },
            fps: get_f(req, "fps", 60.0)?,
            trigger_rpm,
            controller: req.get("controller").is_some_and(jtruthy),
            ..SimSettings::default()
        };
        let group = format!("{}CameraBody", if aiming { "aim" } else { "hip" });
        Ok(Runner { cfg, mag, n, st, group, times: None, sample_t: vec![], impulse_t: vec![] })
    }

    /// `_cfg_with`: the compiled setup with this (canonical) recoil in place of its own
    fn cfg_with(&self, canon: &Value) -> Config {
        let mut c = (*self.cfg).clone();
        let mut rec = Recoil::default();
        for (g, v) in canon.as_object().into_iter().flatten() {
            let mut group = Group::default();
            for (ax, a) in v.as_object().into_iter().flatten() {
                let Some(j) = AXES.iter().position(|x| x == ax) else { continue };
                let floats = |rows: &Value| -> Rows {
                    rows.as_array()
                        .map(|rs| rs.iter().map(|r| r.as_array().map(|r| r.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default()).collect())
                        .unwrap_or_default()
                };
                group.axes[j] = Some(if g.ends_with("Recovery") {
                    let d = &a["delay"];
                    Axis { rows: floats(&a["layers"]), delay: if jtruthy(d) { d.as_f64().unwrap_or(0.0) } else { 0.0 }, is_list: false }
                } else {
                    Axis { rows: floats(a), delay: 0.0, is_list: true }
                });
            }
            rec.groups.push((g.clone(), group));
        }
        c.recoil = rec;
        c.pose = None; // the designer works on recoil only (no barrel offset)
        c
    }

    /// `_det`: no randomness, a single bullet, no spread: the average path
    fn det(mut c: Config) -> Config {
        c.recoil = c.recoil.without_variance();
        c.stats.insert("pelletcount".into(), json!(1));
        c.stats.insert("spread".into(), Value::Null);
        c.stats.insert("centerspread".into(), Value::Null);
        c.stats.insert("hipfirespread".into(), json!(0));
        c
    }

    fn path(&mut self, rec: &Value) -> Vec<[f64; 2]> {
        let res = simulate(&Self::det(self.cfg_with(rec)), &self.st);
        if self.times.is_none() {
            let t: Vec<f64> = res.plan.sample_times.iter().take(self.n).copied().collect();
            self.impulse_t = res.plan.impulse_times.iter().take(self.n).copied().collect();
            self.times = Some(t.iter().map(|x| x - t.first().copied().unwrap_or(0.0)).collect());
            self.sample_t = t;
        }
        (0..res.shots.min(self.n)).map(|s| {
            let i = res.idx(0, s, 0) * 2;
            [res.impacts[i], res.impacts[i + 1]]
        }).collect()
    }

    /// (runs, shots, 2) of the first pellet
    fn scatter(&self, rec: &Value, runs: usize, seed: u32) -> Vec<Vec<[f64; 2]>> {
        let mut st = self.st.clone();
        st.runs = runs;
        st.seed = Some(vec![seed]);
        let res = simulate(&self.cfg_with(rec), &st);
        let ns = res.shots.min(self.n);
        (0..res.runs).map(|r| (0..ns).map(|s| {
            let i = res.idx(r, s, 0) * 2;
            [res.impacts[i], res.impacts[i + 1]]
        }).collect()).collect()
    }

    /// Per-shot spread (standard deviation, studs) of x and y from simulated magazines
    /// (np.nanstd over the runs, nan -> 0).
    fn sigma(&self, rec: &Value, runs: usize) -> Vec<[f64; 2]> {
        let sc = self.scatter(rec, runs, 11);
        let ns = sc.first().map(Vec::len).unwrap_or(0);
        let ok = |x: f64| x.is_finite() && x.abs() < 1e5;
        (0..ns).map(|s| {
            let mut out = [0.0; 2];
            for (c, o) in out.iter_mut().enumerate() {
                let (mut sum, mut cnt) = (0.0, 0usize);
                for run in &sc {
                    let x = run[s][c];
                    if ok(x) {
                        sum += x;
                        cnt += 1;
                    }
                }
                let avg = sum / cnt as f64;
                let mut var = 0.0;
                for run in &sc {
                    let x = run[s][c];
                    let d = if ok(x) { x - avg } else { 0.0 };
                    var += d * d;
                }
                let sd = if cnt == 0 { f64::NAN } else { (var / cnt as f64).sqrt() };
                *o = if sd.is_nan() { 0.0 } else if sd.is_infinite() { if sd > 0.0 { f64::MAX } else { f64::MIN } } else { sd };
            }
            out
        }).collect()
    }

    /// The camera / gun / view motion of one average magazine and `after` seconds beyond: rows
    /// [t, cam pitch, cam yaw, gun pitch, gun yaw, gun back, view pitch, view yaw], and when the
    /// view is back at the centre after the last shot.
    fn track(&mut self, rec: &Value, after: f64) -> (Vec<Vec<f64>>, Option<f64>) {
        let mut st = self.st.clone();
        st.record_track = true;
        self.path(rec);
        st.track_end = Some(match self.impulse_t.last() { Some(t) => t + after, None => after });
        let res = simulate(&Self::det(self.cfg_with(rec)), &st);
        if res.track.is_empty() {
            return (vec![], None);
        }
        let t0 = self.sample_t.first().copied().unwrap_or(0.0);
        let deg = 180.0 / std::f64::consts::PI;
        let rows: Vec<[f64; 8]> = res.track.iter().map(|r| {
            [r[0] - t0, r[3] * deg, r[4] * deg, r[6] * deg, r[7] * deg, r[11], r[15] * deg, r[16] * deg]
        }).collect();
        let step = (rows.len() / 400).max(1);
        let out: Vec<Vec<f64>> = rows.iter().step_by(step).map(|r| r.iter().map(|x| np_round(*x, 4)).collect()).collect();
        let last = self.impulse_t.last().map(|t| t - t0).unwrap_or(0.0);
        let mag: Vec<f64> = rows.iter().map(|r| r[1].hypot(r[2])).collect();
        let peak = mag.iter().copied().fold(f64::NEG_INFINITY, |a, b| if b > a || b.is_nan() { b } else { a });
        let thr = 0.05f64.max(0.05 * if mag.is_empty() { 0.0 } else { peak });
        let idx: Vec<usize> = (0..rows.len()).filter(|&i| rows[i][0] > last).collect();
        let mut settle = None;
        if !idx.is_empty() {
            let above: Vec<usize> = idx.iter().copied().filter(|&i| mag[i] > thr).collect();
            match above.last() {
                None => settle = Some(0.0),
                Some(&a) if a < rows.len() - 1 => settle = Some(rows[a + 1][0] - last),
                _ => {}
            }
        }
        (out, settle)
    }
}

/// `_assemble`: start with the camera's pitch / yaw layers replaced by rows_xy, each row
/// [damping, speed, mean, variance, recovery damping, recovery speed].
fn assemble(start: &Value, group: &str, rows_xy: &RowsXY, delay: f64) -> Value {
    let mut rec = start.clone();
    for (a, ax) in ["x", "y"].iter().enumerate() {
        rec[group][*ax] = json!(rows_xy[a].iter().map(|r| vec![r[0], r[1], r[2], r[3]]).collect::<Vec<_>>());
        rec[format!("{group}Recovery")][*ax] =
            json!({"layers": rows_xy[a].iter().map(|r| vec![r[4], r[5]]).collect::<Vec<_>>(), "delay": delay});
    }
    rec
}

/// `_responses`: R[k][i], the spring position at sample k after a unit kick (in velocity) at
/// impulse i, with the recovery switch after `delay` (on the first frame after it).
fn responses(d: f64, s: f64, rec_row: Option<(f64, f64)>, delay: f64, imp_t: &[f64], samp_t: &[f64], fps: f64) -> Vec<Vec<f64>> {
    let n = samp_t.len();
    let m = imp_t.len();
    let mut ev: Vec<(f64, u8, usize)> = (0..n).map(|k| (samp_t[k], 0, k)).chain((0..m).map(|i| (imp_t[i], 2, i))).collect();
    ev.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut p = vec![0.0; m];
    let mut v = vec![0.0; m];
    let mut r = vec![vec![0.0; m]; n];
    let mut t = ev.first().map(|e| e.0).unwrap_or(0.0);
    let mut params = (d, s);
    let mut last_imp: Option<f64> = None;
    let mut in_rec = false;
    let mut cache: HashMap<(u64, u64, u64), [f64; 6]> = HashMap::new();
    let mut step = |dt: f64, params: (f64, f64), p: &mut Vec<f64>, v: &mut Vec<f64>| {
        if dt <= 0.0 {
            return;
        }
        let key = (params.0.to_bits(), params.1.to_bits(), round(dt, 9).to_bits());
        let c = *cache.entry(key).or_insert_with(|| spring_coeffs(params.0, params.1, dt));
        let [pp, pv, vp, vv, _, _] = c;
        for i in 0..p.len() {
            let (a, b) = (p[i], v[i]);
            p[i] = pp * a + pv * b;
            v[i] = vp * a + vv * b;
        }
    };
    for &(time, kind, idx) in &ev {
        if let (Some(rr), Some(li)) = (rec_row, last_imp)
            && !in_rec
        {
            let ts = (((li + delay) * fps + 1e-9).floor() + 1.0) / fps;
            if ts < time - 1e-9 {
                step(ts - t, params, &mut p, &mut v);
                t = ts;
                params = rr;
                in_rec = true;
            }
        }
        step(time - t, params, &mut p, &mut v);
        t = time;
        if kind == 0 {
            r[idx].copy_from_slice(&p);
        } else {
            params = (d, s);
            in_rec = false;
            v[idx] += 1.0;
            last_imp = Some(time);
        }
    }
    r
}

fn rowsum(r: &[Vec<f64>]) -> Vec<f64> {
    r.iter().map(|row| crate::np::sum(row)).collect()
}

/// `profile` / `layer_col`: the spring's response, memoised on its rounded parameters
struct Profiles<'a> {
    memo: HashMap<[u64; 4], Rc<Vec<Vec<f64>>>>,
    delay: f64,
    imp_t: &'a [f64],
    ext_t: &'a [f64],
    fps: f64,
    scale: [f64; 2],
}

type Spring = [f64; 4];

impl Profiles<'_> {
    fn profile(&mut self, sp: &Spring) -> Rc<Vec<Vec<f64>>> {
        let key = sp.map(|x| round(x, 5).to_bits());
        if let Some(r) = self.memo.get(&key) {
            return r.clone();
        }
        let r = Rc::new(responses(sp[0], sp[1], Some((sp[2], sp[3])), self.delay, self.imp_t, self.ext_t, self.fps));
        self.memo.insert(key, r.clone());
        r
    }
    /// how one unit of kick of this layer on axis a (0 pitch "x", 1 yaw "y") moves every shot,
    /// then the view after
    fn layer_col(&mut self, sp: &Spring, a: usize) -> Vec<f64> {
        let s = self.scale[a];
        rowsum(&self.profile(sp)).iter().map(|x| s * x).collect()
    }
}

fn full_row(r: &Value) -> Result<Vec<f64>, FitError> {
    let mut v: Vec<f64> = r.as_array().into_iter().flatten().map(pyf).collect::<Result<_, _>>()?;
    let has6 = v.len() >= 6;
    while v.len() < 4 {
        v.push(0.0);
    }
    let mut out = v[..4].to_vec();
    if has6 {
        out.extend_from_slice(&v[4..6]);
    } else {
        out.extend_from_slice(&[v[0], v[1]]);
    }
    Ok(out)
}

/// np.average(a, weights=w)
fn average(a: &[f64], w: &[f64]) -> f64 {
    let p: Vec<f64> = a.iter().zip(w).map(|(x, y)| x * y).collect();
    crate::np::sum(&p) / crate::np::sum(w)
}

fn pts_json(p: &[[f64; 2]]) -> Value {
    json!(p.iter().map(|r| vec![r[0], r[1]]).collect::<Vec<_>>())
}

fn round_pairs(p: &[[f64; 2]], d: i32) -> Value {
    json!(p.iter().map(|r| vec![np_round(r[0], d), np_round(r[1], d)]).collect::<Vec<_>>())
}

fn read_recoil(eng: &Engine, req: &Value, code: u16) -> Result<Value, FitError> {
    match req.get("recoil") {
        Some(r) if jtruthy(r) => sanitize_recoil(r).map_err(|e| {
            if e.starts_with("AttributeError: ") || code != 400 { (500, crate::api::py_err(e)) } else { (400, e) }
        }),
        _ => {
            let w = req.get("weapon").and_then(Value::as_str).unwrap_or("");
            Ok(base_recoil(&eng.gd, w))
        }
    }
}

/// `preview_path`: the average path (no randomness, no recoil control) of a recoil table, the
/// gun's own or req["recoil"], with each shot's time; req["runs"] > 0 also returns that many
/// simulated magazines' shots; req["sigma"] the per-shot spread; req["track"] the motion.
pub fn preview_path(eng: &mut Engine, req: &Value) -> Result<Value, FitError> {
    let mut run = Runner::new(eng, req)?;
    let rec = read_recoil(eng, req, 500)?;
    let path = run.path(&rec);
    let mut out = Map::new();
    out.insert("path".into(), pts_json(&path));
    out.insert("times".into(), json!(run.times));
    out.insert("magsize".into(), json!(run.mag));
    out.insert("shots".into(), json!(run.n));
    let runs = match req.get("runs") {
        Some(v) if jtruthy(v) => pyint(v)?,
        _ => 0,
    };
    if runs > 0 {
        let sc = run.scatter(&rec, runs.min(400) as usize, 7);
        let fix = |x: f64| if x.is_nan() { 1e6 } else if x == f64::INFINITY { f64::MAX } else if x == f64::NEG_INFINITY { f64::MIN } else { x };
        out.insert("scatter".into(), json!(sc.iter().map(|r| r.iter().map(|p| vec![np_round(fix(p[0]), 3), np_round(fix(p[1]), 3)]).collect::<Vec<_>>()).collect::<Vec<_>>()));
    }
    if req.get("sigma").is_some_and(jtruthy) {
        out.insert("sigma".into(), round_pairs(&run.sigma(&rec, 300), 4));
    }
    if req.get("track").is_some_and(jtruthy) {
        let (tr, settle) = run.track(&rec, 3.0);
        out.insert("track".into(), json!(tr));
        out.insert("settle".into(), json!(settle));
    }
    Ok(clean(Value::Object(out)))
}

/// `fit_recoil`: see the Python module for the request's fields.
pub fn fit_recoil(eng: &mut Engine, req: &Value) -> Result<Value, FitError> {
    let raw: Vec<Value> = match req.get("points") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    };
    let mut k = raw.len();
    if k < 2 {
        return Err(value_err("place at least two shots"));
    }
    let wl: Vec<Value> = match req.get("weights") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    };
    let mut weights = Vec::with_capacity(k);
    for i in 0..k {
        weights.push(if i < wl.len() && !wl[i].is_null() { pyf(&wl[i])? } else { 1.0 });
    }
    let mut pts = vec![[0.0f64; 2]; k];
    for (i, p) in raw.iter().enumerate() {
        if p.is_null() {
            weights[i] = 0.0;
        } else {
            let a = p.as_array().ok_or((500, "TypeError: point is not a list".to_string()))?;
            if a.len() < 2 {
                return Err((500, "IndexError: list index out of range".into()));
            }
            pts[i] = [pyf(&a[0])?, pyf(&a[1])?];
        }
    }
    if weights.iter().filter(|w| **w > 0.0).count() < 2 {
        return Err(value_err("at least two shots need a place to land"));
    }
    let shots = match req.get("shots") {
        Some(v) if jtruthy(v) => pyint(v)?,
        _ => 0,
    }
    .max(k as i64);
    let mut req = req.clone();
    req["shots"] = json!(shots);
    let req = &req;
    let mut run = Runner::new(eng, req)?;
    k = k.min(run.n);
    pts.truncate(k);
    weights.truncate(k);
    let w_user = weights.clone();
    // free shots get a very light hint (the straight line between two placed shots; after the
    // last one, carrying on in its direction, slowing down)
    let on_idx: Vec<usize> = (1..k).filter(|&i| weights[i] > 0.0).collect();
    if !on_idx.is_empty() {
        let on_w: Vec<f64> = on_idx.iter().map(|&i| weights[i]).collect();
        let wl = FREE_W * crate::np::mean(&on_w);
        let last = *on_idx.last().unwrap();
        let prev: Vec<usize> = on_idx.iter().copied().filter(|&i| i < last).collect();
        let step = match prev.last() {
            Some(&p) => {
                let g = (last - p) as f64;
                [(pts[last][0] - pts[p][0]) / g, (pts[last][1] - pts[p][1]) / g]
            }
            None => [0.0, 0.0],
        };
        for i in 1..k {
            if weights[i] > 0.0 {
                continue;
            }
            let a = on_idx.iter().copied().filter(|&j| j < i).max();
            let b = on_idx.iter().copied().filter(|&j| j > i).min();
            match (a, b) {
                (Some(a), Some(b)) => {
                    for c in 0..2 {
                        pts[i][c] = pts[a][c] + (pts[b][c] - pts[a][c]) * (i - a) as f64 / (b - a) as f64;
                    }
                }
                (Some(_), None) => {
                    let j = (i - last) as f64;
                    for c in 0..2 {
                        pts[i][c] = pts[last][c] + step[c] * (1.0 - 0.85f64.powf(j)) / (1.0 - 0.85);
                    }
                }
                _ => continue,
            }
            weights[i] = wl;
        }
    }
    let w = weights;
    let feel = match req.get("feel").and_then(Value::as_str) {
        Some(f @ ("game" | "smooth" | "free")) => f,
        _ => "game",
    };
    let variance = get_f(req, "variance", 0.0)?.max(0.0).min(1.0);
    let start = read_recoil(eng, req, 400)?;
    let g = run.group.clone();
    let empty = json!({});
    let rcfg = match req.get("recovery") {
        Some(v) if jtruthy(v) => v,
        _ => &empty,
    };
    let rec0 = project_rec(get_f(rcfg, "damping", 0.85)?, get_f(rcfg, "speed", 15.0)?);
    let delay = match rcfg.get("delay") {
        Some(v) if !v.is_null() => pyf(v)?.max(0.0),
        _ => 0.1,
    };
    let mut locked: RowsXY = [vec![], vec![]];
    for (a, ax) in ["x", "y"].iter().enumerate() {
        if let Some(Value::Array(rows)) = req.get("locked").and_then(|l| l.get(*ax)) {
            for r in rows {
                locked[a].push(full_row(r)?);
            }
        }
    }
    let with_rows = |rows: &RowsXY| assemble(&start, &g, rows, delay);

    let base: Vec<[f64; 2]> = run.path(&with_rows(&locked)).into_iter().take(k).collect();
    let resid: Vec<[f64; 2]> = (0..k).map(|i| [pts[i][0] - base[i][0], pts[i][1] - base[i][1]]).collect();
    let fps = run.st.fps;
    let imp_t: Vec<f64> = run.impulse_t.iter().take(k).copied().collect();
    let samp_t: Vec<f64> = run.sample_t.iter().take(k).copied().collect();
    // every camera layer moves the shots by (a constant) x (where its spring is at each shot):
    // measure the constant once with the simulator
    let ana_ref = rowsum(&responses(1.0, 20.0, Some(rec0), delay, &imp_t, &samp_t, fps));
    let mut scale = [0.0; 2];
    for (a, col) in [(0usize, 1usize), (1, 0)] {
        let mut rows = locked.clone();
        rows[a].push(vec![1.0, 20.0, UNIT, 0.0, rec0.0, rec0.1]);
        let p = run.path(&with_rows(&rows));
        let sim: Vec<f64> = (0..k).map(|i| (p[i][col] - base[i][col]) / UNIT).collect();
        scale[a] = dot(&sim, &ana_ref) / dot(&ana_ref, &ana_ref).max(1e-18);
    }
    // snap back: the view should be back at the centre this long after the last shot
    let snap = match rcfg.get("snap") {
        None => Some(0.6),
        Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::String(s)) if s == "off" => None,
        // (0 == False in Python: a zero snap is off too)
        Some(v) if v.as_f64() == Some(0.0) => None,
        Some(v) => Some(pyf(v)?.max(0.1)),
    };
    let pos_w: Vec<f64> = w.iter().copied().filter(|x| *x > 0.0).collect();
    let wm = crate::np::mean(&pos_w);
    let smooth = match req.get("smooth") {
        None | Some(Value::Null) => SMOOTH_W,
        Some(v) => pyf(v)?.max(0.0).min(2.0),
    };
    // extra checks: between two targeted shots near the straight line, and a smooth glide to
    // the centre after the last shot
    let (mut mid_t, mut mid_y, mut mid_w) = (vec![], vec![], vec![]);
    let wl_: Vec<f64> = (0..k).map(|i| if i == 0 { w[1 % k] } else { w[i] }).collect();
    for i in 0..k - 1 {
        let ww_ = wl_[i].min(wl_[i + 1]);
        if ww_ <= 0.0 || samp_t[i + 1] <= samp_t[i] {
            continue;
        }
        for f in [1.0 / 3.0, 2.0 / 3.0] {
            mid_t.push(samp_t[i] + f * (samp_t[i + 1] - samp_t[i]));
            mid_y.push([resid[i][0] + f * (resid[i + 1][0] - resid[i][0]), resid[i][1] + f * (resid[i + 1][1] - resid[i][1])]);
            mid_w.push(smooth * ww_);
        }
    }
    if let Some(snap) = snap {
        let t_end = samp_t[k - 1];
        if w[k - 1] > 0.0 {
            for j in 1..9 {
                let f = j as f64 / 8.0;
                mid_t.push(t_end + f * snap);
                let g = 1.0 - f * f * (3.0 - 2.0 * f);
                mid_y.push([resid[k - 1][0] * g, resid[k - 1][1] * g]);
                mid_w.push(smooth * wm);
            }
        }
        let t0 = imp_t[k - 1] + snap;
        for i in 0..6 {
            let lin = if i == 5 { 0.8 } else { i as f64 * (0.8 / 5.0) };
            mid_t.push(t0 + lin);
            mid_y.push([0.0, 0.0]);
            mid_w.push(2.0 * wm);
        }
    }
    let (extra_t, extra_y, extra_w) = (mid_t, mid_y, mid_w);
    let ext_t: Vec<f64> = samp_t.iter().chain(&extra_t).copied().collect();
    let w_ext: Vec<f64> = w.iter().chain(&extra_w).copied().collect();
    let mut prof = Profiles { memo: HashMap::new(), delay, imp_t: &imp_t, ext_t: &ext_t, fps, scale };

    let fixed = req.get("springs").filter(|v| jtruthy(v));
    let d2: Vec<f64> = pts.iter().map(|p| {
        let (a, b) = (p[0] - pts[0][0], p[1] - pts[0][1]);
        a * a + b * b
    }).collect();
    let wpos: Vec<f64> = w.iter().map(|x| x.max(1e-9)).collect();
    let spread_size = average(&d2, &wpos).sqrt();
    let spread_size = if spread_size == 0.0 { 1.0 } else { spread_size };
    let tol = 0.02f64.max(0.01 * spread_size);
    // candidates: the feel's springs, each with a few recovery springs (or none: keeps its own)
    let mut rec_set = vec![rec0];
    for r in [(0.65, 6.0), (0.85, 9.0), (0.85, 15.0), (0.85, 24.0), (1.2, 9.0), (1.2, 24.0), (0.65, 40.0)] {
        if r != rec0 {
            rec_set.push(r);
        }
    }
    let gr = grid(feel);
    let mut cands: Vec<Spring> = vec![];
    for &(d, s) in &gr {
        for r in &rec_set {
            cands.push([d, s, r.0, r.1]);
        }
    }
    for &(d, s) in &gr {
        cands.push([d, s, d, s]);
    }
    let mut history: [Vec<Vec<Spring>>; 2] = [vec![], vec![]];
    let mut auto = true;
    let mut chosen: [Vec<Spring>; 2] = [vec![], vec![]];
    let m_ext = ext_t.len();
    if let Some(fixed) = fixed {
        for (a, ax) in ["x", "y"].iter().enumerate() {
            if let Some(Value::Array(rows)) = fixed.get(*ax) {
                for r in rows.iter().take(MAX_LAYERS) {
                    let r: Vec<f64> = r.as_array().into_iter().flatten().map(pyf).collect::<Result<_, _>>()?;
                    if r.len() < 2 {
                        return Err((500, "IndexError: list index out of range".into()));
                    }
                    chosen[a].push(if r.len() >= 4 { [r[0], r[1], r[2], r[3]] } else { [r[0], r[1], rec0.0, rec0.1] });
                }
            }
        }
    } else {
        let want = match req.get("layers") {
            Some(v) if jtruthy(v) => v.clone(),
            _ => json!("auto"),
        };
        let want_s = match &want {
            Value::String(s) => s.to_lowercase(),
            _ => String::new(),
        };
        auto = want_s == "auto";
        let max_l = if auto {
            MAX_LAYERS as i64 - locked[0].len().max(locked[1].len()) as i64
        } else {
            (MAX_LAYERS as i64).min(pyint(&want)?.max(1))
        };
        let max_l = max_l.max(1) as usize;
        let cols: Vec<Vec<f64>> = cands.iter().map(|sp| rowsum(&prof.profile(sp))).collect();
        let good: Vec<usize> = (0..cands.len()).filter(|&c| cols[c].iter().all(|x| x.is_finite())).collect();
        let sw: Vec<f64> = w_ext.iter().map(|x| x.sqrt()).collect();
        let wsum = crate::np::sum(&w_ext).max(1e-9);
        let wext_pos: Vec<f64> = w_ext.iter().map(|x| x.max(1e-9)).collect();

        let set_err = |prof: &mut Profiles, springs: &[Spring], a: usize, y: &[f64]| -> f64 {
            if springs.is_empty() {
                let y2: Vec<f64> = y.iter().map(|v| v * v).collect();
                return average(&y2, &wext_pos);
            }
            let cs: Vec<Vec<f64>> = springs.iter().map(|sp| prof.layer_col(sp, a)).collect();
            wls(&Mat::from_cols(&cs, m_ext), y, &w_ext, SEL_RIDGE).1
        };
        let unpack = |v: &[f64]| -> Vec<Spring> {
            (0..v.len() / 4).map(|i| {
                let (d, s) = project(feel, v[4 * i].exp(), v[4 * i + 1].exp());
                let (dr, sr) = project_rec(v[4 * i + 2].exp(), v[4 * i + 3].exp());
                [round(d, 4), round(s, 3), round(dr, 4), round(sr, 3)]
            }).collect()
        };
        let iters = match req.get("polish") {
            Some(v) if jtruthy(v) => pyint(v)?.max(0) as usize,
            _ => 150,
        };
        // fine-tune the layers' springs and recovery springs together (inside the feel)
        let polish = |prof: &mut Profiles, springs: &[Spring], a: usize, y: &[f64]| -> (Vec<Spring>, f64) {
            let mut f = |v: &[f64]| -> f64 {
                let e = set_err(prof, &unpack(v), a, y);
                if e.is_finite() { e } else { 1e30 }
            };
            let v0: Vec<f64> = springs.iter().flat_map(|sp| sp.iter().map(|x| x.max(1e-6).ln())).collect();
            let e0 = f(&v0);
            let (vb, e) = nelder_mead(&mut f, &v0, 0.2, iters);
            if e < e0 { (unpack(&vb), e) } else { (springs.to_vec(), e0) }
        };
        let sorted_key = |mut v: Vec<Spring>| -> Vec<Spring> {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v
        };
        for (a, col) in [(0usize, 1usize), (1, 0)] {
            let y: Vec<f64> = resid.iter().map(|r| r[col]).chain(extra_y.iter().map(|r| r[col])).collect();
            let mut cur: Vec<Spring> = vec![];
            let mut best_err = set_err(&mut prof, &[], a, &y);
            if best_err.sqrt() < tol && auto {
                continue;
            }
            // Aw: (m, G) column-major for speed: aw[c] is column c
            let aw: Vec<Vec<f64>> = good.iter().map(|&c| cols[c].iter().zip(&sw).map(|(x, s)| scale[a] * x * s).collect()).collect();
            let colsq: Vec<f64> = aw.iter().map(|c| c.iter().map(|x| x * x).sum()).collect();
            let lam = SEL_RIDGE * crate::np::mean(&colsq);
            let yw: Vec<f64> = y.iter().zip(&sw).map(|(a, b)| a * b).collect();
            // beam search; the best small sets are fine-tuned and carry on into the next round
            let mut beam: Vec<(Vec<Spring>, f64)> = vec![(vec![], best_err)];
            const BEAM: usize = 6;
            while cur.len() < max_l {
                let mut trials: Vec<(Vec<Spring>, f64)> = vec![];
                for (members, _) in &beam {
                    let errs: Vec<f64> = if !members.is_empty() {
                        let bcols: Vec<Vec<f64>> = members.iter().map(|sp| prof.layer_col(sp, a).iter().zip(&sw).map(|(x, s)| x * s).collect()).collect();
                        let q = qr_q(&Mat::from_cols(&bcols, m_ext));
                        let qcols: Vec<Vec<f64>> = (0..q.c).map(|j| q.col(j)).collect();
                        let project_out = |v: &[f64]| -> Vec<f64> {
                            let mut out = v.to_vec();
                            for qc in &qcols {
                                let c = dot(qc, v);
                                for (o, qv) in out.iter_mut().zip(qc) {
                                    *o -= qv * c;
                                }
                            }
                            out
                        };
                        let r = project_out(&yw);
                        let rr = dot(&r, &r);
                        aw.iter().map(|col| {
                            let ap = project_out(col);
                            let num = dot(&ap, &r);
                            (rr - num * num / (ap.iter().map(|x| x * x).sum::<f64>() + lam)) / wsum
                        }).collect()
                    } else {
                        let rr = dot(&yw, &yw);
                        aw.iter().zip(&colsq).map(|(col, cs)| {
                            let num = dot(col, &yw);
                            (rr - num * num / (cs + lam)) / wsum
                        }).collect()
                    };
                    for c in crate::np::argsort(&errs).into_iter().take(40) {
                        let sp = cands[good[c]];
                        if members.contains(&sp) {
                            continue;
                        }
                        let mut key = members.clone();
                        key.push(sp);
                        let key = sorted_key(key);
                        if !trials.iter().any(|(k2, _)| k2 == &key) {
                            trials.push((key, errs[c]));
                        }
                    }
                }
                if trials.is_empty() {
                    break;
                }
                let order = stable_argsort(&trials.iter().map(|t| t.1).collect::<Vec<_>>());
                beam = order.into_iter().take(BEAM).map(|i| trials[i].clone()).collect();
                let (new, e_new) = if beam[0].0.len() <= 4 {
                    let mut best: Option<(Vec<Spring>, f64)> = None;
                    for (members, _) in beam.iter().take(3) {
                        let (sp, e) = polish(&mut prof, members, a, &y);
                        if best.as_ref().is_none_or(|b| e < b.1) {
                            best = Some((sp, e));
                        }
                    }
                    let (new, e_new) = best.unwrap();
                    let mut nb = vec![(sorted_key(new.clone()), e_new)];
                    nb.extend(beam.iter().take(BEAM - 1).cloned());
                    beam = nb;
                    (new, e_new)
                } else {
                    let new = beam[0].0.clone();
                    let e = set_err(&mut prof, &new, a, &y);
                    (new, e)
                };
                let gain = best_err - e_new;
                if auto && !cur.is_empty() && (gain < 0.01 * best_err || best_err.sqrt() < tol) {
                    break;
                }
                if !cur.is_empty() && e_new >= best_err {
                    break; // more layers made it no better: stop here
                }
                cur = new;
                best_err = e_new;
                history[a].push(cur.clone());
                if auto && best_err.sqrt() < tol {
                    break;
                }
            }
            chosen[a] = cur;
        }
    }

    // exact kicks: each fitted layer on its own axis, on the full 2D pattern (locked ones stay)
    let ww: Vec<f64> = w.iter().flat_map(|x| [*x, *x]).collect();
    let ne = extra_t.len();
    let ey: Vec<f64> = extra_y.iter().flat_map(|r| [r[0], r[1]]).collect();
    let ew: Vec<f64> = extra_w.iter().flat_map(|x| [*x, *x]).collect();
    let pts_flat: Vec<f64> = pts.iter().flat_map(|p| [p[0], p[1]]).collect();
    let solve = |prof: &mut Profiles, run: &mut Runner, springs: &[Vec<Spring>; 2]| -> (RowsXY, f64) {
        let rows_of = |kv: &[f64]| -> RowsXY {
            let mut out = locked.clone();
            let mut i = 0;
            for a in 0..2 {
                for sp in &springs[a] {
                    out[a].push(vec![sp[0], sp[1], kv[i], 0.0, sp[2], sp[3]]);
                    i += 1;
                }
            }
            out
        };
        let nk = springs[0].len() + springs[1].len();
        // the in-between / after-the-magazine checks (exact spring maths, linear in the kicks)
        let mut e = Mat::zeros(2 * ne, nk);
        let mut j = 0;
        for (a, col) in [(0usize, 1usize), (1, 0)] {
            for sp in &springs[a] {
                let lc = prof.layer_col(sp, a);
                for t in 0..ne {
                    e.set(2 * t + col, j, lc[k + t]);
                }
                j += 1;
            }
        }
        let err_of = |pc: &[[f64; 2]], kv: &[f64]| -> f64 {
            let ev: Vec<f64> = (0..2 * k).map(|i| pc[i / 2][i % 2] - pts_flat[i]).collect();
            let x: Vec<f64> = if nk > 0 { e.mul(kv).iter().zip(&ey).map(|(a, b)| a - b).collect() } else { ey.iter().map(|b| -b).collect() };
            let s1: Vec<f64> = ww.iter().zip(&ev).map(|(w, e)| w * e * e).collect();
            let s2: Vec<f64> = ew.iter().zip(&x).map(|(w, x)| w * x * x).collect();
            let v = crate::np::sum(&s1) + crate::np::sum(&s2);
            if v.is_finite() { v } else { 1e30 }
        };
        let step = |jac: &[Vec<f64>], r_shots: &[f64], kv: &[f64], ridge: f64| -> Vec<f64> {
            let mut a = Mat::zeros(2 * k + 2 * ne, nk);
            for (c, col) in jac.iter().enumerate() {
                for i in 0..2 * k {
                    a.set(i, c, col[i]);
                }
            }
            for i in 0..2 * ne {
                for c in 0..nk {
                    a.set(2 * k + i, c, e.at(i, c));
                }
            }
            let ekv = e.mul(kv);
            let b: Vec<f64> = r_shots.iter().copied().chain(ey.iter().zip(&ekv).map(|(y, v)| y - v)).collect();
            let wv: Vec<f64> = ww.iter().chain(&ew).copied().collect();
            wls(&a, &b, &wv, ridge).0
        };
        let path_k = |run: &mut Runner, kv: &[f64]| -> Vec<[f64; 2]> { run.path(&with_rows(&rows_of(kv))).into_iter().take(k).collect() };
        let mut kicks = vec![0.0; nk];
        let mut pc = path_k(run, &kicks);
        let mut err = err_of(&pc, &kicks);
        if nk == 0 {
            return (rows_of(&kicks), err);
        }
        let diff = |p: &[[f64; 2]], pc: &[[f64; 2]], h: f64| -> Vec<f64> { (0..2 * k).map(|i| (p[i / 2][i % 2] - pc[i / 2][i % 2]) / h).collect() };
        let resid_of = |pc: &[[f64; 2]]| -> Vec<f64> { (0..2 * k).map(|i| pts_flat[i] - pc[i / 2][i % 2]).collect() };
        let mut basis = vec![];
        for j in 0..nk {
            let mut kv = vec![0.0; nk];
            kv[j] = UNIT;
            basis.push(diff(&path_k(run, &kv), &pc, UNIT));
        }
        let k1 = step(&basis, &resid_of(&pc), &kicks, KICK_RIDGE);
        let p1 = path_k(run, &k1);
        let e1 = err_of(&p1, &k1);
        if e1 < err {
            kicks = k1;
            pc = p1;
            err = e1;
        }
        for _ in 0..4 {
            let mut jac = vec![];
            for j in 0..nk {
                let h = UNIT.max(0.01 * kicks[j].abs());
                let mut kv = kicks.clone();
                kv[j] += h;
                jac.push(diff(&path_k(run, &kv), &pc, h));
            }
            let delta = step(&jac, &resid_of(&pc), &kicks, 1e-6);
            let nkv: Vec<f64> = kicks.iter().zip(&delta).map(|(a, b)| a + b).collect();
            let npc = path_k(run, &nkv);
            let ne_ = err_of(&npc, &nkv);
            if ne_ >= err * 0.999 {
                break;
            }
            kicks = nkv;
            pc = npc;
            err = ne_;
        }
        (rows_of(&kicks), err)
    };

    let mut fin = chosen.clone();
    let (mut rows, mut err) = solve(&mut prof, &mut run, &fin);
    if fixed.is_none() && auto {
        // many layers can cancel each other with big kicks, which the linear search can't
        // see: also try the smaller fine-tuned sets and keep the better one
        for size in [3usize, 2, 1] {
            let alt: [Vec<Spring>; 2] = [0, 1].map(|a| {
                let h = &history[a];
                if h.is_empty() { vec![] } else { h[size.min(h.len()) - 1].clone() }
            });
            if alt == fin {
                continue;
            }
            let (r2, e2) = solve(&mut prof, &mut run, &alt);
            let nl = |sp: &[Vec<Spring>; 2]| sp[0].len() + sp[1].len();
            if e2 < err * if nl(&alt) < nl(&fin) { 1.1 } else { 1.0 } {
                rows = r2;
                err = e2;
                fin = alt;
            }
        }
    }
    let _ = err;
    for a in 0..2 {
        for r in rows[a].iter_mut().skip(locked[a].len()) {
            r[2] = round(r[2], 4);
            r[3] = round(r[2].abs() * variance, 4);
        }
    }

    // variances from per-shot spread targets
    let mut spread_t: Vec<Value> = match req.get("spread") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    };
    let mut spread_info = Value::Null;
    if variance > 0.0 {
        let given = spread_t.clone();
        spread_t = vec![Value::Null; k];
        let (mut acc, mut prev) = (0.0f64, 0usize);
        for i in 1..k {
            if w[i] > 0.0 {
                let gap = (i - prev) as f64;
                let d = (pts[i][0] - pts[prev][0]).hypot(pts[i][1] - pts[prev][1]) / gap;
                acc += d * d * gap;
                prev = i;
            }
            let sd = variance * acc.sqrt();
            spread_t[i] = if i < given.len() && !given[i].is_null() { given[i].clone() } else { json!([sd, sd]) };
        }
    }
    if spread_t.iter().take(run.n).any(|v| !v.is_null()) {
        let sc: Vec<Spring> = cands.iter().copied().filter(|c| (c[2], c[3]) == rec0).collect();
        let (r2, info) = fit_spread(&mut run, &rows, &locked, &spread_t, &with_rows, &sc, &mut prof)?;
        rows = r2;
        spread_info = info;
    }

    let result = with_rows(&rows);
    let full = run.path(&result);
    let miss: Vec<f64> = (0..k).map(|i| (full[i][0] - pts[i][0]).hypot(full[i][1] - pts[i][1])).collect();
    let on: Vec<usize> = (0..k).filter(|&i| w_user[i] > 0.0).collect();
    let m2: Vec<f64> = on.iter().map(|&i| miss[i] * miss[i]).collect();
    let wu: Vec<f64> = on.iter().map(|&i| w_user[i]).collect();
    let rms = average(&m2, &wu).sqrt();
    let masked: Vec<f64> = (0..k).map(|i| if w_user[i] > 0.0 { miss[i] } else { -1.0 }).collect();
    let mut worst = 0;
    for i in 1..k {
        if masked[i] > masked[worst] || (masked[i].is_nan() && !masked[worst].is_nan()) {
            worst = i;
        }
    }
    let sig = run.sigma(&result, 300);
    let (track, settle) = run.track(&result, 3.0);
    let layers = json!({"x": rows[0], "y": rows[1]});
    let recoil = sanitize_recoil(&result).map_err(|e| if e.starts_with("AttributeError: ") { (500, e) } else { value_err(e) })?;
    Ok(clean(json!({
        "recoil": recoil, "group": g, "path": pts_json(&full), "times": run.times, "miss": miss,
        "rms": rms, "worst": worst, "layers": layers,
        "locked": {"x": locked[0].len(), "y": locked[1].len()},
        "sigma": round_pairs(&sig, 4), "spread_fit": spread_info, "track": track, "settle": settle,
        "delay": delay, "shots": run.n, "magsize": run.mag,
    })))
}

/// `_fit_spread`: solve the layers' variances so each shot spreads as asked; adds spread-only
/// layers (no average kick) where the pattern's own layers can't shape it.
fn fit_spread(
    run: &mut Runner, rows: &RowsXY, locked: &RowsXY, spread_t: &[Value], with_rows: &dyn Fn(&RowsXY) -> Value,
    cands: &[Spring], prof: &mut Profiles,
) -> Result<(RowsXY, Value), FitError> {
    let n = run.n.min(spread_t.len());
    let mut tgt = vec![[f64::NAN; 2]; n];
    for (i, v) in spread_t.iter().take(n).enumerate() {
        if !v.is_null() {
            let a = v.as_array().ok_or((500, "TypeError: spread is not a list".to_string()))?;
            if a.len() < 2 {
                return Err((500, "IndexError: list index out of range".into()));
            }
            tgt[i] = [pyf(&a[0])?.max(0.0), pyf(&a[1])?.max(0.0)];
        }
    }
    // spread from everything else (other parts, hip spread, locked layers' variance)
    let quiet: RowsXY = [0, 1].map(|a| {
        rows[a].iter().enumerate().map(|(j, r)| {
            let mut q = r[..3].to_vec();
            q.push(if j < locked[a].len() { r[3] } else { 0.0 });
            q.extend_from_slice(&r[4..6]);
            q
        }).collect()
    });
    let base_var: Vec<[f64; 2]> = run.sigma(&with_rows(&quiet), 400).iter().take(n).map(|s| [s[0] * s[0], s[1] * s[1]]).collect();
    let n = n.min(base_var.len());
    let var_profile = |prof: &mut Profiles, sp: &Spring, a: usize| -> Vec<f64> {
        let r = prof.profile(sp);
        let s2 = prof.scale[a] * prof.scale[a];
        r.iter().take(n).map(|row| {
            let sq: Vec<f64> = row.iter().map(|x| x * x).collect();
            s2 * crate::np::sum(&sq) / 3.0
        }).collect()
    };
    let mut out_rows = rows.clone();
    let mut info = Map::new();
    for (a, col, name) in [(0usize, 1usize, "x"), (1, 0, "y")] {
        let have: Vec<usize> = (0..n).filter(|&i| !tgt[i][col].is_nan()).collect();
        if have.is_empty() {
            continue;
        }
        let want: Vec<f64> = (0..n).map(|i| tgt[i][col] * tgt[i][col] - base_var[i][col]).collect();
        // (true, layer index) for the fitted layers, (false, candidate) for new ones
        let mut cols: Vec<Vec<f64>> = vec![];
        let mut owners: Vec<Result<usize, Spring>> = vec![];
        for j in locked[a].len()..rows[a].len() {
            let r = &rows[a][j];
            cols.push(var_profile(prof, &[r[0], r[1], r[4], r[5]], a));
            owners.push(Ok(j));
        }
        for sp in cands {
            let vp = var_profile(prof, sp, a);
            if vp.iter().all(|x| x.is_finite()) {
                cols.push(vp);
                owners.push(Err(*sp));
            }
        }
        let nc = cols.len();
        let wscale: Vec<f64> = have.iter().map(|&i| 1.0 / (tgt[i][col] * tgt[i][col] + 1e-3)).collect();
        let pen: Vec<f64> = owners.iter().map(|o| if o.is_ok() { 1.0 } else { 1.15 }).collect();
        let b: Vec<f64> = have.iter().zip(&wscale).map(|(&i, ws)| want[i] * ws).collect();
        let design = |sel: &[usize]| -> Mat {
            let mut m = Mat::zeros(have.len(), sel.len());
            for (r, &i) in have.iter().enumerate() {
                for (c, &j) in sel.iter().enumerate() {
                    m.set(r, c, cols[j][i] * wscale[r] / pen[j]);
                }
            }
            m
        };
        let all: Vec<usize> = (0..nc).collect();
        let q: Vec<f64> = nnls(&design(&all), &b, 400).iter().zip(&pen).map(|(q, p)| q / p).collect();
        let new_idx: Vec<usize> = (0..nc).filter(|&i| owners[i].is_err() && q[i] > 0.0).collect();
        let contrib: HashMap<usize, f64> = new_idx.iter().map(|&i| {
            let v: Vec<f64> = have.iter().map(|&r| cols[i][r] * q[i]).collect();
            (i, crate::np::sum(&v))
        }).collect();
        let mut keep_new = new_idx.clone();
        keep_new.sort_by(|x, y| (-contrib[x]).partial_cmp(&-contrib[y]).unwrap_or(std::cmp::Ordering::Equal));
        let room = 3i64.min(MAX_LAYERS as i64 - out_rows[a].len() as i64).max(0) as usize;
        keep_new.truncate(room);
        let sel: Vec<usize> = (0..nc).filter(|&i| owners[i].is_ok()).chain(keep_new).collect();
        let q2 = nnls(&design(&sel), &b, 400);
        let mut q = vec![0.0; nc];
        for (t, &i) in sel.iter().enumerate() {
            q[i] = q2[t] / pen[i];
        }
        for &i in &sel {
            let v = q[i].max(0.0).sqrt();
            match owners[i] {
                Ok(j) => out_rows[a][j][3] = round(v, 4),
                Err(sp) if q[i] > 0.0 => {
                    out_rows[a].push(vec![round(sp[0], 4), round(sp[1], 3), 0.0, round(v, 4), round(sp[2], 4), round(sp[3], 3)]);
                }
                _ => {}
            }
        }
        let pred: Vec<f64> = (0..n).map(|i| {
            let s: f64 = (0..nc).map(|j| cols[j][i] * q[j]).sum();
            np_round((s + base_var[i][col]).max(0.0).sqrt(), 4)
        }).collect();
        let floor: Vec<f64> = (0..n).map(|i| np_round(base_var[i][col].sqrt(), 4)).collect();
        info.insert(name.into(), json!({"floor": floor, "predicted": pred}));
    }
    Ok((out_rows, Value::Object(info)))
}
