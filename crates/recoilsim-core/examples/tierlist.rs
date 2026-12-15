//! Best setup for every gun (and every conversion that makes it a different gun), scored on how
//! many kills it gets per life, for the tier list in docs/tierlist/ (its README has the steps):
//!
//!   cargo run -p recoilsim-core --release --example tierlist -- variants docs/tierlist/variants.json
//!   cargo run -p recoilsim-core --release --example tierlist -- search docs/tierlist/variants.json docs/tierlist/search.json
//!   cargo run -p recoilsim-core --release --example tierlist -- rescore docs/tierlist/search.json <rescore.json>
//!
//! The model (`Model`, `BASE_MODEL`; the page's "How the score works" explains it for players):
//! * one fight = simulated magazines at a distance (recoil, spread, pellets, damage falloff, bullet
//!   travel, frame-timed shots), aimed at the chest by a human, so a sight a little high lands on
//!   the head and a wide shot on an arm (head / limb kill combinations count). The hand knows the
//!   gun's pull and holds down `comp` of the average climb, give or take `comp_sd` per fight, but
//!   needs `tau` to get going (first kicks and fast bursts are only partly held). Aim error: a flick
//!   that settles, a strafing target, unsteadiness (finer through more zoom), and per fight an aim
//!   offset plus the error in holding over for drop and leading. Each run gives the time to the
//!   kill and the rounds it took;
//! * fights are strung into lives: enemies one after another, some straight after the last (same
//!   distance, `retarget` to turn), some two at once (`pair`), some who haven't seen you (`free`),
//!   the rest after a gap in which you spend some fire (`spare_s`) and reload if you can. You win a
//!   fight with the chance your time beats the field's (every primary's best setup, `human_sd` of
//!   timing luck); running dry mid-fight means a reload, and a switch (fires till empty) empties the
//!   magazine every fight. Some fights are through penetrable cover (`cover`, `WALLS`): if only one
//!   side's penetration gets through, that side has the edge. Suppressed: no radar ping, so later
//!   enemies aren't already aimed at you (`stealth`). The score is the expected kills per life;
//! * three situations: pushing (both start at once, you aim down sights first, walking speed
//!   helps), holding an angle (already aimed, a smaller flick, the enemy `react` s late, more enemies
//!   back to back) and a stream of enemies (spawn traps, flags: little time to reload), weighted
//!   `hold_w` and `stream_w`.
//!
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
use recoilsim_core::simulate::{GRAVITY, classify_hit, simulate};
use serde_json::{Map, Value, json};

const DISTS: [f64; 9] = [10.0, 25.0, 40.0, 60.0, 80.0, 110.0, 150.0, 200.0, 300.0];
const DIST_W: [f64; 9] = [0.08, 0.17, 0.18, 0.17, 0.13, 0.11, 0.08, 0.05, 0.03];
const MAX_SHOTS: i64 = 60;
const FAIL: f64 = 8.0;
const GRID_DT: f64 = 0.005;
const GRID_N: usize = 2600; // 13 s
const MAX_ENEMIES: usize = 12;
const MAX_STREAM: usize = 25;

/// The situations scored: pushing, holding an angle, a stream of enemies.
#[derive(Clone, Copy, PartialEq)]
enum Sit {
    Push,
    Hold,
    Stream,
}

#[derive(Clone, Copy, Debug)]
struct Model {
    /// share of the average recoil climb pulled down, and the hand's lag behind it (s)
    comp: f64,
    tau: f64,
    ads_frac: f64,
    human_sd: f64,
    retarget: f64,
    click_rpm: f64,
    /// how often an automatic is tapped at range (one shot per press)
    tap_rpm: f64,
    /// short bursts from an automatic at range: rounds per trigger pull, and the pause between
    /// pulls (s) while the gun settles
    burst_n: f64,
    burst_gap: f64,
    /// how late an average player starts each next burst after the gun's cooldown allows it (s): a
    /// click during the cooldown is lost, so bursts are janky to time
    burst_late: f64,
    /// the fastest a player can drag the aim down and stay on target (degrees/s; 0: no limit): a
    /// gun that climbs faster than this can't be fully held down, however well its pattern is known
    max_pull: f64,
    /// share of pushes that start from a sprint: the gun has to come up first (the game's
    /// unsprintspeed, read like aimspeed) before it aims
    sprint_frac: f64,
    /// where a gun that can kill with one headshot is aimed when going for the head (studs above the
    /// torso's centre; the head is 1.1-2.1)
    head_y: f64,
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
    /// the angular parts scale with (1.5 / zoom) ^ zoom_k (more magnification, finer aim), the
    /// stud parts (flick, strafing target) with (zoom / 1.5) ^ zoom_k (harder up close)
    zoom_k: f64,
    /// per fight: error in holding over for drop (share of the drop) and in leading a target
    /// moving `target_v` studs/s (share of how far it moves while the bullet flies)
    drop_err: f64,
    lead_err: f64,
    target_v: f64,
    /// how long a semi / bolt / pump shooter may wait for a steadier first shot
    wait: f64,
    /// a held automatic keeps firing this long after the kill (seeing it, letting go)
    overshoot: f64,
    /// seconds of head start per stud/s of walking speed over 14 (peeking, strafing, getting there)
    mob: f64,
    /// holding an angle: its weight in the score, the enemy's lateness, the flick's size
    hold_w: f64,
    react: f64,
    hold_flick: f64,
    /// chance the next enemy comes straight after a kill (pushing, holding), else a gap of
    /// `gap_min` + an exponential with mean `gap_mean` s (holding: half of each)
    imm_push: f64,
    imm_hold: f64,
    gap_min: f64,
    gap_mean: f64,
    /// aim height in studs above the torso's centre (0.5: the chest, so a sight a little high
    /// lands on the head)
    aim_y: f64,
    /// fight to fight spread of the recoil pull-down (sd of `comp`)
    comp_sd: f64,
    /// share of fights through penetrable cover, the walls (pen needed, share), and the chance
    /// to win one when only one side can shoot through it
    cover: f64,
    walls: &'static [(f64, f64)],
    cover_edge: f64,
    /// fire spent between fights (finishing, spraying a wall, suppressing): an exponential with
    /// this mean in seconds of the gun's fire
    spare_s: f64,
    /// suppressed: no radar ping, so an enemy after your first fight isn't already aimed at you
    /// (seconds' head start in each later fight)
    stealth: f64,
    /// chance a fresh fight brings a second enemy at once, who starts shooting `pair_lag` s
    /// after the first (finding you)
    pair: f64,
    pair_lag: f64,
    /// a third situation, a stream of enemies (spawn traps, holding a flag or a choke): its weight
    /// in the score, the chance the next comes straight after a kill, and the mean gap (s, on top
    /// of 0.3) when not; you're aimed in as when holding
    stream_w: f64,
    imm_stream: f64,
    stream_gap: f64,
    /// chance a fresh enemy hasn't seen you (a flank, busy with a teammate), and how late they
    /// start fighting back (s)
    free: f64,
    free_t: f64,
}

/// Penetrable cover: the penetration needed and how often (1.2 opens many walls on most maps).
const WALLS: [(f64, f64); 6] = [
    (0.5, 0.15),
    (1.0, 0.2),
    (1.2, 0.35),
    (1.5, 0.1),
    (2.0, 0.15),
    (3.0, 0.05),
];
const WALLS_THIN: [(f64, f64); 4] = [(0.5, 0.35), (1.0, 0.35), (1.2, 0.25), (2.0, 0.05)];
const WALLS_THICK: [(f64, f64); 4] = [(1.0, 0.15), (1.2, 0.3), (2.0, 0.35), (3.0, 0.2)];

/// Guns suppressed without an attachment (their "Remove Suppressor" option undoes it).
const INTEGRAL: [&str; 8] = [
    "AS VAL",
    "MP5SD",
    "IZHEVSK PB",
    "KAC SRR",
    "K7",
    "AWS",
    "GROZA-4",
    "VSS VINTOREZ",
];

const BASE_MODEL: Model = Model {
    comp: 0.95,
    tau: 0.05,
    ads_frac: 0.5,
    human_sd: 0.08,
    retarget: 0.2,
    click_rpm: 360.0,
    tap_rpm: 300.0,
    burst_n: 4.0,
    burst_gap: 0.15,
    burst_late: 0.06,
    max_pull: 15.0,
    sprint_frac: 0.5,
    head_y: 1.5,
    aim: 2.0,
    flick_s: 1.0,
    flick_a: 1.5,
    settle: 0.15,
    strafe: 0.4,
    steady: 0.08,
    off_s: 0.25,
    off_a: 0.08,
    zoom_k: 0.4,
    drop_err: 0.15,
    lead_err: 0.35,
    target_v: 12.0,
    wait: 0.15,
    overshoot: 0.15,
    mob: 0.04,
    hold_w: 0.3,
    react: 0.1,
    hold_flick: 0.5,
    imm_push: 0.3,
    imm_hold: 0.5,
    gap_min: 1.5,
    gap_mean: 4.0,
    aim_y: 0.25,
    comp_sd: 0.05,
    cover: 0.25,
    walls: &WALLS,
    cover_edge: 0.8,
    spare_s: 0.3,
    stealth: 0.06,
    pair: 0.25,
    pair_lag: 0.3,
    stream_w: 0.25,
    imm_stream: 0.6,
    stream_gap: 1.2,
    free: 0.45,
    free_t: 0.7,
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

/// Reloading: a magazine (one time), or shells one by one (start, per shell, end).
#[derive(Clone, Debug)]
struct Reload {
    shells: Option<(f64, f64, f64)>,
    /// from empty
    full: f64,
    /// with rounds still in (the game's tactical reload, when it has one)
    tac: f64,
    mag: i64,
}

impl Reload {
    fn of(cfg: &Config) -> Reload {
        let an = &cfg.anims;
        let mag = num(cfg.stats.get("magsize")).unwrap_or(1.0).ceil().max(1.0) as i64;
        if an.get("reloadstage").is_some() && an.get("initstage").is_some() {
            let init = anim_seconds(an.get("initstage")).unwrap_or(0.5);
            let per = anim_seconds(an.get("reloadstage")).unwrap_or(0.5);
            let end = anim_seconds(an.get("emptyendstage"))
                .or_else(|| anim_seconds(an.get("endstage")))
                .unwrap_or(0.5);
            return Reload {
                shells: Some((init, per, end)),
                full: init + per * mag as f64 + end,
                tac: init + per * mag as f64 + end,
                mag,
            };
        }
        let pre = cfg.stats.get("altreloadlong").and_then(Value::as_str).unwrap_or("");
        let full = anim_seconds(an.get(&format!("{pre}reload")))
            .or_else(|| anim_seconds(an.get("reload")))
            .unwrap_or(3.0);
        let tac = anim_seconds(an.get(&format!("{pre}tacticalreload")))
            .or_else(|| anim_seconds(an.get("tacticalreload")))
            .map_or(full, |t| t.min(full));
        Reload {
            shells: None,
            full,
            tac,
            mag,
        }
    }
    /// seconds to get `need` more rounds
    fn time(&self, need: i64) -> f64 {
        match self.shells {
            Some((i, p, e)) => i + p * need.clamp(1, self.mag) as f64 + e,
            None => self.full,
        }
    }
    /// rounds after a gap of `gap` s starting with `have`, and the reload time left over (a
    /// magazine reload started when low that the next enemy interrupts)
    fn in_gap(&self, have: i64, gap: f64, low: i64) -> (i64, f64) {
        if have >= self.mag {
            return (have, 0.0);
        }
        match self.shells {
            Some((i, p, _)) => {
                let n = ((gap - i) / p).floor().max(0.0) as i64;
                ((have + n).min(self.mag), 0.0)
            }
            None => {
                let t = if have > 0 { self.tac } else { self.full };
                if gap >= t {
                    (self.mag, 0.0)
                } else if have < low {
                    (self.mag, t - gap)
                } else {
                    (have, 0.0)
                }
            }
        }
    }
}

/// Sprint to ready, read like the aim time.
fn unsprint_time(cfg: &Config) -> f64 {
    3.9 / num(cfg.stats.get("unsprintspeed")).filter(|x| *x > 0.0).unwrap_or(12.0)
}

/// Time to aim down sights: the aim spring (speed `aimspeed`) 90 % of the way there.
fn ads_time(cfg: &Config) -> f64 {
    3.9 / num(cfg.stats.get("aimspeed")).filter(|x| *x > 0.0).unwrap_or(12.0)
}

/// One fight's runs: (seconds to the kill from the first shot, rounds used); NaN: no kill.
type Runs = Vec<(f32, u16)>;

#[derive(Clone)]
struct Dist {
    push: Runs,
    hold: Runs,
    /// seconds to empty what was simulated, and whether that was the whole magazine
    end: f64,
    whole: bool,
}

#[derive(Clone)]
struct Eval {
    /// per mode (label), per distance
    modes: Vec<(String, Vec<Dist>)>,
    /// per mode: rounds fired after the kill before the shooter lets go (held automatics), and
    /// whether one pull empties the magazine (a switch: "you cannot stop it from firing")
    extra: Vec<i64>,
    dump: Vec<bool>,
    ads: f64,
    head_start: f64,
    walk: f64,
    zoom: f64,
    reload: Reload,
    /// penetration depth, suppressed, rounds per second fired between fights
    pen: f64,
    quiet: bool,
    spare_rate: f64,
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
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }
}

/// How a fire mode is used: the trigger held (automatic), clicked (semi / burst), or an automatic
/// tapped one shot at a time.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Hold,
    Click,
    Tap,
    Bursts,
}

/// The player's pull-down at each shot: `comp` of the average climb. The hand knows the gun's
/// pull and tracks it, but needs `tau` s to get going from the first shot (so the first kicks of
/// a spray, and a fast burst, are only partly held down).
fn pull_down(path: &[[f64; 2]], times: &[f64], comp: f64, tau: f64) -> Vec<[f64; 2]> {
    let t0 = times.first().copied().unwrap_or(0.0);
    path.iter()
        .zip(times)
        .map(|(p, t)| {
            let k = if tau <= 0.0 {
                1.0
            } else {
                1.0 - (-(t - t0).max(0.0) / tau).exp()
            };
            [p[0] * comp * k, p[1] * comp * k]
        })
        .collect()
}

/// One shot's kick, aimed (mean of 20 seeds): the peak angle the gun points away (degrees) and the
/// time from the shot until it's back within a quarter of that peak (s).
fn one_kick(cfg: &Config, mode: usize) -> (f64, f64) {
    let (mut peak, mut back) = (0.0, 0.0);
    let n = 20;
    for seed in 0..n {
        let st = SimSettings {
            distance: 100.0,
            firemode_index: mode as i64,
            shots: Some(1),
            gravity: false,
            runs: 1,
            seed: Some(vec![seed]),
            record_track: true,
            track_end: Some(1.5),
            ..SimSettings::default()
        };
        let res = simulate(cfg, &st);
        let t0 = res.plan.fire_times.first().copied().unwrap_or(0.0);
        let ang: Vec<(f64, f64)> = res
            .track
            .iter()
            .map(|r| (r[0] - t0, (r[1].hypot(r[2]) / 100.0).atan().to_degrees()))
            .collect();
        let (ti, p) = ang
            .iter()
            .fold((0.0, 0.0), |acc, &(t, a)| if a > acc.1 { (t, a) } else { acc });
        let b = ang
            .iter()
            .find(|(t, a)| *t > ti && *a <= 0.25 * p)
            .map_or(1.5, |(t, _)| *t);
        peak += p;
        back += b;
    }
    (peak / n as f64, back / n as f64)
}

/// A burst mode's rounds per pull.
fn burst_size(cfg: &Config, mode: usize) -> Option<i64> {
    let l = firemode_label(firemodes(&cfg.stats).get(mode)?);
    l.strip_prefix("BURST ")?.trim().parse().ok().filter(|n| *n > 1)
}

/// One fire mode at one distance: per run, the kill time and rounds when pushing (aiming starts
/// `start` s before the first shot) and when holding an angle (already aimed, a smaller flick).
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
    aim_y: f64,
) -> Dist {
    let mag = num(cfg.stats.get("magsize")).unwrap_or(1.0).ceil().max(1.0) as i64;
    let shots = mag.min(MAX_SHOTS);
    let mut st = SimSettings {
        distance: dist,
        firemode_index: mode as i64,
        shots: Some(shots),
        trigger_rpm: if how == Use::Click {
            // the next pull comes once the last shot's kick has settled, and no faster than a
            // player clicks (a burst gun: once the gun allows it, a little late)
            let settle = one_kick(cfg, mode).1;
            Some(match burst_size(cfg, mode) {
                Some(n) => {
                    let quick = SimSettings {
                        distance: dist,
                        firemode_index: mode as i64,
                        shots: Some(2 * n),
                        gravity: false,
                        runs: 1,
                        seed: Some(vec![seed]),
                        ..SimSettings::default()
                    };
                    let ft = simulate(cfg, &quick).plan.fire_times;
                    let cycle = ft.get(n as usize).map_or(60.0 / model.click_rpm, |t| t - ft[0]);
                    60.0 / (cycle.max(60.0 / model.click_rpm) + model.burst_late).max(settle)
                }
                None => 60.0 / (60.0 / model.click_rpm).max(settle),
            })
        } else {
            None
        },
        gravity: false,
        runs,
        seed: Some(vec![seed]),
        aim_offset: Some(aim_y),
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
    if how == Use::Bursts {
        let fi = 60.0 / rate(cfg);
        let k = model.burst_n.round().max(1.0) as i64;
        let every = k as f64 * fi + model.burst_gap;
        st.trigger_holds = Some(
            (0..(shots + k - 1) / k)
                .map(|b| (b as f64 * every, Some(b as f64 * every + (k as f64 - 0.5) * fi)))
                .collect(),
        );
    }
    let res = simulate(cfg, &st);
    let times: Vec<f64> = {
        let t0 = res.plan.sample_times.first().copied().unwrap_or(0.0);
        res.plan.sample_times.iter().map(|t| t - t0 + wait).collect()
    };
    let mut pull = if model.comp > 0.0 {
        pull_down(&mean_path(cfg, &st, false).0, &times, model.comp, model.tau)
    } else {
        vec![[0.0, 0.0]; res.shots]
    };
    if model.max_pull > 0.0 {
        let t0 = times.first().copied().unwrap_or(0.0);
        for (p, t) in pull.iter_mut().zip(&times) {
            let cap = dist * (model.max_pull * (t - t0).max(0.0)).to_radians().tan();
            let m = p[0].hypot(p[1]);
            if m > cap {
                p[0] *= cap / m;
                p[1] *= cap / m;
            }
        }
    }
    let dv = res.dmg_values;
    let mult = [dv.head, dv.torso, dv.limb, dv.limb, dv.limb, dv.limb, 0.0];
    let (ss, pp) = (res.shots, res.pellets);
    let deg = |d: f64| dist * d.to_radians().tan();
    let m = model;
    let zoom = num(cfg.stats.get("zoom")).filter(|z| *z > 0.0).unwrap_or(1.5);
    // magnification: finer aim in angle, but a strafing target or a flick at close range moves
    // further across the narrower view
    let zs = (1.5 / zoom).powf(m.zoom_k);
    let zc = (zoom / 1.5).powf(m.zoom_k);
    // bullet flight: the first shot's mean travel time; drop and lead errors per fight
    let tt = {
        let (mut sum, mut n) = (0.0, 0);
        for b in 0..pp {
            let x = res.travel_time[res.idx(0, 0, b)];
            if x.is_finite() {
                sum += x;
                n += 1;
            }
        }
        if n > 0 { sum / n as f64 } else { 0.0 }
    };
    let drop = 0.5 * GRAVITY.abs() * tt * tt;
    let lead = m.target_v * tt;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ ((seed as u64) << 32) ^ dist.to_bits() ^ ((how as u64) << 8));
    let mut zx = vec![0.0; ss];
    let mut zy = vec![0.0; ss];
    let mut push = Vec::with_capacity(res.runs);
    let mut hold = Vec::with_capacity(res.runs);
    for r in 0..res.runs {
        for s in 0..ss {
            zx[s] = rng.normal();
            zy[s] = rng.normal();
        }
        let o = [rng.normal(), rng.normal(), rng.normal(), rng.normal()];
        // this fight's recoil control, as a share of the usual pull-down
        let c = if m.comp > 0.0 {
            ((m.comp + m.comp_sd * rng.normal()) / m.comp).max(0.0)
        } else {
            0.0
        };
        let off = (
            o[0] * m.aim * (m.off_s + deg(zs * m.off_a)) + o[2] * m.lead_err * lead,
            o[1] * m.aim * (0.6 * m.off_s + deg(zs * m.off_a)) + o[3] * m.drop_err * drop,
        );
        for (since, fmul, out) in [(start, 1.0, &mut push), (0.0, m.hold_flick, &mut hold)] {
            let mut cum = 0.0;
            let mut got = (f32::NAN, 0u16);
            for s in 0..ss {
                let te = (since + times[s]).max(0.0);
                let flick = fmul * (-te / m.settle).exp();
                let ang = deg(zs * (m.flick_a * flick + m.steady));
                let sx = m.aim * (zc * (m.flick_s * flick).hypot(m.strafe) + ang);
                let sy = m.aim * (zc * (m.flick_s * flick).hypot(0.6 * m.strafe) + ang);
                let (ex, ey) = (off.0 + sx * zx[s] - c * pull[s][0], off.1 + sy * zy[s] - c * pull[s][1]);
                let b0 = res.idx(r, s, 0);
                let mut d = 0.0;
                let mut travel = 0.0;
                let mut nt = 0usize;
                for b in b0..b0 + pp {
                    let t = res.travel_time[b];
                    if t.is_finite() {
                        travel += t;
                        nt += 1;
                    }
                    if t.is_nan() || t > 2.0 {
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
                    got = (at as f32, (s + 1) as u16);
                    break;
                }
            }
            out.push(got);
        }
    }
    Dist {
        push,
        hold,
        end: times.last().copied().unwrap_or(0.0),
        whole: shots == mag,
    }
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
    let ads = ads_time(&cfg) * model.ads_frac + model.sprint_frac * unsprint_time(&cfg);
    let walk = num(cfg.stats.get("walkspeed")).unwrap_or(14.0);
    let category = |a: &str| {
        gd.raw_attachments
            .get(a)
            .and_then(|x| x["category"].as_str())
            .unwrap_or("")
            .to_string()
    };
    let removed = atts.iter().any(|(_, a)| a == "Remove Suppressor");
    let quiet = !removed && (INTEGRAL.contains(&weapon) || atts.iter().any(|(_, a)| category(a) == "Suppressors"));
    let any_auto = firemodes(&cfg.stats).iter().any(|f| f.is_auto());
    let spare_rate = if any_auto {
        rate(&cfg)
    } else {
        rate(&cfg).min(model.click_rpm)
    } / 60.0;
    // one headshot kills somewhere: such a gun may be aimed at the head instead of the chest
    let one_shot_head = {
        let head = num(cfg.stats.get("multhead")).unwrap_or(1.0);
        let top = cfg.stats["damageGraph"]
            .as_array()
            .map(|g| g.iter().filter_map(|p| p["damage"].as_f64()).fold(0.0, f64::max))
            .unwrap_or(0.0);
        model.head_y > 0.0 && top * head >= 100.0
    };
    let mut labels: Vec<String> = vec![];
    let mut uses = vec![];
    for (i, fm) in firemodes(&cfg.stats).iter().enumerate() {
        let l = firemode_label(fm);
        if labels.contains(&l) {
            continue;
        }
        labels.push(l.clone());
        if fm.is_auto() {
            uses.push((l.clone(), i, Use::Hold, 0.0, model.aim_y));
            if rate(&cfg) > model.tap_rpm * 1.3 {
                uses.push(("TAP".to_string(), i, Use::Tap, 0.0, model.aim_y));
                if one_shot_head {
                    uses.push(("TAP, head".to_string(), i, Use::Tap, 0.0, model.head_y));
                }
            }
            if model.burst_n >= 1.0 {
                uses.push((format!("{l}, short bursts"), i, Use::Bursts, 0.0, model.aim_y));
            }
        } else {
            uses.push((l.clone(), i, Use::Click, 0.0, model.aim_y));
            if model.wait > 0.0 {
                uses.push((format!("{l}, steadied"), i, Use::Click, model.wait, model.aim_y));
            }
            if one_shot_head && !l.starts_with("SWITCH") {
                uses.push((format!("{l}, head"), i, Use::Click, 0.0, model.head_y));
                if model.wait > 0.0 {
                    uses.push((format!("{l}, steadied, head"), i, Use::Click, model.wait, model.head_y));
                }
            }
        }
    }
    let mut modes = vec![];
    let mut extra = vec![];
    let mut dump = vec![];
    for (l, i, how, wait, aim_y) in uses {
        dump.push(l.starts_with("SWITCH"));
        extra.push(if how == Use::Hold {
            (model.overshoot * rate(&cfg) / 60.0).round() as i64
        } else {
            0
        });
        let per = DISTS
            .iter()
            .map(|&d| {
                if (how == Use::Tap && d < 40.0) || (how == Use::Bursts && d < 60.0) {
                    let none = vec![(f32::NAN, 0u16); runs];
                    Dist {
                        push: none.clone(),
                        hold: none,
                        end: FAIL,
                        whole: false,
                    }
                } else {
                    fights(&cfg, model, i, how, d, runs, seed, ads, wait, aim_y)
                }
            })
            .collect();
        modes.push((l, per));
    }
    Some(Eval {
        modes,
        extra,
        dump,
        ads,
        head_start: model.mob * (walk - 14.0),
        walk,
        zoom: num(cfg.stats.get("zoom")).unwrap_or(1.5),
        reload: Reload::of(&cfg),
        pen: num(cfg.stats.get("penetrationdepth")).unwrap_or(0.5),
        quiet,
        spare_rate,
    })
}

/// A fresh fight's time when pushing (aiming and walking speed included); no kill in the
/// magazine: empty it, reload, and kill in the usual time.
fn push_time(e: &Eval, d: &Dist, r: usize, med: f64) -> f64 {
    let (t, _) = d.push[r];
    if t.is_finite() {
        (e.ads + t as f64 - e.head_start).clamp(0.0, FAIL)
    } else if d.whole {
        (e.ads + d.end + e.reload.full + med).min(FAIL)
    } else {
        FAIL
    }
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
    /// the field's penetration depths
    pens: Vec<f64>,
}

impl Field {
    fn build(samples: &[Vec<f64>], pens: Vec<f64>, sd: f64) -> Field {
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
        Field { win, pens }
    }
    /// share of the field that can shoot through a wall needing `t`
    fn pen_ge(&self, t: f64) -> f64 {
        if self.pens.is_empty() {
            return 0.0;
        }
        self.pens.iter().filter(|p| **p >= t - 1e-9).count() as f64 / self.pens.len() as f64
    }
    /// the chance of winning a fight, `p` in the open, with penetrable cover in some fights
    fn with_cover(&self, p: f64, pen: f64, m: &Model) -> f64 {
        if m.cover <= 0.0 {
            return p;
        }
        let q = m.cover_edge;
        let wsum: f64 = m.walls.iter().map(|w| w.1).sum();
        let through: f64 = m
            .walls
            .iter()
            .map(|&(t, w)| {
                let g = self.pen_ge(t);
                let v = if pen >= t - 1e-9 {
                    // you can shoot through: an even fight with those who can too, else your edge
                    g * p + (1.0 - g) * q
                } else {
                    g * (1.0 - q) + (1.0 - g) * p
                };
                w / wsum * v
            })
            .sum();
        (1.0 - m.cover) * p + m.cover * through
    }
    fn p(&self, d: usize, t: f64) -> f64 {
        let x = (t / GRID_DT).max(0.0);
        let i = (x.floor() as usize).min(GRID_N - 2);
        let f = (x - i as f64).clamp(0.0, 1.0);
        self.win[d][i] * (1.0 - f) + self.win[d][i + 1] * f
    }
}

// ------------------------------------------------------------------------------------- scoring

/// Per distance and situation (0 pushing, 1 holding): the mode used (the best single-fight
/// chance), that chance, and the median kill time / rounds with it.
struct Pick {
    mode: usize,
    win: f64,
    med_t: f64,
    med_n: f64,
}

fn picks(e: &Eval, field: &Field, model: &Model) -> Vec<[Pick; 2]> {
    (0..DISTS.len())
        .map(|d| {
            let one = |hold: bool| -> Pick {
                let mut best = Pick {
                    mode: 0,
                    win: f64::NEG_INFINITY,
                    med_t: FAIL,
                    med_n: 0.0,
                };
                for (mi, (_, per)) in e.modes.iter().enumerate() {
                    let x = &per[d];
                    let runs = if hold { &x.hold } else { &x.push };
                    let ts: Vec<f64> = runs.iter().map(|r| r.0 as f64).collect();
                    let med = median(&ts).unwrap_or(FAIL);
                    let n = runs.len() as f64;
                    let w: f64 = (0..runs.len())
                        .map(|r| {
                            if hold {
                                field.p(d, hold_time(e, x, r, med) - model.react)
                            } else {
                                field.p(d, push_time(e, x, r, med))
                            }
                        })
                        .sum::<f64>()
                        / n;
                    if w > best.win {
                        let ns: Vec<f64> = runs.iter().filter(|r| r.0.is_finite()).map(|r| r.1 as f64).collect();
                        best = Pick {
                            mode: mi,
                            win: w,
                            med_t: med,
                            med_n: median(&ns).unwrap_or(0.0),
                        };
                    }
                }
                best
            };
            [one(false), one(true)]
        })
        .collect()
}

fn hold_time(e: &Eval, d: &Dist, r: usize, med: f64) -> f64 {
    let (t, _) = d.hold[r];
    if t.is_finite() {
        t as f64
    } else if d.whole {
        (d.end + e.reload.full + med).min(FAIL)
    } else {
        FAIL
    }
}

/// Expected kills per life in one situation, distances drawn with weights `w`.
fn kills_per_life(e: &Eval, field: &Field, model: &Model, pk: &[[Pick; 2]], w: &[f64], sit: Sit, lives: usize) -> f64 {
    let wsum: f64 = w.iter().sum();
    let hold = sit != Sit::Push;
    let h = hold as usize;
    let (imm, enemies) = match sit {
        Sit::Push => (model.imm_push, MAX_ENEMIES),
        Sit::Hold => (model.imm_hold, MAX_ENEMIES),
        Sit::Stream => (model.imm_stream, MAX_STREAM),
    };
    let mag = e.reload.mag;
    let mut rng = Rng(0x5DEE_CE66_D1CE_4E5B ^ (sit as u64));
    let mut total = 0.0;
    for _ in 0..lives {
        let mut have = mag;
        let mut carry = 0.0;
        let mut alive = 1.0;
        let mut kills = 0.0;
        let mut d = 0usize;
        // a second enemy of the same fight: how long they've been shooting when you turn to them
        let mut pending: Option<f64> = None;
        // a switch keeps firing after the kill: the rounds still in the magazine then
        let mut dumping: Option<i64> = None;
        for k in 0..enemies {
            let paired = pending.take();
            let straight = paired.is_some() || (k > 0 && rng.next() < imm);
            let mut gap = match sit {
                Sit::Push => model.gap_min - model.gap_mean * rng.next().ln(),
                Sit::Hold => 0.5 * (model.gap_min - model.gap_mean * rng.next().ln()),
                Sit::Stream => 0.3 - model.stream_gap * rng.next().ln(),
            };
            if let Some(left) = dumping.take() {
                if straight {
                    // still spraying while you turn to the next enemy
                    have = (left - (model.retarget * e.spare_rate).round() as i64).max(0);
                } else {
                    // it empties, and only then can you reload
                    gap = (gap - left as f64 / e.spare_rate.max(1e-9)).max(0.0);
                    have = 0;
                }
            }
            if !straight {
                let mut x = rng.next() * wsum;
                d = 0;
                while d + 1 < w.len() && x >= w[d] {
                    x -= w[d];
                    d += 1;
                }
                if k > 0 {
                    // rounds spent between fights, then a reload if there's time
                    let spare = (e.spare_rate * model.spare_s * -rng.next().ln()).round() as i64;
                    have = (have - spare).max(0);
                    let low = (pk[d][h].med_n.ceil() as i64).max(1);
                    let (n, c) = e.reload.in_gap(have, gap, low);
                    have = n;
                    carry = c;
                }
            }
            let p = &pk[d][h];
            let dist = &e.modes[p.mode].1[d];
            // straight after a kill you're aimed in already: like holding, after turning
            let runs = if hold || straight { &dist.hold } else { &dist.push };
            let r = rng.below(runs.len());
            let (t, n) = runs[r];
            // your time from the moment the fight starts
            let mut you = if straight {
                model.retarget + hold_time(e, dist, r, p.med_t)
            } else if hold {
                hold_time(e, dist, r, p.med_t)
            } else {
                push_time(e, dist, r, p.med_t)
            };
            you += carry;
            carry = 0.0;
            let used = if t.is_finite() {
                n as i64
            } else {
                (p.med_n as i64).max(1)
            } + e.extra[p.mode];
            if used > have {
                you += e.reload.time(used - have);
                have = (mag - (used - have)).max(0);
            } else {
                have -= used;
            }
            if e.dump[p.mode] {
                dumping = Some(have);
            }
            let mut them = if hold && !straight { model.react } else { 0.0 };
            if let Some(head) = paired {
                them -= head;
            } else if !straight {
                if rng.next() < model.free {
                    them += model.free_t;
                } else if rng.next() < model.pair {
                    pending = Some((you - them).min(FAIL) - model.pair_lag);
                }
            }
            // after your first fight, unsuppressed shots have put you on their radar
            if k > 0 && e.quiet && paired.is_none() {
                them += model.stealth;
            }
            alive *= field.with_cover(field.p(d, you.min(FAIL) - them), e.pen, model);
            kills += alive;
            if alive < 1e-4 {
                break;
            }
        }
        total += kills;
    }
    total / lives as f64
}

/// The score: expected kills per life, pushing and holding weighted.
#[derive(Clone, Copy)]
struct Score {
    total: f64,
    push: f64,
    hold: f64,
    stream: f64,
}

fn score(e: &Eval, field: &Field, model: &Model, w: &[f64], lives: usize) -> Score {
    let pk = picks(e, field, model);
    let one = |sit: Sit, wt: f64| {
        if wt > 0.0 {
            kills_per_life(e, field, model, &pk, w, sit, lives)
        } else {
            0.0
        }
    };
    let pw = 1.0 - model.hold_w - model.stream_w;
    let (push, hold, stream) = (
        one(Sit::Push, pw),
        one(Sit::Hold, model.hold_w),
        one(Sit::Stream, model.stream_w),
    );
    Score {
        total: pw * push + model.hold_w * hold + model.stream_w * stream,
        push,
        hold,
        stream,
    }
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

const LIVES_SEARCH: usize = 1500;
const LIVES_FINAL: usize = 6000;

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
    let mut value =
        |gd: &mut GameData, s: &Setup, runs: usize, cache: &mut HashMap<Vec<(String, String)>, f64>| -> f64 {
            let mut k = s.key();
            k.push(("#".into(), runs.to_string()));
            if let Some(x) = cache.get(&k) {
                return *x;
            }
            evals += 1;
            let x = evaluate(gd, &v.weapon, &atts_of(s), model, runs, 1)
                .map(|e| score(&e, field, model, &DIST_W, LIVES_SEARCH).total)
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
    let mut top: Vec<(String, Vec<Option<String>>)> = vec![];
    for (slot, opts) in &options {
        let mut sc: Vec<(f64, Option<String>)> = opts
            .iter()
            .map(|o| {
                let s = with(&lock, slot, o);
                (
                    if ok(&s) {
                        value(gd, &s, RA, &mut cache)
                    } else {
                        f64::NEG_INFINITY
                    },
                    o.clone(),
                )
            })
            .collect();
        sc.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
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
        .map(|s| (value(gd, &s, RA, &mut cache), s))
        .collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    // C: from the best few, swap one slot at a time until nothing improves
    const RC: usize = 100;
    let mut finals: Vec<(f64, Setup)> = vec![];
    for (_, start) in ranked.iter().take(4) {
        let mut cur = start.clone();
        let mut cur_s = value(gd, &cur, RC, &mut cache);
        for _ in 0..4 {
            let mut improved = false;
            for (slot, opts) in &options {
                for o in opts {
                    let s = with(&cur, slot, o);
                    if !ok(&s) {
                        continue;
                    }
                    let x = value(gd, &s, RC, &mut cache);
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
            .map(|e| score(&e, field, model, &DIST_W, LIVES_FINAL).total)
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

/// The field: every primary's pushing fight times, each base gun counted once, each with the
/// mode its player would use there (the quickest median); at each distance only the guns that
/// can kill there (a median under 4 s).
fn field_from(evals: &[(Value, Option<Eval>)], model: &Model) -> Field {
    let mut samples = vec![vec![]; DISTS.len()];
    let mut pens = vec![];
    for (meta, e) in evals {
        if meta["lock"].is_null()
            && is_primary(meta["class"].as_str().unwrap_or(""))
            && let Some(e) = e
        {
            pens.push(e.pen);
            for d in 0..DISTS.len() {
                let times: Vec<Vec<f64>> = e
                    .modes
                    .iter()
                    .map(|m| {
                        let x = &m.1[d];
                        let ts: Vec<f64> = x.push.iter().map(|r| r.0 as f64).collect();
                        let med = median(&ts).unwrap_or(FAIL);
                        (0..x.push.len()).map(|r| push_time(e, x, r, med)).collect()
                    })
                    .collect();
                let best = times
                    .iter()
                    .min_by(|a, b| {
                        median(a)
                            .unwrap_or(FAIL)
                            .partial_cmp(&median(b).unwrap_or(FAIL))
                            .unwrap()
                    })
                    .unwrap();
                // a gun that can't kill at this distance doesn't take the fight
                if median(best).unwrap_or(FAIL) < FAIL / 2.0 {
                    samples[d].extend(best.iter().cloned());
                }
            }
        }
    }
    Field::build(&samples, pens, model.human_sd)
}

const CLOSE_W: [f64; 9] = [0.25, 0.35, 0.25, 0.10, 0.05, 0.0, 0.0, 0.0, 0.0];
const MID_W: [f64; 9] = [0.0, 0.10, 0.25, 0.30, 0.25, 0.10, 0.0, 0.0, 0.0];
const LONG_W: [f64; 9] = [0.0, 0.0, 0.0, 0.05, 0.15, 0.25, 0.25, 0.18, 0.12];

fn report(gd: &mut GameData, meta: &Value, atts: &Atts, e: &Eval, field: &Field, model: &Model) -> Value {
    let pk = picks(e, field, model);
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
    let sc = score(e, field, model, &DIST_W, LIVES_FINAL);
    let band = |w: &[f64]| score(e, field, model, w, LIVES_FINAL).total;
    let st = &cfg.stats;
    let hw = model.hold_w;
    json!({
        "id": meta["id"], "weapon": meta["weapon"], "name": meta["name"], "class": meta["class"], "lock": meta["lock"],
        "attachments": atts.iter().map(|(s, a)| (s.clone(), json!(a))).collect::<Map<String, Value>>(),
        "shown": shown,
        "combat": sc.total, "push": sc.push, "hold": sc.hold, "stream": sc.stream,
        "close": band(&CLOSE_W), "mid": band(&MID_W), "long": band(&LONG_W),
        "per_distance": pk.iter().map(|p| (1.0 - hw) * p[0].win + hw * p[1].win).collect::<Vec<_>>(),
        "win_push": pk.iter().map(|p| p[0].win).collect::<Vec<_>>(),
        "win_hold": pk.iter().map(|p| p[1].win).collect::<Vec<_>>(),
        "modes": pk.iter().map(|p| e.modes[p[0].mode].0.clone()).collect::<Vec<_>>(),
        "t1": pk.iter().map(|p| if p[0].med_t < FAIL { json!(e.ads + p[0].med_t) } else { Value::Null }).collect::<Vec<_>>(),
        "shots": pk.iter().map(|p| p[0].med_n).collect::<Vec<_>>(),
        "ads": e.ads / model.ads_frac, "walk": e.walk, "mag": e.reload.mag, "reload": e.reload.full, "zoom": e.zoom,
        "firerate": st.get("firerate"), "firemodes": st.get("firemodes"), "pellets": st.get("pelletcount"),
        "aimspeed": st.get("aimspeed"), "sprint": st.get("sprintspeed"), "equip": st.get("equipspeed"),
        "damage": st.get("damageGraph"), "multhead": st.get("multhead"), "multtorso": st.get("multtorso"), "multlimb": st.get("multlimb"),
        "bulletspeed": st.get("bulletspeed"), "ammotype": st.get("ammotype"),
        "pen": e.pen, "suppressed": e.quiet,
    })
}

fn alternatives() -> Vec<(&'static str, Model)> {
    let b = overrides(BASE_MODEL);
    vec![
        ("base", b),
        ("comp70", Model { comp: 0.7, ..b }),
        (
            "comp100",
            Model {
                comp: 1.0,
                tau: 0.0,
                ..b
            },
        ),
        ("tau0", Model { tau: 0.0, ..b }),
        ("tau15", Model { tau: 0.15, ..b }),
        ("aimsharp", Model { aim: 1.0, ..b }),
        ("aimwide", Model { aim: 3.0, ..b }),
        ("ads0", Model { ads_frac: 0.0, ..b }),
        ("ads1", Model { ads_frac: 1.0, ..b }),
        (
            "push",
            Model {
                hold_w: 0.0,
                stream_w: 0.0,
                ..b
            },
        ),
        (
            "hold",
            Model {
                hold_w: 1.0,
                stream_w: 0.0,
                ..b
            },
        ),
        (
            "stream",
            Model {
                hold_w: 0.0,
                stream_w: 1.0,
                ..b
            },
        ),
        ("stream0", Model { stream_w: 0.0, ..b }),
        ("react0", Model { react: 0.0, ..b }),
        ("react30", Model { react: 0.3, ..b }),
        (
            "snappy",
            Model {
                flick_s: 0.8,
                flick_a: 0.6,
                settle: 0.2,
                strafe: 0.3,
                ..b
            },
        ),
        (
            "duel",
            Model {
                imm_push: 0.0,
                imm_hold: 0.0,
                gap_min: 30.0,
                gap_mean: 1.0,
                ..b
            },
        ),
        (
            "streams",
            Model {
                imm_push: 0.5,
                imm_hold: 0.7,
                gap_min: 0.5,
                gap_mean: 2.0,
                ..b
            },
        ),
        ("sd04", Model { human_sd: 0.04, ..b }),
        ("sd16", Model { human_sd: 0.16, ..b }),
        ("overshoot0", Model { overshoot: 0.0, ..b }),
        ("overshoot30", Model { overshoot: 0.3, ..b }),
        ("mob0", Model { mob: 0.0, ..b }),
        ("mob2x", Model { mob: 0.08, ..b }),
        ("click300", Model { click_rpm: 300.0, ..b }),
        ("click480", Model { click_rpm: 480.0, ..b }),
        ("zoom0", Model { zoom_k: 0.0, ..b }),
        ("zoom2x", Model { zoom_k: 0.8, ..b }),
        (
            "ballistics0",
            Model {
                drop_err: 0.0,
                lead_err: 0.0,
                ..b
            },
        ),
        (
            "ballistics2x",
            Model {
                drop_err: 0.3,
                lead_err: 0.7,
                ..b
            },
        ),
        ("aimtorso", Model { aim_y: 0.0, ..b }),
        ("aimneck", Model { aim_y: 1.0, ..b }),
        ("compsd0", Model { comp_sd: 0.0, ..b }),
        ("compsd10", Model { comp_sd: 0.1, ..b }),
        ("compsd30", Model { comp_sd: 0.3, ..b }),
        ("cover0", Model { cover: 0.0, ..b }),
        ("cover40", Model { cover: 0.4, ..b }),
        (
            "wallsthin",
            Model {
                walls: &WALLS_THIN,
                ..b
            },
        ),
        (
            "wallsthick",
            Model {
                walls: &WALLS_THICK,
                ..b
            },
        ),
        ("spare0", Model { spare_s: 0.0, ..b }),
        ("spare2x", Model { spare_s: 0.6, ..b }),
        ("stealth0", Model { stealth: 0.0, ..b }),
        ("stealth2x", Model { stealth: 0.12, ..b }),
        ("free20", Model { free: 0.2, ..b }),
        ("free70", Model { free: 0.7, ..b }),
        ("pair0", Model { pair: 0.0, ..b }),
        ("pair50", Model { pair: 0.5, ..b }),
        ("bursts0", Model { burst_n: 0.0, ..b }),
        ("bursts8", Model { burst_n: 8.0, ..b }),
        ("burstpro", Model { burst_late: 0.0, ..b }),
        ("burstbad", Model { burst_late: 0.2, ..b }),
        ("nohead", Model { head_y: 0.0, ..b }),
        ("pullfree", Model { max_pull: 0.0, ..b }),
        ("pull8", Model { max_pull: 8.0, ..b }),
        ("sprint0", Model { sprint_frac: 0.0, ..b }),
        ("sprint1", Model { sprint_frac: 1.0, ..b }),
        (
            "comp90",
            Model {
                comp: 0.9,
                tau: 0.1,
                ..b
            },
        ),
    ]
}

/// Score fixed setups (rows of a search.json) under each model: `ONLY_MODELS=base,tau0` to pick.
fn rescore(rows: Vec<Value>, dir: &str, models: Vec<(&'static str, Model)>, full: bool) -> Map<String, Value> {
    let rows = Arc::new(rows);
    let mut out = Map::new();
    let t = Instant::now();
    for (name, m) in models {
        let r2 = rows.clone();
        let ev: Vec<(Value, Option<Eval>)> = parallel(dir, (0..rows.len()).collect(), move |gd, i| {
            let row = &r2[*i];
            let mut atts: Atts = row["attachments"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(s, a)| (s.clone(), a.as_str().unwrap().to_string()))
                .collect();
            atts.sort();
            (
                row.clone(),
                evaluate(gd, row["weapon"].as_str().unwrap(), &atts, &m, 300, 4),
            )
        });
        let field = field_from(&ev, &m);
        let mut per = Map::new();
        if full {
            let mut gd = load(dir);
            for (row, e) in &ev {
                let Some(e) = e else { continue };
                let atts: Atts = row["attachments"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(s, a)| (s.clone(), a.as_str().unwrap().to_string()))
                    .collect();
                let mut r = report(&mut gd, row, &atts, e, &field, &m);
                r["evals"] = row["evals"].clone();
                per.insert(row["id"].as_str().unwrap().to_string(), r);
            }
        } else {
            for (row, e) in &ev {
                let Some(e) = e else { continue };
                let pk = picks(e, &field, &m);
                let sc = score(e, &field, &m, &DIST_W, LIVES_FINAL / 2);
                let hw = m.hold_w;
                per.insert(
                    row["id"].as_str().unwrap().to_string(),
                    json!({"combat": sc.total, "push": sc.push, "hold": sc.hold, "stream": sc.stream,
                        "per_distance": pk.iter().map(|p| (1.0 - hw) * p[0].win + hw * p[1].win).collect::<Vec<_>>()}),
                );
            }
        }
        eprintln!("{name}: {:.0} s", t.elapsed().as_secs_f64());
        out.insert(name.to_string(), Value::Object(per));
    }
    out
}

/// `MODEL="flick_a=1.5,settle=0.15"`: try other numbers without editing BASE_MODEL.
fn overrides(mut m: Model) -> Model {
    let Ok(s) = std::env::var("MODEL") else { return m };
    for kv in s.split(',').filter(|x| !x.is_empty()) {
        let (k, v) = kv.split_once('=').expect("MODEL: name=value");
        let v: f64 = v.parse().expect("MODEL: a number");
        let f = match k {
            "comp" => &mut m.comp,
            "tau" => &mut m.tau,
            "ads_frac" => &mut m.ads_frac,
            "human_sd" => &mut m.human_sd,
            "retarget" => &mut m.retarget,
            "click_rpm" => &mut m.click_rpm,
            "tap_rpm" => &mut m.tap_rpm,
            "burst_n" => &mut m.burst_n,
            "burst_gap" => &mut m.burst_gap,
            "burst_late" => &mut m.burst_late,
            "max_pull" => &mut m.max_pull,
            "sprint_frac" => &mut m.sprint_frac,
            "head_y" => &mut m.head_y,
            "aim" => &mut m.aim,
            "flick_s" => &mut m.flick_s,
            "flick_a" => &mut m.flick_a,
            "settle" => &mut m.settle,
            "strafe" => &mut m.strafe,
            "steady" => &mut m.steady,
            "off_s" => &mut m.off_s,
            "off_a" => &mut m.off_a,
            "zoom_k" => &mut m.zoom_k,
            "drop_err" => &mut m.drop_err,
            "lead_err" => &mut m.lead_err,
            "target_v" => &mut m.target_v,
            "wait" => &mut m.wait,
            "overshoot" => &mut m.overshoot,
            "mob" => &mut m.mob,
            "hold_w" => &mut m.hold_w,
            "react" => &mut m.react,
            "hold_flick" => &mut m.hold_flick,
            "imm_push" => &mut m.imm_push,
            "imm_hold" => &mut m.imm_hold,
            "gap_min" => &mut m.gap_min,
            "gap_mean" => &mut m.gap_mean,
            "aim_y" => &mut m.aim_y,
            "comp_sd" => &mut m.comp_sd,
            "cover" => &mut m.cover,
            "cover_edge" => &mut m.cover_edge,
            "spare_s" => &mut m.spare_s,
            "stealth" => &mut m.stealth,
            "pair" => &mut m.pair,
            "pair_lag" => &mut m.pair_lag,
            "stream_w" => &mut m.stream_w,
            "imm_stream" => &mut m.imm_stream,
            "stream_gap" => &mut m.stream_gap,
            "free" => &mut m.free,
            "free_t" => &mut m.free_t,
            _ => panic!("MODEL: no setting {k}"),
        };
        *f = v;
    }
    m
}

/// Which guns the tier list scores (written to `out`): every gun in the live data (test guns left
/// out), plus every attachment that turns a gun into a different gun, scored as its own entry with
/// that attachment locked on. An attachment is its own gun when it is:
/// * in the game's "Conversions" category (new calibre / ammo family, e.g. 6.5 Grendel, .50 BMG);
/// * a BARS barrel (AK-12 / AK103 / AK105 into the AK-107 / 109 family);
/// * outside the ammo slot and changes the calibre or pellet count (the Can Cannon's barrels);
/// * outside the ammo slot and adds full-auto to a gun without it (Gyrojet, FIVE-0, HCAR open
///   bolt), or a marksman barrel that makes an automatic semi-only (the MK12 SPR's).
///
/// Ordinary ammo (hollow point, armour piercing, slugs ...), burst / semi trigger groups and the
/// like are just part of a setup, so the search picks them when they help. A gun's other variant
/// attachments are left out of each entry, so the standard gun can't quietly become a conversion.
fn write_variants(out: &str, dir: &str) {
    let mut gd = GameData::from_json(gz(&format!("{dir}/game_data.json.gz")), None).unwrap();
    let auto = |st: &Map<String, Value>| st.get("firemodes").and_then(Value::as_array).is_some_and(|f| f.iter().any(|x| *x == Value::Bool(true)));
    let same = |a: Option<&Value>, b: Option<&Value>| match (a, b) {
        (Some(a), Some(b)) => recoilsim_core::edit::py_eq(a, b),
        (a, b) => a.is_none_or(Value::is_null) && b.is_none_or(Value::is_null),
    };
    let mut entries = vec![];
    for wn in gd.weapon_names() {
        if gd.is_test_weapon(&wn) {
            continue;
        }
        let base = gd.compile(&wn, &vec![]).unwrap().stats.clone();
        let w = gd.raw_weapons[&wn].clone();
        let mut found = vec![];
        for (slot, atts) in w["attachments"].as_object().into_iter().flatten() {
            let names: Vec<String> = match atts {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                Value::Object(o) => o.keys().cloned().collect(),
                _ => vec![],
            };
            for an in names {
                if gd.is_test_attachment(&wn, slot, &an) {
                    continue;
                }
                let info = gd.raw_attachments.get(&an).cloned().unwrap_or(Value::Null);
                let why = if info.get("category").and_then(Value::as_str) == Some("Conversions") || an.contains("BARS Barrel") {
                    true
                } else if slot != "Ammo" {
                    let Some(cfg) = gd.compile(&wn, &vec![(slot.clone(), an.clone())]) else { continue };
                    let st = &cfg.stats;
                    !same(st.get("ammotype"), base.get("ammotype"))
                        || !same(st.get("pelletcount"), base.get("pelletcount"))
                        || (auto(st) && !auto(&base))
                        || (an == "Long Barrel (DMR)" && auto(&base) && !auto(st))
                } else {
                    false
                };
                if why {
                    let disp = info.get("displayname").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(&an).to_string();
                    found.push((slot.clone(), an, disp));
                }
            }
        }
        let text = |k: &str| w["data"].get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
        let name = text("displayname").or_else(|| text("name")).unwrap_or(wn.clone());
        let all: Vec<Value> = found.iter().map(|(s, a, _)| json!([s, a])).collect();
        entries.push(json!({"id": wn, "weapon": wn, "class": w["class"], "name": name, "lock": null, "exclude": all}));
        for (s, a, disp) in &found {
            let me = json!([s, a]);
            entries.push(json!({"id": format!("{wn} | {disp}"), "weapon": wn, "class": w["class"], "name": format!("{name} ({disp})"),
                                "lock": me, "exclude": all.iter().filter(|x| **x != me).collect::<Vec<_>>()}));
        }
    }
    let guns = entries.iter().filter(|e| e["lock"].is_null()).count();
    let mut text = String::new();
    py_json(&Value::Array(entries.clone()), &mut text);
    std::fs::write(out, text).unwrap();
    println!("{} entries, {guns} guns", entries.len());
}

/// JSON as Python's json.dumps(v, indent=0) writes it (the file's format before this was ported).
fn py_json(v: &Value, out: &mut String) {
    match v {
        Value::Array(a) if !a.is_empty() => {
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                py_json(x, out);
            }
            out.push_str("\n]");
        }
        Value::Object(o) if !o.is_empty() => {
            out.push_str("{\n");
            for (i, (k, x)) in o.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                py_str(k, out);
                out.push_str(": ");
                py_json(x, out);
            }
            out.push_str("\n}");
        }
        Value::String(s) => py_str(s, out),
        _ => out.push_str(&v.to_string()),
    }
}

fn py_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "variants" {
        write_variants(&a[1], a.get(2).map(String::as_str).unwrap_or("data"));
        return;
    }
    let dir = a
        .get(if a[0] == "try" { 4 } else { 3 })
        .cloned()
        .unwrap_or_else(|| "data".into());
    let model = overrides(BASE_MODEL);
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
            eprintln!("field from the bare guns ({} variants)", vs.len());
            let shared: Arc<Vec<(Variant, Value)>> = Arc::new(vs);
            let idx: Vec<usize> = (0..shared.len()).collect();
            let sh = shared.clone();
            let bare: Vec<(Value, Option<Eval>)> = parallel(&dir, idx.clone(), move |gd, i| {
                let (v, meta) = &sh[*i];
                // variants the default list excludes (joke conversions) aren't scored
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
            let skip: Arc<Vec<bool>> = Arc::new(bare.iter().map(|b| b.1.is_none()).collect());
            // two rounds: the second against the field of everyone's first-round best setups
            let mut field = field0;
            let mut found: Vec<Option<(Atts, usize)>> = vec![];
            for round in 0..2 {
                let (sh1, f, skip) = (sh.clone(), field.clone(), skip.clone());
                found = parallel(&dir, idx.clone(), move |gd, i| {
                    if skip[*i] {
                        return None;
                    }
                    let (v, _) = &sh1[*i];
                    let tv = Instant::now();
                    match search(gd, v, &f, &model) {
                        Ok((s, n)) => {
                            eprintln!("    {} : {} evals, {:.1} s", v.id, n, tv.elapsed().as_secs_f64());
                            Some((atts_of(&s), n))
                        }
                        Err(err) => {
                            eprintln!("    {} : {err}", v.id);
                            None
                        }
                    }
                });
                if round == 1 {
                    break;
                }
                let picked: Arc<Vec<Option<Atts>>> =
                    Arc::new(found.iter().map(|f| f.as_ref().map(|x| x.0.clone())).collect());
                let (m2, p2, sh2) = (metas.clone(), picked.clone(), sh.clone());
                let evs: Vec<(Value, Option<Eval>)> = parallel(&dir, idx.clone(), move |gd, i| {
                    let e = p2[*i]
                        .as_ref()
                        .and_then(|a| evaluate(gd, &sh2[*i].0.weapon, a, &model, 200, 3));
                    (m2[*i].clone(), e)
                });
                field = Arc::new(field_from(&evs, &model));
                eprintln!(
                    "round 1 done ({:.0} s); searching again against the new field",
                    t.elapsed().as_secs_f64()
                );
            }
            let rows: Vec<Value> = metas
                .iter()
                .zip(&found)
                .filter_map(|(m, f)| {
                    f.as_ref().map(|(atts, n)| {
                        let mut r = m.clone();
                        r["attachments"] = json!(
                            atts.iter()
                                .map(|(s, a)| (s.clone(), json!(a)))
                                .collect::<Map<String, Value>>()
                        );
                        r["evals"] = json!(n);
                        r
                    })
                })
                .collect();
            // the reported numbers: everyone's best setup, scored against the field they make
            let out = rescore(rows, &dir, vec![("base", model)], true);
            let rows: Vec<Value> = out["base"].as_object().unwrap().values().cloned().collect();
            let out = json!({"dists": DISTS, "weights": DIST_W, "model": format!("{model:?}"), "rows": rows});
            std::fs::write(&a[2], serde_json::to_string(&out).unwrap()).unwrap();
            eprintln!("done: {} rows, {:.0} s", rows.len(), t.elapsed().as_secs_f64());
        }
        "try" => {
            // try <search.json> <variants.json> <out.json>: the setups in a search.json make the
            // field under today's model; the variants of the guns in ONLY are searched again
            // against it, and every row is scored (the searched ones with their new setups)
            let found: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
            let mut rows: Vec<Value> = found["rows"].as_array().unwrap().clone();
            let only: Vec<String> = std::env::var("ONLY")
                .expect("try: ONLY=weapon,weapon")
                .split(',')
                .map(str::to_string)
                .collect();
            let rows2 = Arc::new(rows.clone());
            let ev: Vec<(Value, Option<Eval>)> = parallel(&dir, (0..rows.len()).collect(), move |gd, i| {
                let row = &rows2[*i];
                let mut atts: Atts = row["attachments"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(s, a)| (s.clone(), a.as_str().unwrap().to_string()))
                    .collect();
                atts.sort();
                (
                    row.clone(),
                    evaluate(gd, row["weapon"].as_str().unwrap(), &atts, &model, 200, 3),
                )
            });
            let field = Arc::new(field_from(&ev, &model));
            let vs: Vec<(Variant, Value)> = variants(&a[2])
                .into_iter()
                .filter(|v| only.contains(&v.0.weapon))
                .collect();
            let vs = Arc::new(vs);
            let (v2, f2) = (vs.clone(), field.clone());
            let got: Vec<Option<Atts>> = parallel(&dir, (0..vs.len()).collect(), move |gd, i| {
                search(gd, &v2[*i].0, &f2, &model).ok().map(|(s, _)| atts_of(&s))
            });
            for ((v, _), g) in vs.iter().zip(&got) {
                let Some(atts) = g else { continue };
                let j = rows.iter().position(|r| r["id"] == json!(v.id));
                let mut r = match j {
                    Some(j) => rows[j].clone(),
                    None => vs.iter().find(|x| x.0.id == v.id).unwrap().1.clone(),
                };
                r["attachments"] = json!(
                    atts.iter()
                        .map(|(s, a)| (s.clone(), json!(a)))
                        .collect::<Map<String, Value>>()
                );
                match j {
                    Some(j) => rows[j] = r,
                    None => rows.push(r),
                }
            }
            let out = rescore(rows, &dir, vec![("base", model)], true);
            let rows: Vec<Value> = out["base"].as_object().unwrap().values().cloned().collect();
            let out = json!({"dists": DISTS, "weights": DIST_W, "model": format!("{model:?}"), "rows": rows});
            std::fs::write(&a[3], serde_json::to_string(&out).unwrap()).unwrap();
            eprintln!("done, {:.0} s", t.elapsed().as_secs_f64());
        }
        "rescore" | "quick" => {
            // quick: today's model on the setups in a search.json, written like a search.json
            let found: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
            let rows: Vec<Value> = found["rows"].as_array().unwrap().clone();
            if a[0] == "quick" {
                let out = rescore(rows, &dir, vec![("base", model)], true);
                let rows: Vec<Value> = out["base"].as_object().unwrap().values().cloned().collect();
                let out = json!({"dists": DISTS, "weights": DIST_W, "model": format!("{model:?}"), "rows": rows});
                std::fs::write(&a[2], serde_json::to_string(&out).unwrap()).unwrap();
            } else {
                let only: Option<Vec<String>> = std::env::var("ONLY_MODELS")
                    .ok()
                    .map(|s| s.split(',').map(str::to_string).collect());
                let models = alternatives()
                    .into_iter()
                    .filter(|m| only.as_ref().is_none_or(|o| o.iter().any(|x| x == m.0)))
                    .collect();
                let out = rescore(rows, &dir, models, false);
                std::fs::write(&a[2], serde_json::to_string(&Value::Object(out)).unwrap()).unwrap();
            }
            eprintln!("done, {:.0} s", t.elapsed().as_secs_f64());
        }
        "kick" => {
            // kick <weapon> <slot=att;...> [data dir]: one shot's kick, aimed: the peak of where the
            // gun points (degrees) and the time until it's back within a quarter of that peak
            let mut gd = load(a.get(3).map(String::as_str).unwrap_or("data"));
            let atts: Atts = a[2]
                .split(';')
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let (s, v) = x.split_once('=').unwrap();
                    (s.to_string(), v.to_string())
                })
                .collect();
            let cfg = gd.compile(&a[1], &atts).unwrap();
            let (peak, back) = one_kick(&cfg, 0);
            println!("{peak:.3} {back:.3}");
        }
        "shake" => {
            // shake <weapon> <slot=att;...> [data dir]: the visual camera shake (CameraHead, which
            // moves the view but not the bullets) over a 10-round spray: RMS and peak, degrees
            let mut gd = load(a.get(3).map(String::as_str).unwrap_or("data"));
            let atts: Atts = a[2]
                .split(';')
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let (s, v) = x.split_once('=').unwrap();
                    (s.to_string(), v.to_string())
                })
                .collect();
            let cfg = gd.compile(&a[1], &atts).unwrap();
            let (mut sum, mut n, mut peak) = (0.0f64, 0.0f64, 0.0f64);
            for seed in 0..20u32 {
                let st = SimSettings {
                    distance: 100.0,
                    shots: Some(10),
                    gravity: false,
                    runs: 1,
                    seed: Some(vec![seed]),
                    record_track: true,
                    ..SimSettings::default()
                };
                let res = simulate(&cfg, &st);
                let end = res.plan.sample_times.last().copied().unwrap_or(0.0);
                for row in res.track.iter().filter(|r| r[0] <= end) {
                    let h = &row[row.len() - 3..];
                    let m = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt().to_degrees();
                    sum += m * m;
                    n += 1.0;
                    peak = peak.max(m);
                }
            }
            println!("{:.3} {:.3}", (sum / n.max(1.0)).sqrt(), peak);
        }
        "probe" => {
            // probe <weapon> <slot=att;slot=att> <distance> <mode index> [data dir]: the average
            // climb, the pull-down and the scatter per shot (held trigger)
            let mut gd = load(a.get(4).map(String::as_str).unwrap_or("data"));
            let atts: Atts = a[2]
                .split(';')
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let (s, v) = x.split_once('=').unwrap();
                    (s.to_string(), v.to_string())
                })
                .collect();
            let cfg = gd.compile(&a[1], &atts).unwrap();
            let dist: f64 = a[3].parse().unwrap();
            let mode: i64 = a.get(5).map(|x| x.parse().unwrap()).unwrap_or(0);
            let st = SimSettings {
                distance: dist,
                firemode_index: mode,
                shots: Some(20),
                gravity: false,
                runs: 200,
                seed: Some(vec![1]),
                ..SimSettings::default()
            };
            let res = simulate(&cfg, &st);
            let t0 = res.plan.sample_times[0];
            let times: Vec<f64> = res.plan.sample_times.iter().map(|t| t - t0).collect();
            let path = mean_path(&cfg, &st, false).0;
            let pull = pull_down(&path, &times, model.comp, model.tau);
            for s in 0..res.shots.min(20) {
                let (mut sx, mut sy, mut sxx, mut syy) = (0.0, 0.0, 0.0, 0.0);
                for r in 0..res.runs {
                    let i = res.idx(r, s, 0);
                    let (x, y) = (res.impacts[i * 2], res.impacts[i * 2 + 1]);
                    sx += x;
                    sy += y;
                    sxx += x * x;
                    syy += y * y;
                }
                let n = res.runs as f64;
                let (mx, my) = (sx / n, sy / n);
                println!(
                    "{s:2} t {:.3}  mean ({:6.2},{:6.2})  pull ({:6.2},{:6.2})  sd ({:.2},{:.2})",
                    times[s],
                    mx,
                    my,
                    pull[s][0],
                    pull[s][1],
                    (sxx / n - mx * mx).max(0.0).sqrt(),
                    (syy / n - my * my).max(0.0).sqrt()
                );
            }
        }
        other => panic!("unknown command {other}"),
    }
}
