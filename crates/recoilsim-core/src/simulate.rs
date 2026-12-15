//! Shot-by-shot recreation of the game's firing and recoil, as recoilsim/simulate.py does it:
//! camera-body, gun-rotation and gun-translation recoil springs kicked every shot, recovery after
//! `delay`, frame-quantised shots, hip-fire spread, pellet and center spread, bullet travel with
//! gravity, and the character's hitboxes. Runs are independent; every random number is drawn in
//! numpy's order, so a seed gives the Python engine's very numbers.

use serde_json::{Value, json};

use crate::gamedata::Config;
use crate::plan::{SimSettings, ShotPlan, firemode_index, plan_shots};
use crate::recoil::{Group, Recoil};
use crate::rng::Generator;
use crate::springs::{ScalarSpring, VecSpringArray};
use crate::value::{jget, jget_or, jnum, jtruthy};

pub const GRAVITY: f64 = -196.2;
pub const BULLET_LIFETIME: f64 = 2.0;
pub const MUZZLE_GAP: f64 = 0.01;

/// (name, cx, cy, half width, half height, precedence)
pub const HITBOXES: [(&str, f64, f64, f64, f64, i32); 6] = [
    ("Head", 0.0, 1.6, 0.5, 0.5, 1),
    ("Torso", 0.0, 0.0, 1.0, 1.0, 2),
    ("Left Arm", -1.5, 0.0, 0.5, 1.0, 3),
    ("Right Arm", 1.5, 0.0, 0.5, 1.0, 3),
    ("Left Leg", -0.5, -2.0, 0.5, 1.0, 4),
    ("Right Leg", 0.5, -2.0, 0.5, 1.0, 4),
];
pub const HITBOX_RADIUS: f64 = 0.1;
/// Where a hit is at all possible (see classify_hit): the boxes' outer edges, their 0.1 margin and
/// a millionth of a stud.
const BODY_HALF_WIDTH: f64 = 1.5 + 0.5 + 0.1 + 1e-6;
const BODY_TOP: f64 = 1.6 + 0.5 + 0.1 + 1e-6;
const BODY_BOTTOM: f64 = -2.0 - 1.0 - 0.1 - 1e-6;
/// Highest precedence number first, so the lower ones overwrite (classify_hits' order).
const HIT_ORDER: [usize; 6] = [4, 5, 2, 3, 1, 0];
/// part index -> "head" 0 / "torso" 1 / "limb" 2
pub const PART_GROUP: [usize; 6] = [0, 1, 2, 2, 2, 2];

pub const AIM_POINTS: [(&str, f64); 6] =
    [("head", 1.6), ("neck", 1.1), ("chest", 0.5), ("torso", 0.0), ("stomach", -0.6), ("legs", -2.0)];
pub const STANCES: [(&str, f64); 3] = [("stand", 0.0), ("crouch", 0.15), ("prone", 0.1)];

pub fn stance_stability(s: &str) -> f64 {
    STANCES.iter().find(|x| x.0 == s).map(|x| x.1).unwrap_or(0.0)
}

pub fn aim_point(s: &str) -> f64 {
    AIM_POINTS.iter().find(|x| x.0 == s).map(|x| x.1).unwrap_or(0.0)
}

/// numpy's maximum / minimum: NaN wins.
#[inline]
pub fn np_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a >= b { a } else { b }
}

#[inline]
pub fn np_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a <= b { a } else { b }
}

type M3 = [[f64; 3]; 3];
const I3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[inline]
fn mm(a: &M3, b: &M3) -> M3 {
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    m
}

#[inline]
fn mv(a: &M3, v: &[f64; 3]) -> [f64; 3] {
    [
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2],
    ]
}

/// Axis-angle -> rotation matrix (CFrameLib.fromAxisAngle; simulate.aa_to_mat).
#[inline]
pub fn aa_to_mat(aa: &[f64; 3]) -> M3 {
    let theta = (aa[0] * aa[0] + aa[1] * aa[1] + aa[2] * aa[2]).sqrt();
    if theta <= 1e-12 {
        return I3;
    }
    let (kx, ky, kz) = (aa[0] / theta, aa[1] / theta, aa[2] / theta);
    let c = theta.cos();
    let s = theta.sin();
    let cc = 1.0 - c;
    [
        [c + kx * kx * cc, kx * ky * cc - kz * s, kx * kz * cc + ky * s],
        [ky * kx * cc + kz * s, c + ky * ky * cc, ky * kz * cc - kx * s],
        [kz * kx * cc - ky * s, kz * ky * cc + kx * s, c + kz * kz * cc],
    ]
}

// ------------------------------------------------------------------ recoil spring group
/// RecoilSprings for one group (camera body / gun rotation / gun translation / camera head).
pub struct RecoilGroup {
    fire: Group,
    rec: Option<Group>,
    pub n: usize,
    pub spr: VecSpringArray,
    last_impulse: f64,
    in_recovery: [bool; 3],
    mean: Vec<f64>,
    var: Vec<f64>,
    has: Vec<f64>,
}

impl RecoilGroup {
    pub fn new(recoil: &Recoil, prefix: &str, aiming: bool, runs: usize) -> RecoilGroup {
        let hip = recoil.group(&format!("hip{prefix}")).cloned().unwrap_or_default();
        let aim = recoil.group(&format!("aim{prefix}")).cloned().unwrap_or_default();
        let rec = recoil.group(&format!("{}{prefix}Recovery", if aiming { "aim" } else { "hip" })).cloned();
        let mut n = 0;
        for j in 0..3 {
            n = n.max(hip.layers(j).len()).max(if aiming { aim.layers(j).len() } else { 0 });
        }
        let n = n.max(1);
        let fire = if aiming { aim.clone() } else { hip.clone() };
        let mut g = RecoilGroup {
            fire,
            rec,
            n,
            spr: VecSpringArray::new(runs, n),
            last_impulse: -1e9,
            in_recovery: [false; 3],
            mean: vec![0.0; n * 3],
            var: vec![0.0; n * 3],
            has: vec![0.0; n * 3],
        };
        g.set_params_from(&hip);
        if aiming {
            g.set_params_from(&aim);
        }
        for j in 0..3 {
            for (i, row) in g.fire.layers(j).iter().enumerate() {
                if i < n && row.len() >= 4 {
                    g.mean[i * 3 + j] = row[2];
                    g.var[i * 3 + j] = row[3];
                    g.has[i * 3 + j] = 1.0;
                }
            }
        }
        g
    }

    fn set_params_from(&mut self, params: &Group) {
        for j in 0..3 {
            for (i, row) in params.layers(j).iter().enumerate() {
                if i < self.n && row.len() >= 2 {
                    self.spr.set_params(i, j, row[0], row[1]);
                }
            }
        }
    }

    pub fn impulse(&mut self, time: f64, mult: f64, rng: &mut Generator) {
        self.spr.advance(time);
        let fire = std::mem::take(&mut self.fire);
        self.set_params_from(&fire);
        self.fire = fire;
        self.in_recovery = [false; 3];
        let ls = self.n * 3;
        for r in 0..self.spr.runs {
            for k in 0..ls {
                let u = rng.random();
                let imp = (self.var[k] * 2.0 * u - self.var[k] + self.mean[k]) * self.has[k];
                let i = r * ls + k;
                self.spr.v[i] += imp * mult;
            }
        }
        self.last_impulse = time;
    }

    /// Once per frame (RecoilSprings:step): axes whose delay has passed switch to recovery.
    pub fn check_recovery(&mut self, time: f64, force_until: Option<f64>) {
        let Some(rec) = self.rec.as_ref() else { return };
        for j in 0..3 {
            if self.in_recovery[j] {
                continue;
            }
            let due = self.last_impulse + rec.delay(j);
            let forced = force_until.is_some_and(|f| due <= f + 1e-9);
            if rec.has(j) && (due < time + 1e-9 || forced) {
                self.spr.advance(time);
                let rows: Vec<Vec<f64>> = rec.layers(j).to_vec();
                for (i, row) in rows.iter().enumerate() {
                    if i < self.n && row.len() >= 2 {
                        self.spr.set_params(i, j, row[0], row[1]);
                    }
                }
                self.in_recovery[j] = true;
            }
        }
    }

    pub fn next_recovery_time(&self) -> f64 {
        let Some(rec) = self.rec.as_ref() else { return f64::INFINITY };
        let mut m = f64::INFINITY;
        for j in 0..3 {
            if rec.has(j) && !self.in_recovery[j] {
                m = m.min(self.last_impulse + rec.delay(j));
            }
        }
        m
    }

    #[inline]
    pub fn position(&mut self, time: f64, r: usize) -> [f64; 3] {
        self.spr.advance(time);
        self.spr.run_sum(r)
    }

    /// The first run's springs now (RecoilSpringGroup.state), for carrying a replay on.
    pub fn state(&self, fps: f64) -> Value {
        let mut out = vec![];
        for j in 0..3 {
            let rows: &[Vec<f64>] = match &self.rec {
                Some(rec) if rec.has(j) && !self.in_recovery[j] => rec.layers(j),
                _ => &[],
            };
            let due = if !rows.is_empty() {
                let d = self.rec.as_ref().unwrap().delay(j);
                Some((((self.last_impulse + d) * fps + 1e-9).floor() + 1.0) / fps)
            } else {
                None
            };
            let mut layers = vec![];
            for i in 0..self.n {
                let k = i * 3 + j;
                let mut row: Vec<Value> = [self.spr.p[k], self.spr.v[k], self.spr.d[k], self.spr.s[k]]
                    .iter()
                    .map(|x| json!(crate::pyround::round(*x, 10)))
                    .collect();
                if i < rows.len() && rows[i].len() >= 2 {
                    row.push(json!(crate::pyround::round(due.unwrap(), 6)));
                    row.push(json!(rows[i][0]));
                    row.push(json!(rows[i][1]));
                }
                layers.push(Value::Array(row));
            }
            out.push(Value::Array(layers));
        }
        Value::Array(out)
    }
}

// ------------------------------------------------------------------ pellets
/// SamplePointGenerator: a 2-D R-sequence through a Marsaglia polar transform.
pub struct GaussianSampler {
    c: (f64, f64),
}

impl Default for GaussianSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl GaussianSampler {
    pub fn new() -> Self {
        let mut phi = 1.0f64;
        for _ in 0..6 {
            let v = phi.powf(3.0);
            phi -= phi * (v - phi - 1.0) / (2.0 * v + 1.0);
        }
        GaussianSampler { c: (1.0 / phi, 1.0 / phi.powf(2.0)) }
    }

    /// The vectorised points(): the first of the next 16 candidates inside the unit disc (or
    /// the first candidate when none is), -> (x, y, new index).
    #[inline]
    pub fn point(&self, index: i64) -> (f64, f64, i64) {
        let mut pick = None;
        for k in 1..=16i64 {
            let cand = index + k;
            let a = (self.c.0 * cand as f64) % 1.0;
            let b = (self.c.1 * cand as f64) % 1.0;
            let x = 2.0 * a - 1.0;
            let y = 2.0 * b - 1.0;
            let r = x * x + y * y;
            if r > 0.0 && r < 1.0 {
                pick = Some((x, y, r, cand));
                break;
            }
            if k == 1 {
                pick = pick.or(Some((x, y, r, cand)));
            }
        }
        let (x, y, r, cand) = pick.unwrap();
        let m = (-(1.0 - r).ln() / r).sqrt();
        (m * x, m * y, cand)
    }
}

// ------------------------------------------------------------------ bullets
#[inline]
pub fn target_plane(oz: f64, distance: f64) -> f64 {
    np_min(-distance, oz - MUZZLE_GAP)
}

/// Smallest positive t with o + v t + a t^2 / 2 = target (inf when none).
#[inline]
pub fn time_to_plane(o: f64, v: f64, a: f64, target: f64) -> f64 {
    let t = if a.abs() < 1e-9 {
        (target - o) / v
    } else {
        let aa = 0.5 * a;
        let b = v;
        let c = o - target;
        let disc = b * b - 4.0 * aa * c;
        if disc < 0.0 {
            f64::INFINITY
        } else {
            let sq = np_max(disc, 0.0).sqrt();
            let t1 = (-b - sq) / (2.0 * aa);
            let t2 = (-b + sq) / (2.0 * aa);
            if t1 > 0.0 && (t1 < t2 || t2 <= 0.0) { t1 } else { t2 }
        }
    };
    if t > 0.0 { t } else { f64::INFINITY }
}

/// Hitbox index of an impact relative to the aim point, or -1.
#[inline]
pub fn classify_hit(x: f64, y: f64, target_cy: f64) -> i8 {
    let lim = HITBOX_RADIUS * HITBOX_RADIUS + 1e-12;
    // well clear of the body (every box plus its 0.1 margin, plus a millionth of a stud for
    // rounding): nothing is hit, as the boxes below would find (NaN too)
    let ry = y - target_cy;
    if !(x.abs() <= BODY_HALF_WIDTH && (BODY_BOTTOM..=BODY_TOP).contains(&ry)) {
        return -1;
    }
    // the last box in HIT_ORDER that's hit wins (classify_hits overwrites): looked at from the
    // end, the first one hit
    for &i in HIT_ORDER.iter().rev() {
        let (_, cx, cy, hw, hh, _) = HITBOXES[i];
        let dx = np_max((x - cx).abs() - hw, 0.0);
        let dy = np_max((y - (cy + target_cy)).abs() - hh, 0.0);
        if dx * dx + dy * dy < lim {
            return i as i8;
        }
    }
    -1
}

/// The damage curve at a distance (simulate.interpolate_damage); graph as (distance, damage).
pub fn interpolate_damage(graph: &[(f64, f64)], dist: f64) -> f64 {
    if graph.is_empty() {
        return 0.0;
    }
    for (i, pt) in graph.iter().enumerate() {
        if dist < pt.0 {
            if i == 0 {
                return pt.1;
            }
            let prev = graph[i - 1];
            let a = (dist - prev.0) / (pt.0 - prev.0);
            return (1.0 - a) * prev.1 + a * pt.1;
        }
    }
    graph[graph.len() - 1].1
}

/// The compiled damage curve as (distance, damage) points, in the data's order.
pub fn damage_graph(cfg: &Config) -> Vec<(f64, f64)> {
    match cfg.stats.get("damageGraph") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| (p.get("distance").and_then(jnum).unwrap_or(0.0), p.get("damage").and_then(jnum).unwrap_or(0.0)))
            .collect(),
        _ => vec![],
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DmgValues {
    pub base: f64,
    pub head: f64,
    pub torso: f64,
    pub limb: f64,
}

/// The first shot's rays (keep_rays): origins (runs), velocities and accelerations (runs x pellets).
#[derive(Clone, Debug, Default)]
pub struct Rays {
    pub o: Vec<[f64; 3]>,
    pub vel: Vec<[f64; 3]>,
    pub acc: Vec<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub struct SimResult {
    pub plan: ShotPlan,
    pub runs: usize,
    pub shots: usize,
    pub pellets: usize,
    /// (runs, shots, pellets, 2): studs from the aim point, x right, y up
    pub impacts: Vec<f64>,
    /// (runs, shots, pellets): hitbox index or -1
    pub parts: Vec<i8>,
    pub damage: Vec<f64>,
    pub travel_time: Vec<f64>,
    pub track: Vec<Vec<f64>>,
    pub target_cy: f64,
    pub dmg_values: DmgValues,
    pub tail: Option<Value>,
    pub rays: Option<Rays>,
}

impl SimResult {
    #[inline]
    pub fn idx(&self, r: usize, s: usize, p: usize) -> usize {
        (r * self.shots + s) * self.pellets + p
    }
}

/// A seed's 32-bit words plus a small number (the camera-head stream is seed + 7919).
pub fn seed_plus(words: &[u32], add: u32) -> Vec<u32> {
    let mut out = words.to_vec();
    let mut carry = add as u64;
    for w in out.iter_mut() {
        if carry == 0 {
            break;
        }
        let s = *w as u64 + carry;
        *w = s as u32;
        carry = s >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

struct Ev {
    t: f64,
    key: f64,
    order: i32,
    kind: u8, // 0 sample, 1 track, 2 impulse
    i: usize,
}

pub fn simulate(cfg: &Config, st: &SimSettings) -> SimResult {
    let stats = &cfg.stats;
    let seed = st.seed.clone().unwrap_or_else(|| vec![0]);
    let mut rng = Generator::from_words(&seed);
    let rr = st.runs.max(1);
    let plan = plan_shots(cfg, st);
    let n = plan.fire_times.len();

    let aiming = st.aiming;
    let recoil = &cfg.recoil;
    let mut cam = RecoilGroup::new(recoil, "CameraBody", aiming, rr);
    let mut rot = RecoilGroup::new(recoil, "Rotation", aiming, rr);
    let mut trans = RecoilGroup::new(recoil, "Translation", aiming, rr);
    let mut head = if st.record_track { Some(RecoilGroup::new(recoil, "CameraHead", aiming, rr)) } else { None };
    let mut head_rng = Generator::from_words(&seed_plus(&seed, 7919));

    let stability = stance_stability(&st.stance);
    let fidx = firemode_index(stats, st);
    let fm_stab = match stats.get("firemodestability") {
        Some(Value::Array(a)) if fidx < a.len() => a[fidx].clone(),
        _ => json!(0.0),
    };
    let fm_stab = if jtruthy(&fm_stab) { jnum(&fm_stab).unwrap_or(0.0) } else { 0.0 };
    let mult = (1.0 - fm_stab) * (1.0 - stability);

    let hip = !aiming;
    let mut spread_spring = VecSpringArray::new(rr, 1);
    let hfs = jget_or(stats, "hipfirestability", 0.7);
    let hfr = jget_or(stats, "hipfirespreadrecover", 1.0);
    for j in 0..3 {
        spread_spring.set_params(0, j, hfs, hfr);
    }
    let crosssize = jget_or(stats, "crosssize", 1.0);
    let mut cross = ScalarSpring::new(crosssize, jget_or(stats, "crossdamper", 0.8), jget_or(stats, "crossspeed", 10.0), Some(crosssize));
    let hipfirespread = jget_or(stats, "hipfirespread", 0.0);
    let hipfirerecover = jget_or(stats, "hipfirespreadrecover", 0.0);
    let crossexp = jget_or(stats, "crossexpansion", 0.0);

    let pellets = (jget_or(stats, "pelletcount", 1.0) as i64).max(1) as usize;
    let spread = jget(stats, "spread").filter(|x| *x != 0.0 && stats.get("spread").is_some_and(jtruthy));
    let centerspread = jget_or(stats, "centerspread", 0.0);
    let choke = jtrue_any(stats.get("choke"));
    let xbias = if choke { jget_or(stats, "xbias", 1.0) } else { 1.0 };
    let ybias = if choke { jget_or(stats, "ybias", 1.0) } else { 1.0 };
    let sampler = GaussianSampler::new();
    let mut sample_idx: Vec<i64> = (0..rr).map(|_| rng.integers(0, 100000)).collect();

    let dd = st.distance;
    let speed = jget_or(stats, "bulletspeed", 2000.0);
    let baccel = jget_or(stats, "bulletaccel", 0.0);
    let g = if st.gravity { GRAVITY } else { 0.0 };
    let target_cy = -(st.aim_offset.unwrap_or_else(|| aim_point(&st.aim_point)));

    let total = rr * n * pellets;
    let mut impacts = vec![0.0; total * 2];
    let mut ttime = vec![0.0; total];
    let mut track: Vec<Vec<f64>> = vec![];
    let mut rays: Option<Rays> = None;

    // events: within a frame, sample (0) -> recovery / track (1) -> impulse (2)
    let mut events: Vec<Ev> = Vec::with_capacity(2 * n);
    let key9 = |t: f64| crate::pyround::round(t, 9);
    for i in 0..n {
        events.push(Ev { t: plan.sample_times[i], key: key9(plan.sample_times[i]), order: 0, kind: 0, i });
        events.push(Ev { t: plan.impulse_times[i], key: key9(plan.impulse_times[i]), order: 2, kind: 2, i });
    }
    if st.record_track && (n > 0 || st.track_end.is_some_and(|x| x != 0.0)) {
        let mut end = if n > 0 { plan.sample_times[n - 1].max(plan.impulse_times[n - 1]) + 0.6 } else { 0.0 };
        if let Some(te) = st.track_end.filter(|x| *x != 0.0) {
            end = end.max(te);
        }
        let mut f = (st.track_start.unwrap_or(0.0) * st.fps).floor().max(0.0) as i64;
        let mut shots: Vec<f64> = plan.impulse_times.clone();
        shots.sort_by(|a, b| a.partial_cmp(b).unwrap());
        shots.dedup();
        while f as f64 / st.fps <= end {
            let tf = f as f64 / st.fps;
            let i = shots.partition_point(|x| *x <= tf) as i64 - 1;
            let busy = (i >= 0 && tf - shots[i as usize] < 0.6)
                || ((i + 1) < shots.len() as i64 && shots[(i + 1) as usize] - tf < 0.05);
            if busy || f % 4 == 0 {
                events.push(Ev { t: tf, key: key9(tf), order: 1, kind: 1, i: f as usize });
            }
            f += 1;
        }
    }
    events.sort_by(|a, b| a.key.partial_cmp(&b.key).unwrap().then(a.order.cmp(&b.order)));

    // where bullets leave the gun (the barrel at the hip, the sight aimed), else the camera
    let fp = cfg.pose.as_ref().and_then(|p| if aiming { p.aim.clone() } else { p.hip.clone() });
    let fps = st.fps;

    fn apply_recovery_until(groups: [&mut RecoilGroup; 3], time: f64, fps: f64) {
        for gp in groups {
            let mut guard = 0;
            loop {
                guard += 1;
                let tr = gp.next_recovery_time();
                if tr == f64::INFINITY || guard > 10_000 {
                    break;
                }
                let fr = (tr * fps + 1e-9).floor() + 1.0;
                let ft = fr / fps;
                if ft > time + 1e-9 {
                    break;
                }
                let before = gp.next_recovery_time();
                gp.check_recovery(ft, None);
                if gp.next_recovery_time() == before {
                    gp.check_recovery(ft, Some(before));
                }
            }
        }
    }

    let mut local = vec![[0.0f64; 3]; pellets];
    for ev in events.iter() {
        let time = ev.t;
        match ev.kind {
            0 => {
                let i = ev.i;
                apply_recovery_until([&mut cam, &mut rot, &mut trans], time - 1e-6, fps);
                cam.spr.advance(time);
                if hip {
                    spread_spring.advance(time);
                }
                rot.spr.advance(time);
                trans.spr.advance(time);
                let (cxs, cys) = if centerspread > 0.0 {
                    let ang: Vec<f64> = (0..rr).map(|_| rng.random() * std::f64::consts::TAU).collect();
                    let rad: Vec<f64> = (0..rr).map(|_| rng.random().sqrt() * centerspread).collect();
                    (
                        (0..rr).map(|r| rad[r] * ang[r].cos()).collect::<Vec<f64>>(),
                        (0..rr).map(|r| rad[r] * ang[r].sin()).collect::<Vec<f64>>(),
                    )
                } else {
                    (vec![], vec![])
                };
                let keep = i == 0 && st.keep_rays;
                let mut ry = Rays::default();
                for r in 0..rr {
                    let mc = aa_to_mat(&cam.spr.run_sum(r));
                    let rs = if hip { aa_to_mat(&spread_spring.run_sum(r)) } else { I3 };
                    let rrm = aa_to_mat(&rot.spr.run_sum(r));
                    let tp = trans.spr.run_sum(r);
                    let (m, o) = match &fp {
                        Some(f) => {
                            let rw = mv(&rrm, &f.w);
                            let local_pt = [tp[0] + rw[0], tp[1] + rw[1], tp[2] + rw[2]];
                            let a = mv(&f.ra, &mv(&rs, &local_pt));
                            let o = mv(&mc, &[f.p[0] + a[0], f.p[1] + a[1], f.p[2] + a[2]]);
                            let m = mm(&mm(&mm(&mm(&mc, &f.ra), &rs), &rrm), &f.rf);
                            (m, o)
                        }
                        None => {
                            let mb = if hip { mm(&mc, &rs) } else { mc };
                            (mm(&mb, &rrm), mv(&mb, &tp))
                        }
                    };
                    let spread_dir = spread.is_some() || centerspread > 0.0;
                    for (k, l) in local.iter_mut().enumerate() {
                        let dk = if spread_dir {
                            *l = [0.0, 0.0, 0.0];
                            if centerspread > 0.0 {
                                l[0] = cxs[r];
                                l[1] = cys[r];
                            }
                            if let Some(sp) = spread {
                                let (sx, sy, ni) = sampler.point(sample_idx[r]);
                                sample_idx[r] = ni;
                                l[0] += sp * xbias * sx;
                                l[1] += sp * ybias * sy;
                            }
                            l[2] = -1.0;
                            let nrm = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
                            let u = [l[0] / nrm, l[1] / nrm, l[2] / nrm];
                            mv(&m, &u)
                        } else {
                            let _ = k;
                            [-m[0][2], -m[1][2], -m[2][2]]
                        };
                        let vel = [speed * dk[0], speed * dk[1], speed * dk[2]];
                        let acc = [baccel * dk[0] + 0.0, baccel * dk[1] + g, baccel * dk[2] + 0.0];
                        let tt = time_to_plane(o[2], vel[2], acc[2], target_plane(o[2], dd));
                        let bi = (r * n + i) * pellets + k;
                        impacts[bi * 2] = o[0] + vel[0] * tt + 0.5 * acc[0] * tt * tt;
                        impacts[bi * 2 + 1] = o[1] + vel[1] * tt + 0.5 * acc[1] * tt * tt;
                        ttime[bi] = tt;
                        if keep {
                            ry.vel.push(vel);
                            ry.acc.push(acc);
                        }
                    }
                    if keep {
                        ry.o.push(o);
                    }
                }
                // pellets are sampled run by run here, pellet by pellet in Python: the
                // sampler is deterministic per run, so the points are the same
                if keep {
                    rays = Some(ry);
                }
            }
            2 => {
                apply_recovery_until([&mut cam, &mut rot, &mut trans], time, fps);
                let cmult = if st.controller { 0.5 } else { 1.0 };
                cam.impulse(time, mult * cmult, &mut rng);
                rot.impulse(time, mult, &mut rng);
                trans.impulse(time, mult, &mut rng);
                if let Some(h) = head.as_mut() {
                    h.check_recovery(time, None);
                    h.impulse(time, mult * cmult, &mut head_rng);
                }
                if hip {
                    let cs = cross.pos(time);
                    spread_spring.advance(time);
                    let kick = 0.5 * (1.0 - stability) * hipfirespread * hipfirerecover * cs / crosssize;
                    for r in 0..rr {
                        let a = rng.random() * 2.0 - 1.0;
                        let b = rng.random() * 2.0 - 1.0;
                        spread_spring.v[r * 3] += kick * a;
                        spread_spring.v[r * 3 + 1] += kick * b;
                    }
                    cross.advance(time);
                    cross.v += crossexp;
                }
            }
            _ => {
                apply_recovery_until([&mut cam, &mut rot, &mut trans], time, fps);
                cam.spr.advance(time);
                if hip {
                    spread_spring.advance(time);
                }
                rot.spr.advance(time);
                trans.spr.advance(time);
                let body = cam.spr.run_sum(0);
                let rp = rot.spr.run_sum(0);
                let tp = trans.spr.run_sum(0);
                let mut mb = aa_to_mat(&body);
                let sp = if hip { spread_spring.run_sum(0) } else { [0.0; 3] };
                if hip {
                    mb = mm(&mb, &aa_to_mat(&sp));
                }
                let m = mm(&mb, &aa_to_mat(&rp));
                let d = [-m[0][2], -m[1][2], -m[2][2]];
                let tt = dd / (-d[2]).max(1e-6);
                let hp = match head.as_mut() {
                    Some(h) => {
                        h.check_recovery(time, None);
                        h.position(time, 0)
                    }
                    None => [0.0; 3],
                };
                let mut row = vec![crate::pyround::round(time, 4), d[0] * tt, d[1] * tt];
                for v in body.iter().chain(rp.iter()).chain(tp.iter()).chain(sp.iter()).chain(hp.iter()) {
                    row.push(crate::pyround::round(*v, 6));
                }
                track.push(row);
            }
        }
    }

    let tail = if !track.is_empty() {
        let sp1: Value = if hip {
            Value::Array(
                (0..3)
                    .map(|j| {
                        json!([[
                            crate::pyround::round(spread_spring.p[j], 10),
                            crate::pyround::round(spread_spring.v[j], 10),
                            crate::pyround::round(spread_spring.d[j], 10),
                            crate::pyround::round(spread_spring.s[j], 10)
                        ]])
                    })
                    .collect(),
            )
        } else {
            json!([[], [], []])
        };
        Some(json!({
            "t": events.last().unwrap().t, "body": cam.state(fps), "rot": rot.state(fps),
            "trans": trans.state(fps), "head": head.as_ref().map(|h| h.state(fps)), "spread": sp1
        }))
    } else {
        None
    };

    // hits & damage
    let graph = damage_graph(cfg);
    let base_dmg = interpolate_damage(&graph, dd);
    let mh = jget_or(stats, "multhead", 1.0);
    let mt = jget_or(stats, "multtorso", 1.0);
    let ml = jget_or(stats, "multlimb", 1.0);
    let mult_by_part = [mh, mt, ml, ml, ml, ml, 0.0];
    let mut parts = vec![-1i8; total];
    let mut damage = vec![0.0; total];
    for b in 0..total {
        let p = classify_hit(impacts[b * 2], impacts[b * 2 + 1], target_cy);
        let ok = ttime[b] <= BULLET_LIFETIME;
        damage[b] = if p >= 0 && ok { base_dmg * mult_by_part[p as usize] } else { 0.0 };
        parts[b] = if ok { p } else { -1 };
    }
    SimResult {
        plan,
        runs: rr,
        shots: n,
        pellets,
        impacts,
        parts,
        damage,
        travel_time: ttime,
        track,
        target_cy,
        dmg_values: DmgValues { base: base_dmg, head: base_dmg * mh, torso: base_dmg * mt, limb: base_dmg * ml },
        tail,
        rays,
    }
}

fn jtrue_any(v: Option<&Value>) -> bool {
    v.is_some_and(jtruthy)
}
