//! Turns raw simulation output into the numbers the page shows and the search ranks by, as
//! recoilsim/analysis.py does.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::gamedata::Config;
use crate::np;
use crate::plan::SimSettings;
use crate::simulate::{
    BULLET_LIFETIME, PART_GROUP, SimResult, classify_hit, simulate, target_plane, time_to_plane,
};
use crate::value::{jget_or, jnum};

pub const MISS_CAP: f64 = 25.0;
pub const ONESHOT_CHANCE: f64 = 0.8;
pub const ONESHOT_MAX: f64 = 2000.0;
pub const STK_STEP: f64 = 1e4;
/// where the one-shot ranges aim (target_cy as in simulate: minus the aim height)
pub const ONESHOT_TARGETS: [(&str, f64); 3] = [("head", -1.6), ("torso", 0.0), ("limb", 2.0)];

pub fn oneshot_target(part: &str) -> f64 {
    ONESHOT_TARGETS.iter().find(|x| x.0 == part).map(|x| x.1).unwrap_or(0.0)
}

/// The deterministic average recoil path (every impulse at its mean): per shot (x, y).
/// With `track`, also the replay track and its tail.
pub fn mean_path(cfg: &Config, st: &SimSettings, track: bool) -> (Vec<[f64; 2]>, Vec<Vec<f64>>, Option<Value>) {
    let mut det = cfg.clone();
    det.pose = None; // the barrel's fixed offset isn't recoil
    det.recoil = cfg.recoil.without_variance();
    det.stats.insert("pelletcount".into(), json!(1));
    det.stats.insert("spread".into(), Value::Null);
    det.stats.insert("centerspread".into(), Value::Null);
    det.stats.insert("hipfirespread".into(), json!(0));
    let mut s2 = st.clone();
    s2.runs = 1;
    s2.gravity = false;
    s2.record_track = track;
    let res = simulate(&det, &s2);
    let path = (0..res.shots).map(|s| { let i = res.idx(0, s, 0); [res.impacts[i * 2], res.impacts[i * 2 + 1]] }).collect();
    (path, res.track, res.tail)
}

pub fn apply_compensation(res: &mut SimResult, path: &[[f64; 2]], amount: f64) {
    if amount <= 0.0 || path.is_empty() {
        return;
    }
    let dv = res.dmg_values;
    let mult = [dv.head, dv.torso, dv.limb, dv.limb, dv.limb, dv.limb, 0.0];
    for r in 0..res.runs {
        for s in 0..res.shots {
            let (sx, sy) = (path[s][0] * amount, path[s][1] * amount);
            for p in 0..res.pellets {
                let b = res.idx(r, s, p);
                res.impacts[b * 2] -= sx;
                res.impacts[b * 2 + 1] -= sy;
                let mut part = classify_hit(res.impacts[b * 2], res.impacts[b * 2 + 1], res.target_cy);
                if res.travel_time[b] > 2.0 || res.travel_time[b].is_nan() {
                    part = -1;
                }
                res.parts[b] = part;
                res.damage[b] = if part >= 0 { mult[part as usize] } else { 0.0 };
            }
        }
    }
}

pub struct KillStats {
    pub kill_rate: f64,
    pub ttk: Vec<f64>,
    pub stk: Vec<f64>,
    pub mag_damage: Vec<f64>,
}

/// Per-run time to kill and shots to kill.
pub fn kill_stats(res: &SimResult, health: f64) -> KillStats {
    let (rr, ss, pp) = (res.runs, res.shots, res.pellets);
    let t0 = res.plan.sample_times.first().copied().unwrap_or(0.0);
    let mut ttk = vec![f64::NAN; rr];
    let mut stk = vec![f64::NAN; rr];
    let mut mag = vec![0.0; rr];
    let mut kills = 0usize;
    let mut per_shot = vec![0.0; ss];
    for r in 0..rr {
        for (s, ps) in per_shot.iter_mut().enumerate() {
            let b = res.idx(r, s, 0);
            *ps = np::sum(&res.damage[b..b + pp]);
        }
        mag[r] = np::sum(&per_shot);
        let mut cum = 0.0;
        for s in 0..ss {
            cum += per_shot[s];
            if cum >= health - 1e-9 {
                kills += 1;
                let b = res.idx(r, s, 0);
                let tt = &res.travel_time[b..b + pp];
                let fin: Vec<f64> = tt.iter().map(|x| if x.is_finite() { *x } else { 0.0 }).collect();
                let n_ok = tt.iter().filter(|x| x.is_finite()).count();
                let travel = if n_ok > 0 { np::sum(&fin) / n_ok.max(1) as f64 } else { 0.0 };
                ttk[r] = res.plan.sample_times[s] - t0 + travel;
                stk[r] = (s + 1) as f64;
                break;
            }
        }
    }
    KillStats { kill_rate: kills as f64 / rr as f64, ttk, stk, mag_damage: mag }
}

/// Average distance (studs) of every bullet from the aim point, per run.
pub fn aim_error(res: &SimResult) -> Vec<f64> {
    let per = res.shots * res.pellets;
    let mut d = vec![0.0; per];
    (0..res.runs)
        .map(|r| {
            for (k, dk) in d.iter_mut().enumerate() {
                let b = r * per + k;
                let h = res.impacts[b * 2].hypot(res.impacts[b * 2 + 1]);
                *dk = if h.is_finite() && res.travel_time[b] <= 2.0 { if h < MISS_CAP || h.is_nan() { h } else { MISS_CAP } } else { MISS_CAP };
            }
            np::sum(&d) / per as f64
        })
        .collect()
}

/// One number per run for a goal (lower is better for ttk / accuracy, higher for the others).
pub fn score_runs(res: &SimResult, health: f64, metric: &str) -> Result<(Vec<f64>, KillStats), String> {
    let ks = kill_stats(res, health);
    let st = &res.plan.sample_times;
    let dur = if st.is_empty() { 0.0 } else { st[st.len() - 1] - st[0] };
    let per = (res.shots * res.pellets) as f64;
    let scores = match metric {
        "ttk" => ks.ttk.iter().map(|t| if t.is_nan() { dur + 1.0 } else { *t }).collect(),
        "damage" => ks.mag_damage.clone(),
        "dps" => {
            let d = dur.max(1e-3);
            let fr = res.plan.firerates.first().copied().unwrap_or(600.0).max(1e-6);
            ks.mag_damage.iter().map(|m| m / (d + 60.0 / fr)).collect()
        }
        "accuracy" => aim_error(res),
        "hits" | "headshots" => {
            let want0 = metric == "headshots";
            let n = res.shots * res.pellets;
            (0..res.runs)
                .map(|r| {
                    let c = res.parts[r * n..(r + 1) * n].iter().filter(|p| if want0 { **p == 0 } else { **p >= 0 }).count();
                    c as f64 / per
                })
                .collect()
        }
        m => return Err(format!("ValueError: {m}")),
    };
    Ok((scores, ks))
}

/// The damage curve's points sorted by distance (as numpy arrays), or [0], [0] without one.
fn sorted_graph(cfg: &Config) -> (Vec<f64>, Vec<f64>) {
    let mut g = crate::simulate::damage_graph(cfg);
    g.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if g.is_empty() {
        return (vec![0.0], vec![0.0]);
    }
    (g.iter().map(|p| p.0).collect(), g.iter().map(|p| p.1).collect())
}

fn mults(stats: &Map<String, Value>) -> (f64, f64, f64) {
    (jget_or(stats, "multhead", 1.0), jget_or(stats, "multtorso", 1.0), jget_or(stats, "multlimb", 1.0))
}

/// Most damage one shot can do to each part (every pellet on it, at the closest range):
/// (head, torso, limb).
pub fn one_shot_damage(stats: &Map<String, Value>) -> [f64; 3] {
    let top = match stats.get("damageGraph") {
        Some(Value::Array(a)) => a.iter().filter_map(|p| p.get("damage").and_then(jnum)).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| if x > m { x } else { m }))),
        _ => None,
    }
    .unwrap_or(0.0);
    let pellets = jget_or(stats, "pelletcount", 1.0).trunc();
    let (mh, mt, ml) = mults(stats);
    [top * mh * pellets, top * mt * pellets, top * ml * pellets]
}

pub fn one_shot_damage_json(stats: &Map<String, Value>) -> Value {
    let d = one_shot_damage(stats);
    json!({"head": d[0], "torso": d[1], "limb": d[2]})
}

fn part_i(part: &str) -> usize {
    match part {
        "head" => 0,
        "torso" => 1,
        _ => 2,
    }
}

/// Fewest shots that kill with every shot on `part` at the gun's best range.
pub fn best_stk(stats: &Map<String, Value>, health: f64, part: &str) -> Option<i64> {
    let d = one_shot_damage(stats)[part_i(part)];
    if d > 0.0 { Some((health / d - 1e-9).ceil() as i64) } else { None }
}

/// A one-shot / STK range profile.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub bands: Vec<(f64, Option<f64>)>,
    pub coverage: f64,
    pub reach: f64,
    pub pointblank: f64,
    pub avg: f64,
    pub bands50: Vec<(f64, Option<f64>)>,
    /// per run kills on the grid (runs x grid), with keep_matrix
    pub k: Option<(usize, usize, Vec<bool>)>,
    pub step: f64,
}

impl Profile {
    pub fn get(&self, mode: &str) -> f64 {
        match mode {
            "reach" => self.reach,
            "pointblank" => self.pointblank,
            _ => self.coverage,
        }
    }
}

fn bands_from(d: &[f64], p: &[f64], thr: f64, refine: &mut dyn FnMut(f64, f64, bool) -> f64, max_dist: f64) -> Vec<(f64, Option<f64>)> {
    let on: Vec<bool> = p.iter().map(|x| *x >= thr - 1e-12).collect();
    let mut bands = vec![];
    let n = d.len();
    let mut i = 0;
    while i < n {
        if !on[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && on[j + 1] {
            j += 1;
        }
        let a = if i == 0 { 0.0 } else { refine(d[i - 1], d[i], true) };
        let b = if j == n - 1 && d[n - 1] >= max_dist - 1e-9 {
            None
        } else if j + 1 < n {
            Some(refine(d[j], d[j + 1], false))
        } else {
            Some(d[j])
        };
        bands.push((a, b));
        i = j + 1;
    }
    bands
}

fn summarise_bands(bands: &[(f64, Option<f64>)], max_dist: f64) -> (f64, f64, f64) {
    let mut coverage = 0.0;
    for (a, b) in bands {
        coverage += b.unwrap_or(max_dist) - a;
    }
    let reach = bands.iter().map(|(_, b)| b.unwrap_or(max_dist)).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| if x > m { x } else { m }))).unwrap_or(0.0);
    let pointblank = bands.iter().find(|(a, _)| *a == 0.0).map(|(_, b)| b.unwrap_or(max_dist)).unwrap_or(0.0);
    (coverage, reach, pointblank)
}

/// Where `k` shots (every pellet on `part`) still kill, from the damage curve (analysis.stk_profile).
pub fn stk_profile(cfg: &Config, health: f64, part: &str, k: i64) -> Profile {
    let max_dist = ONESHOT_MAX;
    let step = 0.25;
    let stats = &cfg.stats;
    let (gx, gy) = sorted_graph(cfg);
    let (mh, mt, ml) = mults(stats);
    let mult = [mh, mt, ml][part_i(part)];
    let pellets = jget_or(stats, "pelletcount", 1.0).trunc();
    let end = max_dist.min(jget_or(stats, "bulletspeed", 2000.0) * BULLET_LIFETIME);
    let ok = |d: f64| np::interp(d, &gx, &gy) * mult * pellets * k as f64 >= health - 1e-9;
    let last = gx[gx.len() - 1].min(end);
    let mut d = np::arange(0.0, last + step, step);
    d.push(end);
    let mut d: Vec<f64> = d.into_iter().map(|x| x.max(0.0).min(end)).collect();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap());
    d.dedup();
    let mut p: Vec<f64> = d.iter().map(|x| if ok(*x) { 1.0 } else { 0.0 }).collect();
    if end < max_dist {
        d.push(max_dist);
        p.push(0.0);
    }
    let mut refine = |mut lo: f64, mut hi: f64, rising: bool| {
        for _ in 0..30 {
            let mid = 0.5 * (lo + hi);
            if (ok(mid) && mid <= end) == rising {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        0.5 * (lo + hi)
    };
    let bands = bands_from(&d, &p, 0.5, &mut refine, max_dist);
    let (coverage, reach, pointblank) = summarise_bands(&bands, max_dist);
    Profile { bands: bands.clone(), coverage, reach, pointblank, avg: coverage, bands50: bands, k: None, step: 0.0 }
}

/// Each run's first-shot damage at a distance, kept for one simulation's one-shot profiles: the
/// same distances come up again and again (each shots-to-kill a shotgun's First STK tries, the
/// 50 % bands after the chance's own, the bisections' first steps), and the damage doesn't depend
/// on how many shots kill. Keyed by (target height, distance) as exact bits; a run's damage doesn't
/// depend on how many runs are used either, so a list for more runs serves fewer.
pub type OneShotMemo = HashMap<(u64, u64), Vec<f64>>;

/// kills(d) for the first shot's rays: does each run's first shot (or `shots` shots, the next
/// runs' first shots after it) kill at distance d.
struct OneShotKills<'a> {
    rays: &'a crate::simulate::Rays,
    runs: usize,
    pellets: usize,
    gx: Vec<f64>,
    gy: Vec<f64>,
    mult: [f64; 7],
    health: f64,
    target_cy: f64,
    shots: usize,
    dmgs: Vec<f64>,
    memo: &'a mut OneShotMemo,
}

impl OneShotKills<'_> {
    /// Each run's first-shot damage at d (worked out once per distance).
    fn per_run(&mut self, d: f64) -> &[f64] {
        let key = (self.target_cy.to_bits(), d.to_bits());
        if self.memo.get(&key).is_none_or(|p| p.len() < self.runs) {
            let per = self.damage_at(d);
            self.memo.insert(key, per);
        }
        &self.memo[&key][..self.runs]
    }

    fn damage_at(&mut self, d: f64) -> Vec<f64> {
        let mut per = vec![0.0; self.runs];
        let base = np::interp(d, &self.gx, &self.gy);
        let pp = self.pellets;
        for r in 0..self.runs {
            let o = self.rays.o[r];
            let plane = target_plane(o[2], d);
            for k in 0..pp {
                let vel = self.rays.vel[r * pp + k];
                let acc = self.rays.acc[r * pp + k];
                let tt = time_to_plane(o[2], vel[2], acc[2], plane);
                let x = o[0] + vel[0] * tt + 0.5 * acc[0] * tt * tt;
                let y = o[1] + vel[1] * tt + 0.5 * acc[1] * tt * tt;
                let part = classify_hit(x, y, self.target_cy);
                let ok = part >= 0 && tt <= BULLET_LIFETIME;
                self.dmgs[k] = if ok { base * self.mult[part as usize] } else { 0.0 };
            }
            per[r] = np::sum(&self.dmgs);
        }
        per
    }

    fn kills(&mut self, d: f64) -> Vec<bool> {
        let (n, shots, health) = (self.runs, self.shots, self.health);
        let per = self.per_run(d);
        (0..n)
            .map(|r| {
                let tot = if shots > 1 {
                    let mut s = 0.0;
                    for j in 0..shots {
                        s += per[(r + j) % n];
                    }
                    s
                } else {
                    per[r]
                };
                tot >= health - 1e-9
            })
            .collect()
    }
    fn share(&mut self, d: f64) -> f64 {
        let k = self.kills(d);
        k.iter().filter(|x| **x).count() as f64 / k.len() as f64
    }
}

/// Where the first shot one-shots (or `shots` shots kill): analysis.one_shot_profile.
#[allow(clippy::too_many_arguments)]
pub fn one_shot_profile(
    res: &SimResult,
    cfg: &Config,
    health: f64,
    target_cy: f64,
    chance: f64,
    keep_matrix: bool,
    runs: Option<usize>,
    shots: usize,
) -> Result<Profile, String> {
    one_shot_profile_memo(res, cfg, health, target_cy, chance, keep_matrix, runs, shots, &mut OneShotMemo::new())
}

/// one_shot_profile with the damage at each distance kept in `memo` (for more profiles of the
/// same simulation: the same answers, sooner).
#[allow(clippy::too_many_arguments)]
pub fn one_shot_profile_memo(
    res: &SimResult,
    cfg: &Config,
    health: f64,
    target_cy: f64,
    chance: f64,
    keep_matrix: bool,
    runs: Option<usize>,
    shots: usize,
    memo: &mut OneShotMemo,
) -> Result<Profile, String> {
    let max_dist = ONESHOT_MAX;
    let step = 2.0;
    let rays = res.rays.as_ref().ok_or("simulate with keep_rays=True")?;
    let (gx, gy) = sorted_graph(cfg);
    let (mh, mt, ml) = mults(&cfg.stats);
    let n = runs.map(|r| r.min(res.runs)).unwrap_or(res.runs);
    let mut ks = OneShotKills {
        rays,
        runs: n,
        pellets: res.pellets,
        gx: gx.clone(),
        gy,
        mult: [mh, mt, ml, ml, ml, ml, 0.0],
        health,
        target_cy,
        shots,
        dmgs: vec![0.0; res.pellets],
        memo,
    };
    let last = gx[gx.len() - 1];
    let grid = np::arange(0.5, last.max(0.5) + step, step);
    let g = grid.len();
    let mut kmat = vec![false; n * g];
    let mut p = vec![0.0; g];
    for (gi, d) in grid.iter().enumerate() {
        let k = ks.kills(*d);
        let mut c = 0;
        for r in 0..n {
            kmat[r * g + gi] = k[r];
            c += k[r] as usize;
        }
        p[gi] = c as f64 / n as f64;
    }
    let mut dd = grid.clone();
    if p[g - 1] > 0.0 {
        let p_end = ks.share(max_dist);
        if p_end >= p[g - 1] - 1e-12 {
            dd.push(max_dist);
            p.push(p_end);
        } else {
            let mut d = grid[g - 1];
            while d < max_dist {
                d = max_dist.min(d + 5.0);
                let pv = ks.share(d);
                dd.push(d);
                p.push(pv);
                if pv <= 0.0 {
                    break;
                }
            }
        }
    }
    let refine_for = |thr: f64| {
        move |ks: &mut OneShotKills, mut lo: f64, mut hi: f64, rising: bool| {
            for _ in 0..10 {
                let mid = 0.5 * (lo + hi);
                let good = ks.share(mid) >= thr - 1e-12;
                if good == rising {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            0.5 * (lo + hi)
        }
    };
    let rf = refine_for(chance);
    let bands = bands_from(&dd, &p, chance, &mut |a, b, r| rf(&mut ks, a, b, r), max_dist);
    let (coverage, reach, pointblank) = summarise_bands(&bands, max_dist);
    // the integral of the kill chance over distance (np.trapezoid)
    let mut y = vec![p[0]];
    y.extend_from_slice(&p);
    let mut x = vec![0.0];
    x.extend_from_slice(&dd);
    let terms: Vec<f64> = (1..x.len()).map(|i| (x[i] - x[i - 1]) * (y[i] + y[i - 1]) / 2.0).collect();
    let avg = np::sum(&terms);
    let rf50 = refine_for(0.5);
    let bands50 = bands_from(&dd, &p, 0.5, &mut |a, b, r| rf50(&mut ks, a, b, r), max_dist);
    Ok(Profile {
        bands,
        coverage,
        reach,
        pointblank,
        avg,
        bands50,
        k: if keep_matrix { Some((n, g, kmat)) } else { None },
        step,
    })
}

/// The one-shot score on the distance grid (analysis.grid_coverage), over the runs `idx`.
pub fn grid_coverage(k: &(usize, usize, Vec<bool>), chance: f64, idx: Option<&[usize]>, step: f64, mode: &str) -> f64 {
    let (n, g, m) = k;
    let rows: Vec<usize> = match idx {
        Some(i) => i.to_vec(),
        None => (0..*n).collect(),
    };
    let on: Vec<bool> = (0..*g)
        .map(|gi| {
            let c = rows.iter().filter(|r| m[**r * g + gi]).count();
            c as f64 / rows.len() as f64 >= chance - 1e-12
        })
        .collect();
    match mode {
        "reach" => on.iter().rposition(|x| *x).map(|i| (i + 1) as f64 * step).unwrap_or(0.0),
        "pointblank" => on.iter().position(|x| !*x).unwrap_or(on.len()) as f64 * step,
        _ => on.iter().filter(|x| **x).count() as f64 * step,
    }
}

/// How one-shot setups are compared: shotguns from point blank, others by total length.
pub fn one_shot_mode(base_stats: &Map<String, Value>, cls: &str) -> &'static str {
    if cls.to_uppercase() == "SHOTGUN" || jget_or(base_stats, "pelletcount", 1.0).trunc() > 1.0 { "pointblank" } else { "coverage" }
}

/// '106.5' (from point blank), '80.0–250.0', '197.4+' (to the end), '–' (never).
pub fn band_text(bands: &[(f64, Option<f64>)]) -> String {
    if bands.is_empty() {
        return "–".into();
    }
    let parts: Vec<String> = bands
        .iter()
        .map(|(a, b)| match (a, b) {
            (a, Some(b)) if *a == 0.0 => if bands.len() == 1 { format!("{b:.1}") } else { format!("0–{b:.1}") },
            (a, None) => if *a > 0.0 { format!("{a:.1}+") } else { "any range".into() },
            (a, Some(b)) => format!("{a:.1}–{b:.1}"),
        })
        .collect();
    parts.join(", ")
}

pub fn bands_json(b: &[(f64, Option<f64>)]) -> Value {
    Value::Array(b.iter().map(|(a, b)| json!([a, b])).collect())
}

/// handling: aim / unaim speed, walk speed (hip and aimed), sprint, equip, vs the bare gun.
pub fn handling_score(stats: &Map<String, Value>, base: &Map<String, Value>) -> f64 {
    let val = |st: &Map<String, Value>, k: &str| -> Option<f64> {
        if k == "aimwalk" {
            let w = st.get("walkspeed").and_then(jnum);
            let m = st.get("aimwalkspeedmult").and_then(jnum);
            return match (w, m) {
                (Some(w), Some(m)) => Some(w * m),
                _ => None,
            };
        }
        match st.get(k) {
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        }
    };
    let mut ch = vec![];
    for k in ["aimspeed", "unaimspeed", "walkspeed", "aimwalk", "sprintspeed", "unsprintspeed", "equipspeed"] {
        if let (Some(a), Some(b)) = (val(stats, k), val(base, k))
            && b != 0.0
        {
            ch.push(a / b - 1.0);
        }
    }
    if ch.is_empty() { 0.0 } else { np::mean(&ch) }
}

/// Average one-shot range per part, for display (optimizer.one_shot_averages).
pub fn one_shot_averages(res: &SimResult, cfg: &Config, health: f64, known: Option<(&str, &Profile)>, memo: &mut OneShotMemo) -> Value {
    let dmg = one_shot_damage(&cfg.stats);
    let mut out = Map::new();
    for (i, (part, cy)) in ONESHOT_TARGETS.iter().enumerate() {
        if dmg[i] < health - 1e-9 {
            out.insert((*part).into(), Value::Null);
            continue;
        }
        let computed;
        let prof = match known {
            Some((p, pr)) if p == *part => pr,
            _ => {
                computed = one_shot_profile_memo(res, cfg, health, *cy, 0.5, false, Some(1000), 1, memo).unwrap_or_default();
                &computed
            }
        };
        let b50 = &prof.bands50;
        let simple = b50.len() == 1 && b50[0].0 == 0.0 && b50[0].1.is_some();
        let text = if simple { format!("{:.1}", prof.avg) } else { band_text(b50) };
        out.insert((*part).into(), json!({"avg": prof.avg, "text": text}));
    }
    Value::Object(out)
}

/// Density map of the impacts (analysis.heatmap).
pub fn heatmap(res: &SimResult, bounds: [[f64; 2]; 2], bins: (usize, usize)) -> Value {
    let ((x0, x1), (y0, y1)) = ((bounds[0][0], bounds[0][1]), (bounds[1][0], bounds[1][1]));
    let (bx, by) = bins;
    let edges = |a: f64, b: f64, n: usize| -> Vec<f64> {
        let step = (b - a) / n as f64;
        let mut e: Vec<f64> = (0..=n).map(|i| i as f64 * step + a).collect();
        e[n] = b;
        e
    };
    let (ex, ey) = (edges(x0, x1, bx), edges(y0, y1, by));
    let bin = |e: &[f64], v: f64, n: usize| -> Option<usize> {
        if v < e[0] || v > e[n] {
            return None;
        }
        let i = e.partition_point(|x| *x <= v); // searchsorted right
        let i = if v == e[n] { i - 1 } else { i };
        if i == 0 || i > n { None } else { Some(i - 1) }
    };
    let mut h = vec![0.0f64; bx * by];
    let mut total = 0usize;
    let mut inside = 0usize;
    let nb = res.impacts.len() / 2;
    for b in 0..nb {
        let (x, y) = (res.impacts[b * 2], res.impacts[b * 2 + 1]);
        if !(x.is_finite() && y.is_finite()) {
            continue;
        }
        total += 1;
        if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
            inside += 1;
        }
        if let (Some(i), Some(j)) = (bin(&ex, x, bx), bin(&ey, y, by)) {
            h[i * by + j] += 1.0;
        }
    }
    // light blur (1 4 6 4 1) along both axes, as np.convolve(mode="same")
    let k = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let conv = |src: &[f64]| -> Vec<f64> {
        let n = src.len() as i64;
        (0..n)
            .map(|i| {
                let mut s = 0.0;
                for (t, kv) in k.iter().enumerate() {
                    let j = i + 2 - t as i64;
                    if j >= 0 && j < n {
                        s += src[j as usize] * kv;
                    }
                }
                s
            })
            .collect()
    };
    for j in 0..by {
        let col: Vec<f64> = (0..bx).map(|i| h[i * by + j]).collect();
        for (i, v) in conv(&col).into_iter().enumerate() {
            h[i * by + j] = v;
        }
    }
    for i in 0..bx {
        let row = conv(&h[i * by..(i + 1) * by]);
        h[i * by..(i + 1) * by].copy_from_slice(&row);
    }
    let mx = h.iter().cloned().fold(0.0, f64::max);
    let grid: Vec<Value> = (0..by)
        .map(|j| {
            Value::Array((0..bx).map(|i| { let v = h[i * by + j]; json!(crate::pyround::np_round(if mx > 0.0 { v / mx } else { v }, 4)) }).collect())
        })
        .collect();
    let total = total.max(1);
    json!({"grid": grid, "x0": x0, "x1": x1, "y0": y0, "y1": y1, "count": total, "outside": total - inside})
}

fn opt(x: f64) -> Value {
    if x.is_finite() { json!(x) } else { Value::Null }
}

/// The summary numbers of a pattern (analysis.summarize).
pub fn summarize(res: &SimResult, st: &SimSettings, health: f64) -> Value {
    let (rr, ss, pp) = (res.runs, res.shots, res.pellets);
    let total = res.parts.len();
    let mut groups = [0usize; 3];
    let mut hits = 0usize;
    for p in res.parts.iter() {
        if *p >= 0 {
            hits += 1;
            groups[PART_GROUP[*p as usize]] += 1;
        }
    }
    let ks = kill_stats(res, health);
    let fin = |b: usize| res.impacts[b * 2].is_finite() && res.impacts[b * 2 + 1].is_finite();
    let mut xs = vec![];
    let mut ys = vec![];
    for b in 0..total {
        if fin(b) {
            xs.push(res.impacts[b * 2]);
            ys.push(res.impacts[b * 2 + 1]);
        }
    }
    // per shot mean over runs and pellets, of the finite impacts
    let mut per_shot_mean = vec![[f64::NAN; 2]; ss];
    let mut per_shot_hit = vec![0.0; ss];
    for (s, psm) in per_shot_mean.iter_mut().enumerate() {
        let (mut sx, mut sy, mut c, mut h) = (vec![], vec![], 0usize, 0usize);
        for r in 0..rr {
            for p in 0..pp {
                let b = res.idx(r, s, p);
                if fin(b) {
                    sx.push(res.impacts[b * 2]);
                    sy.push(res.impacts[b * 2 + 1]);
                    c += 1;
                }
                if res.parts[b] >= 0 {
                    h += 1;
                }
            }
        }
        if c > 0 {
            *psm = [np::sum(&sx) / c as f64, np::sum(&sy) / c as f64];
        }
        per_shot_hit[s] = h as f64 / (rr * pp) as f64;
    }
    let dist = st.distance;
    let to_deg = |studs: f64| studs.atan2(dist).to_degrees();
    let spread_x = if xs.is_empty() { 0.0 } else { np::std(&xs) };
    let spread_y = if ys.is_empty() { 0.0 } else { np::std(&ys) };
    let mut r2 = vec![];
    for r in 0..rr {
        for s in 0..ss {
            for p in 0..pp {
                let b = res.idx(r, s, p);
                if fin(b) {
                    // shot_mean keeps a pellet axis: its mean over runs only, per pellet
                    let _ = p;
                    r2.push(b);
                }
            }
        }
    }
    // shot_mean = nanmean over runs (axis 0) keeping shots and pellets
    let mut shot_mean = vec![[f64::NAN; 2]; ss * pp];
    for s in 0..ss {
        for p in 0..pp {
            let (mut sx, mut sy, mut c) = (vec![], vec![], 0usize);
            for r in 0..rr {
                let b = res.idx(r, s, p);
                if fin(b) {
                    sx.push(res.impacts[b * 2]);
                    sy.push(res.impacts[b * 2 + 1]);
                    c += 1;
                }
            }
            if c > 0 {
                shot_mean[s * pp + p] = [np::sum(&sx) / c as f64, np::sum(&sy) / c as f64];
            }
        }
    }
    let resid: Vec<f64> = r2
        .iter()
        .map(|b| {
            let sp = b % (ss * pp);
            let dx = res.impacts[b * 2] - shot_mean[sp][0];
            let dy = res.impacts[b * 2 + 1] - shot_mean[sp][1];
            dx * dx + dy * dy
        })
        .collect();
    let rand_r = if resid.is_empty() { 0.0 } else { np::mean(&resid).sqrt() };
    let finite_ttk: Vec<f64> = ks.ttk.iter().cloned().filter(|x| x.is_finite()).collect();
    let any_ttk = !finite_ttk.is_empty();
    let any_stk = ks.stk.iter().any(|x| x.is_finite());
    let tot = total as f64;
    let sts = &res.plan.sample_times;
    let duration = if sts.is_empty() { 0.0 } else { sts[sts.len() - 1] - sts[0] };
    let max_climb = per_shot_mean.iter().map(|m| m[1]).filter(|x| !x.is_nan()).fold(f64::NEG_INFINITY, f64::max);
    json!({
        "runs": rr, "shots": ss, "pellets": pp, "bullets": total,
        "hit_rate": if total > 0 { hits as f64 / tot } else { 0.0 },
        "aim_error": if total > 0 { np::mean(&aim_error(res)) } else { 0.0 },
        "head_rate": if total > 0 { groups[0] as f64 / tot } else { 0.0 },
        "torso_rate": if total > 0 { groups[1] as f64 / tot } else { 0.0 },
        "limb_rate": if total > 0 { groups[2] as f64 / tot } else { 0.0 },
        "avg_mag_damage": np::mean(&ks.mag_damage),
        "kill_rate": ks.kill_rate,
        "ttk_mean": if any_ttk { opt(np::nanmean(&ks.ttk)) } else { Value::Null },
        "ttk_median": if any_ttk { opt(np::nanmedian(&ks.ttk)) } else { Value::Null },
        "ttk_best": if any_ttk { opt(finite_ttk.iter().cloned().fold(f64::INFINITY, f64::min)) } else { Value::Null },
        "stk_mean": if any_stk { opt(np::nanmean(&ks.stk)) } else { Value::Null },
        "spread_x": spread_x, "spread_y": spread_y,
        "spread_x_deg": to_deg(spread_x), "spread_y_deg": to_deg(spread_y),
        "random_radius": rand_r, "random_radius_deg": to_deg(rand_r),
        "final_climb": if ss > 0 { opt(per_shot_mean[ss - 1][1]) } else { json!(0.0) },
        "max_climb": if ss > 0 { opt(max_climb) } else { json!(0.0) },
        "mean_path": per_shot_mean.iter().map(|m| json!([nz(m[0]), nz(m[1])])).collect::<Vec<_>>(),
        "per_shot_hit": per_shot_hit,
        "damage": {"base": r3(res.dmg_values.base), "head": r3(res.dmg_values.head), "torso": r3(res.dmg_values.torso), "limb": r3(res.dmg_values.limb)},
        "firemode": res.plan.label,
        "duration": duration,
        "effective_rpm": if ss > 1 { json!(60.0 * (ss - 1) as f64 / duration.max(1e-9)) } else { Value::Null },
    })
}

fn nz(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else if x == f64::INFINITY { f64::MAX } else if x == f64::NEG_INFINITY { f64::MIN } else { x }
}

fn r3(x: f64) -> f64 {
    crate::pyround::round(x, 3)
}

/// climb / spread of a pattern (optimizer.pattern_parts_arr) over the runs `rows`.
pub fn pattern_parts(res: &SimResult, rows: std::ops::Range<usize>) -> (f64, f64) {
    let (ss, pp) = (res.shots, res.pellets);
    let fin = |b: usize| res.impacts[b * 2].is_finite() && res.impacts[b * 2 + 1].is_finite();
    let mut m = vec![[f64::NAN; 2]; ss];
    for (s, ms) in m.iter_mut().enumerate() {
        let (mut sx, mut sy, mut c) = (vec![], vec![], 0usize);
        for r in rows.clone() {
            for p in 0..pp {
                let b = res.idx(r, s, p);
                if fin(b) {
                    sx.push(res.impacts[b * 2]);
                    sy.push(res.impacts[b * 2 + 1]);
                    c += 1;
                }
            }
        }
        if c > 0 {
            *ms = [np::sum(&sx) / c as f64, np::sum(&sy) / c as f64];
        }
    }
    let climb = if ss > 0 { np::nanmean(&m.iter().map(|x| x[0].hypot(x[1])).collect::<Vec<_>>()) } else { 0.0 };
    let mut r2 = vec![];
    for r in rows {
        for (s, ms) in m.iter().enumerate() {
            for p in 0..pp {
                let b = res.idx(r, s, p);
                if fin(b) {
                    let dx = res.impacts[b * 2] - ms[0];
                    let dy = res.impacts[b * 2 + 1] - ms[1];
                    r2.push(dx * dx + dy * dy);
                }
            }
        }
    }
    let spread = if r2.is_empty() { 0.0 } else { np::mean(&r2).sqrt() };
    (climb, spread)
}
