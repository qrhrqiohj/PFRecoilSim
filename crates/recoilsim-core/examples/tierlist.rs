//! Best setup for every gun (and every conversion that makes it a different gun), scored on how
//! often it wins a gunfight, for the tier list in docs/tierlist/ (its README has the steps):
//!
//!   cargo run -p recoilsim-core --release --example tierlist -- search docs/tierlist/variants.json docs/tierlist/search.json
//!   cargo run -p recoilsim-core --release --example tierlist -- rescore docs/tierlist/search.json <rescore.json>
//!
//! The model (`Model`, `BASE_MODEL`; the page's "How the score works" explains it for players):
//! * a fight at each distance in DISTS: both players start at once; yours takes `ads_frac` of the
//!   gun's aim time, then the time to kill from simulated magazines (recoil, spread, pellets, damage
//!   falloff, bullet travel, frame-timed shots, `comp` of the average climb pulled down, aimed at
//!   the torso), with human aim error on every shot (a flick that settles, a strafing target,
//!   unsteadiness, an offset per fight);
//! * the chance you win = how often that time beats the field's (every primary's best setup), with
//!   `human_sd` of timing luck; a second fight right after the first (`retarget` to turn, the rest
//!   of the magazine, a reload if it runs out) counts `second_w`: magazine size and reload time;
//! * a gun's score is that chance averaged over the distances (weights DIST_W).
//! `search` finds each entry's best setup on that score (each attachment alone, combinations of the
//! best few per slot, then one slot at a time until nothing helps); `rescore` scores those setups
//! again with each judgement call changed, for how sure each rank is.
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use recoilsim_core::analysis::mean_path;
use recoilsim_core::batch::default_excludes_for;
use recoilsim_core::gamedata::{Atts, Config, GameData, SLOTS};
use recoilsim_core::plan::{SimSettings, firemode_label, firemodes};
use recoilsim_core::search::{Setup, slot_groups_gd};
use recoilsim_core::simulate::{classify_hit, simulate};
use serde_json::{Map, Value, json};

const DISTS: [f64; 9] = [10.0, 25.0, 40.0, 60.0, 80.0, 110.0, 150.0, 200.0, 300.0];
const DIST_W: [f64; 9] = [0.08, 0.17, 0.18, 0.17, 0.13, 0.11, 0.08, 0.05, 0.03];
const MAX_SHOTS: i64 = 60;
const FAIL: f64 = 8.0;
const GRID_DT: f64 = 0.005;
const GRID_N: usize = 2600; // 13 s

#[derive(Clone, Copy, Debug)]
struct Model {
    comp: f64,
    ads_frac: f64,
    human_sd: f64,
    retarget: f64,
    second_w: f64,
    click_rpm: f64,
    /// how often an automatic is tapped at range (one shot per press)
    tap_rpm: f64,
    /// human aim error, all scaled by `aim`: a flick that settles (studs `flick_s` + degrees
    /// `flick_a`, time constant `settle` s from the start of each fight), a strafing target
    /// (studs per shot, sideways; up-down 0.6 of it) and steadiness (degrees per shot), and an
    /// offset that lasts the whole fight (studs + degrees)
    aim: f64,
    flick_s: f64,
    flick_a: f64,
    settle: f64,
    strafe: f64,
    steady: f64,
    off_s: f64,
    off_a: f64,
    /// how long a semi / bolt / pump shooter may wait for a steadier first shot
    wait: f64,
    /// seconds of head start per stud/s of walking speed over 14 (peeking, strafing, getting there)
    mob: f64,
}

const BASE_MODEL: Model = Model {
    comp: 0.75,
    ads_frac: 0.5,
    human_sd: 0.08,
    retarget: 0.15,
    second_w: 0.3,
    click_rpm: 480.0,
    tap_rpm: 300.0,
    aim: 1.0,
    flick_s: 0.8,
    flick_a: 0.6,
    settle: 0.2,
    strafe: 0.3,
    steady: 0.08,
    off_s: 0.25,
    off_a: 0.08,
    wait: 0.15,
    mob: 0.01,
};

fn gz(path: &str) -> Value {
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut s)
        .unwrap();
    serde_json::from_str(&s).unwrap()
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

fn anim_seconds(a: Option<&Value>) -> Option<f64> {
    let a = a?.as_object()?;
    let ds = num(a.get("ds")).unwrap_or(0.0);
    let ts = num(a.get("ts")).filter(|x| *x != 0.0).unwrap_or(0.5);
    let rt = num(a.get("rt")).unwrap_or(0.5);
    Some(ds * ts + rt)
}

/// Seconds to get `need` more rounds after running dry (a magazine, or shells one by one).
fn reload_time(cfg: &Config, need: i64) -> f64 {
    let an = &cfg.anims;
    if an.get("reloadstage").is_some() && an.get("initstage").is_some() {
        let init = anim_seconds(an.get("initstage")).unwrap_or(0.5);
        let per = anim_seconds(an.get("reloadstage")).unwrap_or(0.5);
        let end = anim_seconds(an.get("emptyendstage"))
            .or_else(|| anim_seconds(an.get("endstage")))
            .unwrap_or(0.5);
        let mag = num(cfg.stats.get("magsize")).unwrap_or(1.0).ceil() as i64;
        return init + per * need.clamp(1, mag.max(1)) as f64 + end;
    }
    let pre = cfg.stats.get("altreloadlong").and_then(Value::as_str).unwrap_or("");
    let key = format!("{pre}reload");
    anim_seconds(an.get(&key))
        .or_else(|| anim_seconds(an.get("reload")))
        .unwrap_or(3.0)
}

/// Time to aim down sights: the aim spring (speed `aimspeed`) 90 % of the way there.
fn ads_time(cfg: &Config) -> f64 {
    3.9 / num(cfg.stats.get("aimspeed")).filter(|x| *x > 0.0).unwrap_or(12.0)
}

/// Per run: time to the first kill, and from the first kill to a second (NaN: none in the shots).
struct Fights {
    t1: Vec<f64>,
    t2: Vec<f64>,
}

#[derive(Clone)]
struct Eval {
    /// per mode, per distance: (first-fight times, second-fight times), ADS and reloads included
    modes: Vec<(String, Vec<(Vec<f64>, Vec<f64>)>)>,
    ads: f64,
    walk: f64,
    mag: f64,
    reload: f64,
}

/// A small deterministic generator for the aim error (normal draws).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        (-2.0 * self.next().ln()).sqrt() * (std::f64::consts::TAU * self.next()).cos()
    }
}

/// How a fire mode is used: the trigger held (automatic), clicked (semi / burst), or an automatic
/// tapped one shot at a time.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Hold,
    Click,
    Tap,
}

/// One fire mode at one distance: per run, the time from the start of the fight (after `start`
/// seconds of aiming, then `wait`) to the first kill, and from the first kill to a second.
/// Recoil is pulled down by `comp` of the average path; the human aim error is added per shot,
/// the flick part settling from the start of each fight (the second starts `retarget` after the
/// first kill, and shots before that went at the first target).
#[allow(clippy::too_many_arguments)]
fn fights(
    cfg: &Config,
    model: &Model,
    mode: usize,
    how: Use,
    dist: f64,
    runs: usize,
    seed: u32,
    start: f64,
    wait: f64,
) -> (Fights, bool, f64) {
    let mag = num(cfg.stats.get("magsize")).unwrap_or(1.0).ceil().max(1.0) as i64;
    let shots = mag.min(MAX_SHOTS);
    let mut st = SimSettings {
        distance: dist,
        firemode_index: mode as i64,
        shots: Some(shots),
        trigger_rpm: if how == Use::Click { Some(model.click_rpm) } else { None },
        gravity: false,
        runs,
        seed: Some(vec![seed]),
        ..SimSettings::default()
    };
    if how == Use::Tap {
        let fr = rate(cfg);
        let iv = (60.0 / model.tap_rpm).max(60.0 / fr);
        let hold = (0.5 * iv).min(0.9 * 60.0 / fr);
        st.trigger_holds = Some(
            (0..shots)
                .map(|k| (k as f64 * iv, Some(k as f64 * iv + hold)))
                .collect(),
        );
    }
    let res = simulate(cfg, &st);
    let path = if model.comp > 0.0 {
        mean_path(cfg, &st, false).0
    } else {
        vec![]
    };
    let dv = res.dmg_values;
    let mult = [dv.head, dv.torso, dv.limb, dv.limb, dv.limb, dv.limb, 0.0];
    let (ss, pp) = (res.shots, res.pellets);
    let times: Vec<f64> = {
        let t0 = res.plan.sample_times.first().copied().unwrap_or(0.0);
        res.plan.sample_times.iter().map(|t| t - t0 + wait).collect()
    };
    let deg = |d: f64| dist * d.to_radians().tan();
    let m = model;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ ((seed as u64) << 32) ^ dist.to_bits() ^ ((how as u64) << 8));
    let mut t1 = vec![f64::NAN; res.runs];
    let mut t2 = vec![f64::NAN; res.runs];
    let mut zx = vec![0.0; ss];
    let mut zy = vec![0.0; ss];
    for r in 0..res.runs {
        let fight_off = |rng: &mut Rng| {
            (
                rng.normal() * m.aim * (m.off_s + deg(m.off_a)),
                rng.normal() * m.aim * (0.6 * m.off_s + deg(m.off_a)),
            )
        };
        let mut off = fight_off(&mut rng);
        for s in 0..ss {
            zx[s] = rng.normal();
            zy[s] = rng.normal();
        }
        // phase 1 from the fight's start (aiming time included); phase 2 from the retarget
        let mut since = start;
        let mut skip_before = f64::NEG_INFINITY;
        let mut cum = 0.0;
        let mut first: Option<f64> = None;
        for s in 0..ss {
            if times[s] < skip_before {
                continue;
            }
            let te = (since + times[s]).max(0.0);
            let flick = (-te / m.settle).exp();
            let sx = m.aim * ((m.flick_s * flick).hypot(m.strafe) + deg(m.flick_a * flick + m.steady));
            let sy = m.aim * ((m.flick_s * flick).hypot(0.6 * m.strafe) + deg(m.flick_a * flick + m.steady));
            let (px, py) = path
                .get(s)
                .map(|p| (p[0] * m.comp, p[1] * m.comp))
                .unwrap_or((0.0, 0.0));
            let (ex, ey) = (off.0 + sx * zx[s] - px, off.1 + sy * zy[s] - py);
            let b0 = res.idx(r, s, 0);
            let mut d = 0.0;
            let mut travel = 0.0;
            let mut nt = 0usize;
            for b in b0..b0 + pp {
                let tt = res.travel_time[b];
                if tt.is_finite() {
                    travel += tt;
                    nt += 1;
                }
                if !(tt <= 2.0) {
                    continue;
                }
                let part = classify_hit(res.impacts[b * 2] + ex, res.impacts[b * 2 + 1] + ey, res.target_cy);
                if part >= 0 {
                    d += mult[part as usize];
                }
            }
            cum += d;
            if cum >= 100.0 - 1e-9 {
                let at = times[s] + if nt > 0 { travel / nt as f64 } else { 0.0 };
                match first {
                    None => {
                        t1[r] = at;
                        first = Some(at);
                        cum = 0.0;
                        // the second fight: a new target, aim settling again from the retarget
                        skip_before = times[s] + m.retarget;
                        since = -skip_before;
                        off = fight_off(&mut rng);
                    }
                    Some(f) => {
                        t2[r] = at - f;
                        break;
                    }
                }
            }
        }
    }
    let end = times.last().copied().unwrap_or(0.0);
    (Fights { t1, t2 }, shots == mag, end)
}

fn rate(cfg: &Config) -> f64 {
    match cfg.stats.get("firerate") {
        Some(Value::Array(a)) => a.first().and_then(Value::as_f64).unwrap_or(600.0),
        v => num(v).unwrap_or(600.0),
    }
}

fn median(v: &[f64]) -> Option<f64> {
    let mut f: Vec<f64> = v.iter().cloned().filter(|x| x.is_finite()).collect();
    if f.is_empty() {
        return None;
    }
    f.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(f[f.len() / 2])
}

fn evaluate(gd: &mut GameData, weapon: &str, atts: &Atts, model: &Model, runs: usize, seed: u32) -> Option<Eval> {
    let cfg = gd.compile(weapon, atts)?;
    let ads = ads_time(&cfg) * model.ads_frac;
    let head_start = model.mob * (num(cfg.stats.get("walkspeed")).unwrap_or(14.0) - 14.0);
    let mag = num(cfg.stats.get("magsize")).unwrap_or(1.0).ceil().max(1.0);
    let mut labels: Vec<String> = vec![];
    let mut out = vec![];
    let mut uses = vec![];
    for (i, fm) in firemodes(&cfg.stats).iter().enumerate() {
        let l = firemode_label(fm);
        if labels.contains(&l) {
            continue;
        }
        labels.push(l.clone());
        if fm.is_auto() {
            uses.push((l, i, Use::Hold, 0.0));
            if rate(&cfg) > model.tap_rpm * 1.3 {
                uses.push(("TAP".to_string(), i, Use::Tap, 0.0));
            }
        } else {
            uses.push((l.clone(), i, Use::Click, 0.0));
            if model.wait > 0.0 {
                uses.push((format!("{l}, steadied"), i, Use::Click, model.wait));
            }
        }
    }
    for (l, i, how, wait) in uses {
        let mut per = vec![];
        for &d in DISTS.iter() {
            if how == Use::Tap && d < 40.0 {
                per.push((vec![FAIL; runs], vec![FAIL; runs]));
                continue;
            }
            let (f, whole_mag, end) = fights(&cfg, model, i, how, d, runs, seed, ads, wait);
            let med1 = median(&f.t1);
            let stk_guess = 3; // rounds a reload has to bring back for the next kill
            let rl = reload_time(&cfg, stk_guess);
            let again = med1.map(|m| rl + m).unwrap_or(FAIL);
            let mut a = vec![];
            let mut b = vec![];
            for r in 0..f.t1.len() {
                let x = if f.t1[r].is_finite() {
                    ads + f.t1[r] - head_start
                } else if whole_mag {
                    ads + end + again
                } else {
                    FAIL
                };
                a.push(x.clamp(0.0, FAIL));
                let y = if f.t1[r].is_finite() && f.t2[r].is_finite() {
                    f.t2[r]
                } else if f.t1[r].is_finite() && whole_mag {
                    // out of rounds: reload (turning to them meanwhile), then a fresh kill
                    model.retarget.max(end - f.t1[r]) + again
                } else {
                    FAIL
                };
                b.push(y.min(FAIL));
            }
            per.push((a, b));
        }
        out.push((l, per));
    }
    let walk = num(cfg.stats.get("walkspeed")).unwrap_or(14.0);
    Some(Eval {
        modes: out,
        ads,
        walk,
        mag,
        reload: reload_time(&cfg, mag as i64),
    })
}

// ------------------------------------------------------------------------------------- the field

fn phi(x: f64) -> f64 {
    // Abramowitz-Stegun 7.1.26 erf
    let z = x / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z.abs());
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592)
            * t
            * (-z * z).exp();
    0.5 * (1.0 + if z >= 0.0 { y } else { -y })
}

/// Per distance: the chance of beating the field with a fight time t (on a grid).
#[derive(Clone)]
struct Field {
    win: Vec<Vec<f64>>,
}

impl Field {
    fn build(samples: &[Vec<f64>], sd: f64) -> Field {
        let win = samples
            .iter()
            .map(|s| {
                let mut hist = vec![0.0; GRID_N];
                for x in s {
                    let i = ((x / GRID_DT).round() as usize).min(GRID_N - 1);
                    hist[i] += 1.0;
                }
                let n = s.len().max(1) as f64;
                let nz: Vec<(f64, f64)> = hist
                    .iter()
                    .enumerate()
                    .filter(|x| *x.1 > 0.0)
                    .map(|(i, c)| (i as f64 * GRID_DT, c / n))
                    .collect();
                (0..GRID_N)
                    .map(|g| {
                        let t = g as f64 * GRID_DT;
                        // you win when your time is lower; the opponent's is u
                        nz.iter()
                            .map(|(u, p)| p * phi((u - t) / (sd * std::f64::consts::SQRT_2)))
                            .sum()
                    })
                    .collect()
            })
            .collect();
        Field { win }
    }
    fn p(&self, d: usize, t: f64) -> f64 {
        let x = t / GRID_DT;
        let i = (x.floor() as usize).min(GRID_N - 2);
        let f = (x - i as f64).clamp(0.0, 1.0);
        self.win[d][i] * (1.0 - f) + self.win[d][i + 1] * f
    }
}

/// Score per distance (best fire mode there) and the mode used.
fn per_distance(e: &Eval, field: &Field, model: &Model) -> Vec<(f64, String)> {
    (0..DISTS.len())
        .map(|d| {
            let mut best = (f64::NEG_INFINITY, String::new());
            for (l, per) in &e.modes {
                let (a, b) = &per[d];
                let n = a.len() as f64;
                let w1: f64 = a.iter().map(|t| field.p(d, *t)).sum::<f64>() / n;
                let w2: f64 = b.iter().map(|t| field.p(d, *t)).sum::<f64>() / n;
                let s = (1.0 - model.second_w) * w1 + model.second_w * w2;
                if s > best.0 {
                    best = (s, l.clone());
                }
            }
            best
        })
        .collect()
}

fn combat(e: &Eval, field: &Field, model: &Model, w: &[f64]) -> f64 {
    per_distance(e, field, model)
        .iter()
        .zip(w)
        .map(|(s, w)| s.0 * w)
        .sum::<f64>()
        / w.iter().sum::<f64>()
}

// ------------------------------------------------------------------------------------- the search

struct Variant {
    id: String,
    weapon: String,
    lock: Option<(String, String)>,
    exclude: Vec<(String, String)>,
}

fn atts_of(s: &Setup) -> Atts {
    s.key()
}

fn search(gd: &mut GameData, v: &Variant, field: &Field, model: &Model) -> Result<(Setup, usize), String> {
    let mut excl = default_excludes_for(gd, &v.weapon, None);
    for (slot, a) in &v.exclude {
        let e = excl.entry(slot.clone()).or_insert_with(|| json!([]));
        e.as_array_mut().unwrap().push(json!(a));
    }
    let mut lock = Setup::default();
    if let Some((s, a)) = &v.lock {
        lock.set(s, a);
    }
    let free: Vec<&str> = SLOTS
        .iter()
        .copied()
        .filter(|s| v.lock.as_ref().is_none_or(|l| l.0 != *s))
        .collect();
    let groups = slot_groups_gd(gd, &v.weapon, &lock, &free, Some(&excl), true)?;
    let conflicts = gd.conflicts(&v.weapon);
    let ok = |s: &Setup| -> bool {
        let have: Vec<&str> = s.0.iter().map(|x| x.1.as_str()).collect();
        !conflicts
            .iter()
            .any(|p| have.contains(&p[0].as_str()) && have.contains(&p[1].as_str()))
    };
    let options: Vec<(String, Vec<Option<String>>)> = free
        .iter()
        .map(|s| {
            (
                s.to_string(),
                groups
                    .get(*s)
                    .map(|g| g.iter().map(|x| x.rep.clone()).collect())
                    .unwrap_or_else(|| vec![None]),
            )
        })
        .collect();
    let mut cache: HashMap<Vec<(String, String)>, f64> = HashMap::new();
    let mut evals = 0usize;
    let mut score =
        |gd: &mut GameData, s: &Setup, runs: usize, cache: &mut HashMap<Vec<(String, String)>, f64>| -> f64 {
            let mut k = s.key();
            k.push(("#".into(), runs.to_string()));
            if let Some(x) = cache.get(&k) {
                return *x;
            }
            evals += 1;
            let x = evaluate(gd, &v.weapon, &atts_of(s), model, runs, 1)
                .map(|e| combat(&e, field, model, &DIST_W))
                .unwrap_or(f64::NEG_INFINITY);
            cache.insert(k, x);
            x
        };
    let with = |base: &Setup, slot: &str, o: &Option<String>| -> Setup {
        let mut s = base.clone();
        match o {
            Some(a) => s.set(slot, a),
            None => s.pop(slot),
        }
        s
    };
    // A: each option on its own
    const RA: usize = 40;
    let base_score = score(gd, &lock, RA, &mut cache);
    let mut top: Vec<(String, Vec<Option<String>>)> = vec![];
    for (slot, opts) in &options {
        let mut sc: Vec<(f64, Option<String>)> = opts
            .iter()
            .map(|o| {
                let s = with(&lock, slot, o);
                (
                    if ok(&s) {
                        score(gd, &s, RA, &mut cache)
                    } else {
                        f64::NEG_INFINITY
                    },
                    o.clone(),
                )
            })
            .collect();
        sc.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let _ = base_score;
        top.push((slot.clone(), sc.into_iter().map(|x| x.1).collect()));
    }
    // B: combinations of the best few per slot
    let mut k = 4usize;
    while k > 1 && top.iter().map(|t| t.1.len().min(k)).product::<usize>() > 1100 {
        k -= 1;
    }
    let mut combos = vec![lock.clone()];
    for (slot, opts) in &top {
        let mut next = vec![];
        for c in &combos {
            for o in opts.iter().take(k) {
                next.push(with(c, slot, o));
            }
        }
        combos = next;
    }
    let mut ranked: Vec<(f64, Setup)> = combos
        .into_iter()
        .filter(|s| ok(s))
        .map(|s| (score(gd, &s, RA, &mut cache), s))
        .collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    // C: from the best few, swap one slot at a time until nothing improves
    const RC: usize = 100;
    let mut finals: Vec<(f64, Setup)> = vec![];
    for (_, start) in ranked.iter().take(4) {
        let mut cur = start.clone();
        let mut cur_s = score(gd, &cur, RC, &mut cache);
        for _ in 0..4 {
            let mut improved = false;
            for (slot, opts) in &options {
                for o in opts {
                    let s = with(&cur, slot, o);
                    if !ok(&s) {
                        continue;
                    }
                    let x = score(gd, &s, RC, &mut cache);
                    if x > cur_s + 1e-9 {
                        cur = s;
                        cur_s = x;
                        improved = true;
                    }
                }
            }
            if !improved {
                break;
            }
        }
        finals.push((cur_s, cur));
    }
    // D: the best of those on more runs (another seed)
    let mut best: Option<(f64, Setup)> = None;
    let mut seen = vec![];
    for (_, s) in finals {
        if seen.contains(&s.key()) {
            continue;
        }
        seen.push(s.key());
        let x = evaluate(gd, &v.weapon, &atts_of(&s), model, 300, 2)
            .map(|e| combat(&e, field, model, &DIST_W))
            .unwrap_or(f64::NEG_INFINITY);
        evals += 1;
        if best.as_ref().is_none_or(|b| x > b.0) {
            best = Some((x, s));
        }
    }
    Ok((best.unwrap().1, evals))
}

// ------------------------------------------------------------------------------------- running

fn load(dir: &str) -> GameData {
    GameData::from_json(
        gz(&format!("{dir}/game_data.json.gz")),
        Some(gz(&format!("{dir}/models.json.gz"))),
    )
    .unwrap()
}

fn parallel<T: Send + 'static, R: Send + 'static>(
    dir: &str,
    items: Vec<T>,
    f: impl Fn(&mut GameData, &T) -> R + Send + Sync + 'static,
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let n = items.len();
    let queue = Arc::new(Mutex::new(items.into_iter().enumerate().collect::<Vec<_>>()));
    let f = Arc::new(f);
    let (tx, rx) = mpsc::channel();
    for _ in 0..threads {
        let (queue, f, tx, dir) = (queue.clone(), f.clone(), tx.clone(), dir.to_string());
        std::thread::spawn(move || {
            let mut gd = load(&dir);
            loop {
                let job = queue.lock().unwrap().pop();
                let Some((i, item)) = job else { break };
                let r = f(&mut gd, &item);
                tx.send((i, r)).unwrap();
            }
        });
    }
    drop(tx);
    let mut out: Vec<Option<R>> = (0..n).map(|_| None).collect();
    let t = Instant::now();
    let mut done = 0;
    for (i, r) in rx {
        out[i] = Some(r);
        done += 1;
        if done % 20 == 0 || done == n {
            eprintln!("  {done}/{n} ({:.0} s)", t.elapsed().as_secs_f64());
        }
    }
    out.into_iter().map(Option::unwrap).collect()
}

fn variants(path: &str) -> Vec<(Variant, Value)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| {
            let pair = |p: &Value| (p[0].as_str().unwrap().to_string(), p[1].as_str().unwrap().to_string());
            (
                Variant {
                    id: x["id"].as_str().unwrap().into(),
                    weapon: x["weapon"].as_str().unwrap().into(),
                    lock: x["lock"].as_array().map(|_| pair(&x["lock"])),
                    exclude: x["exclude"].as_array().unwrap().iter().map(pair).collect(),
                },
                x.clone(),
            )
        })
        .collect()
}

fn is_primary(cls: &str) -> bool {
    !matches!(cls, "PISTOLS" | "MACHINE PISTOLS" | "REVOLVERS" | "OTHER")
}

/// The field: every primary's fight times, each base gun counted once.
fn field_from(evals: &[(Value, Option<Eval>)], model: &Model) -> Field {
    let mut samples = vec![vec![]; DISTS.len()];
    for (meta, e) in evals {
        if meta["lock"].is_null()
            && is_primary(meta["class"].as_str().unwrap_or(""))
            && let Some(e) = e
        {
            for d in 0..DISTS.len() {
                // the mode a player would use there: the quickest median first fight
                let best = e
                    .modes
                    .iter()
                    .map(|m| &m.1[d].0)
                    .min_by(|a, b| {
                        median(a)
                            .unwrap_or(FAIL)
                            .partial_cmp(&median(b).unwrap_or(FAIL))
                            .unwrap()
                    })
                    .unwrap();
                samples[d].extend(best.iter().cloned());
            }
        }
    }
    Field::build(&samples, model.human_sd)
}

fn report(gd: &mut GameData, meta: &Value, atts: &Atts, e: &Eval, field: &Field, model: &Model) -> Value {
    let pd = per_distance(e, field, model);
    let cfg = gd.compile(meta["weapon"].as_str().unwrap(), atts).unwrap();
    let disp = |slot: &str, a: &str| -> String {
        gd.attachment_options(meta["weapon"].as_str().unwrap())
            .get(slot)
            .and_then(Value::as_array)
            .and_then(|l| l.iter().find(|o| o["name"] == a))
            .and_then(|o| o["displayname"].as_str().map(str::to_string))
            .unwrap_or_else(|| a.to_string())
    };
    let shown: Map<String, Value> = atts.iter().map(|(s, a)| (s.clone(), json!(disp(s, a)))).collect();
    let med = |d: usize, second: bool| -> Value {
        let m = e.modes.iter().find(|m| m.0 == pd[d].1).unwrap();
        let v = if second { &m.1[d].1 } else { &m.1[d].0 };
        json!(median(v))
    };
    let st = &cfg.stats;
    json!({
        "id": meta["id"], "weapon": meta["weapon"], "name": meta["name"], "class": meta["class"], "lock": meta["lock"],
        "attachments": atts.iter().map(|(s, a)| (s.clone(), json!(a))).collect::<Map<String, Value>>(),
        "shown": shown,
        "combat": combat(e, field, model, &DIST_W),
        "per_distance": pd.iter().map(|x| x.0).collect::<Vec<_>>(),
        "modes": pd.iter().map(|x| x.1.clone()).collect::<Vec<_>>(),
        "t1": (0..DISTS.len()).map(|d| med(d, false)).collect::<Vec<_>>(),
        "t2": (0..DISTS.len()).map(|d| med(d, true)).collect::<Vec<_>>(),
        "ads": e.ads / model.ads_frac, "walk": e.walk, "mag": e.mag, "reload": e.reload,
        "firerate": st.get("firerate"), "firemodes": st.get("firemodes"), "pellets": st.get("pelletcount"),
        "aimspeed": st.get("aimspeed"), "sprint": st.get("sprintspeed"), "equip": st.get("equipspeed"),
        "damage": st.get("damageGraph"), "multhead": st.get("multhead"), "multtorso": st.get("multtorso"), "multlimb": st.get("multlimb"),
        "bulletspeed": st.get("bulletspeed"), "ammotype": st.get("ammotype"),
    })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = a.get(3).cloned().unwrap_or_else(|| "data".into());
    let model = BASE_MODEL;
    let t = Instant::now();
    match a[0].as_str() {
        "search" => {
            let vs = variants(&a[1]);
            let only: Option<Vec<String>> = std::env::var("ONLY")
                .ok()
                .map(|s| s.split(',').map(str::to_string).collect());
            let vs: Vec<(Variant, Value)> = vs
                .into_iter()
                .filter(|v| only.as_ref().is_none_or(|o| o.contains(&v.0.weapon)))
                .collect();
            let metas: Vec<Value> = vs.iter().map(|v| v.1.clone()).collect();
            // 0: drop variants the default list excludes (joke conversions)
            eprintln!("field from the bare guns ({} variants)", vs.len());
            let items: Vec<(Variant, Value)> = vs;
            let shared: Arc<Vec<(Variant, Value)>> = Arc::new(items);
            let idx: Vec<usize> = (0..shared.len()).collect();
            let sh = shared.clone();
            let bare: Vec<(Value, Option<Eval>)> = parallel(&dir, idx.clone(), move |gd, i| {
                let (v, meta) = &sh[*i];
                if let Some((s, a)) = &v.lock {
                    let ex = default_excludes_for(gd, &v.weapon, None);
                    if ex
                        .get(s)
                        .and_then(Value::as_array)
                        .is_some_and(|l| l.iter().any(|x| x == a))
                    {
                        return (meta.clone(), None);
                    }
                }
                let atts: Atts = v.lock.clone().into_iter().collect();
                (meta.clone(), evaluate(gd, &v.weapon, &atts, &model, 200, 3))
            });
            let field0 = Arc::new(field_from(&bare, &model));
            eprintln!("field ready ({:.0} s); searching", t.elapsed().as_secs_f64());
            let sh = shared.clone();
            let f0 = field0.clone();
            let skip: Vec<bool> = bare.iter().map(|b| b.1.is_none()).collect();
            let skip = Arc::new(skip);
            let found: Vec<Option<(Atts, Eval, usize)>> = parallel(&dir, idx.clone(), move |gd, i| {
                if skip[*i] {
                    return None;
                }
                let (v, _) = &sh[*i];
                let tv = Instant::now();
                match search(gd, v, &f0, &model) {
                    Ok((s, n)) => {
                        let atts = atts_of(&s);
                        let e = evaluate(gd, &v.weapon, &atts, &model, 400, 4)?;
                        eprintln!("    {} : {} evals, {:.1} s", v.id, n, tv.elapsed().as_secs_f64());
                        Some((atts, e, n))
                    }
                    Err(err) => {
                        eprintln!("    {} : {err}", v.id);
                        None
                    }
                }
            });
            // the field again, from everyone's best setup
            let best: Vec<(Value, Option<Eval>)> = metas
                .iter()
                .zip(&found)
                .map(|(m, f)| (m.clone(), f.as_ref().map(|x| x.1.clone())))
                .collect();
            let field1 = field_from(&best, &model);
            let mut gd = load(&dir);
            let rows: Vec<Value> = metas
                .iter()
                .zip(&found)
                .filter_map(|(m, f)| {
                    f.as_ref().map(|(atts, e, n)| {
                        let mut r = report(&mut gd, m, atts, e, &field1, &model);
                        r["evals"] = json!(n);
                        r["combat_vs_bare"] = json!(combat(e, &field0, &model, &DIST_W));
                        r
                    })
                })
                .collect();
            let out = json!({"dists": DISTS, "weights": DIST_W, "model": format!("{model:?}"), "rows": rows});
            std::fs::write(&a[2], serde_json::to_string(&out).unwrap()).unwrap();
            eprintln!("done: {} rows, {:.0} s", rows.len(), t.elapsed().as_secs_f64());
        }
        "rescore" => {
            let found: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
            let rows: Vec<Value> = found["rows"].as_array().unwrap().clone();
            let b = BASE_MODEL;
            let models: Vec<(&str, Model)> = vec![
                ("base", b),
                ("comp50", Model { comp: 0.5, ..b }),
                ("comp100", Model { comp: 1.0, ..b }),
                ("aim0", Model { aim: 0.0, ..b }),
                ("aimhalf", Model { aim: 0.5, ..b }),
                ("aim2x", Model { aim: 2.0, ..b }),
                ("wait0", Model { wait: 0.0, ..b }),
                ("ads0", Model { ads_frac: 0.0, ..b }),
                ("ads1", Model { ads_frac: 1.0, ..b }),
                ("second0", Model { second_w: 0.0, ..b }),
                ("second50", Model { second_w: 0.5, ..b }),
                ("sd04", Model { human_sd: 0.04, ..b }),
                ("sd16", Model { human_sd: 0.16, ..b }),
                ("mob0", Model { mob: 0.0, ..b }),
                ("mob2x", Model { mob: 0.02, ..b }),
                ("click360", Model { click_rpm: 360.0, ..b }),
                ("click600", Model { click_rpm: 600.0, ..b }),
            ];
            let weights: Vec<(&str, [f64; 9])> = vec![
                ("close", [0.25, 0.35, 0.25, 0.10, 0.05, 0.0, 0.0, 0.0, 0.0]),
                ("mid", [0.0, 0.10, 0.25, 0.30, 0.25, 0.10, 0.0, 0.0, 0.0]),
                ("long", [0.0, 0.0, 0.0, 0.05, 0.15, 0.25, 0.25, 0.18, 0.12]),
            ];
            let rows = Arc::new(rows);
            let mut out = Map::new();
            for (name, m) in models {
                let r2 = rows.clone();
                let ev: Vec<(Value, Option<Eval>)> = parallel(&dir, (0..rows.len()).collect(), move |gd, i| {
                    let row = &r2[*i];
                    let atts: Atts = row["attachments"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(s, a)| (s.clone(), a.as_str().unwrap().to_string()))
                        .collect();
                    let mut atts = atts;
                    atts.sort();
                    (
                        row.clone(),
                        evaluate(gd, row["weapon"].as_str().unwrap(), &atts, &m, 400, 4),
                    )
                });
                let field = field_from(&ev, &m);
                let mut per = Map::new();
                for (row, e) in &ev {
                    let Some(e) = e else { continue };
                    let pd = per_distance(e, &field, &m);
                    let mut o = json!({"combat": combat(e, &field, &m, &DIST_W), "per_distance": pd.iter().map(|x| x.0).collect::<Vec<_>>()});
                    if name == "base" {
                        for (wn, w) in &weights {
                            o[*wn] = json!(combat(e, &field, &m, w));
                        }
                    }
                    per.insert(row["id"].as_str().unwrap().to_string(), o);
                }
                eprintln!("{name}: {:.0} s", t.elapsed().as_secs_f64());
                out.insert(name.to_string(), Value::Object(per));
            }
            std::fs::write(&a[2], serde_json::to_string(&Value::Object(out)).unwrap()).unwrap();
        }
        other => panic!("unknown command {other}"),
    }
}
