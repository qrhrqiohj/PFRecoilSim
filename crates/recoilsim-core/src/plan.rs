//! When each shot fires (frame-quantised, like the game): recoilsim/simulate.py's plan_shots and
//! _plan_trigger_holds.

use serde_json::{Map, Value};

use crate::gamedata::Config;
use crate::springs::ScalarSpring;
use crate::value::{jget, jget_or, jnum, jtrue, jtruthy, py_num_str};

/// Time the game's fire loop takes per round inside one frame (simulate.SHOT_PROC_TIME).
pub const SHOT_PROC_TIME: f64 = 0.0005;

/// A fire mode as the data has it: `true` (auto), a number (1 semi, n burst) or a name.
#[derive(Clone, Debug, PartialEq)]
pub enum Fm {
    Bool(bool),
    Num(f64),
    Str(String),
}

impl Fm {
    pub fn from_json(v: &Value) -> Fm {
        match v {
            Value::Bool(b) => Fm::Bool(*b),
            Value::Number(n) => Fm::Num(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => Fm::Str(s.clone()),
            other => Fm::Str(other.to_string()),
        }
    }
    pub fn is_auto(&self) -> bool {
        matches!(self, Fm::Bool(true))
    }
    fn num(&self) -> Option<f64> {
        match self {
            Fm::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Fm::Num(x) => Some(*x),
            Fm::Str(_) => None,
        }
    }
    /// Python `fm == x` for a number.
    pub fn eq_num(&self, x: f64) -> bool {
        self.num() == Some(x)
    }
    pub fn eq_str(&self, s: &str) -> bool {
        matches!(self, Fm::Str(x) if x == s)
    }
    /// Python `fm == v` for a JSON value.
    fn eq_json(&self, v: &Value) -> bool {
        match (self, v) {
            (Fm::Str(a), Value::String(b)) => a == b,
            (Fm::Str(_), _) | (_, Value::String(_)) => false,
            (a, b) => jnum(b).is_some() && a.num() == jnum(b),
        }
    }
    pub fn to_json(&self) -> Value {
        match self {
            Fm::Bool(b) => Value::Bool(*b),
            Fm::Num(x) => serde_json::Number::from_f64(*x).map(Value::Number).unwrap_or(Value::Null),
            Fm::Str(s) => Value::String(s.clone()),
        }
    }
}

/// simulate.firemode_label
pub fn firemode_label(fm: &Fm) -> String {
    match fm {
        Fm::Bool(true) => "AUTO".into(),
        _ if fm.eq_num(1.0) => "SEMI".into(),
        Fm::Bool(false) => "BURST 0".into(),
        Fm::Num(x) => format!("BURST {}", x.trunc() as i64),
        Fm::Str(s) => s.clone(),
    }
}

/// The gun's fire modes (`stats.get("firemodes") or [True]`, a lone value as a list).
pub fn firemodes(stats: &Map<String, Value>) -> Vec<Fm> {
    match stats.get("firemodes") {
        Some(v) if jtruthy(v) => match v {
            Value::Array(a) => a.iter().map(Fm::from_json).collect(),
            other => vec![Fm::from_json(other)],
        },
        _ => vec![Fm::Bool(true)],
    }
}

/// Simulation settings (simulate.SimSettings).
#[derive(Clone, Debug)]
pub struct SimSettings {
    pub distance: f64,
    pub aiming: bool,
    pub stance: String,
    pub firemode_index: i64,
    pub shots: Option<i64>,
    pub fps: f64,
    pub trigger_rpm: Option<f64>,
    pub aim_point: String,
    pub aim_offset: Option<f64>,
    pub gravity: bool,
    pub health: f64,
    pub runs: usize,
    pub seed: Option<Vec<u32>>,
    pub record_track: bool,
    pub keep_rays: bool,
    pub trigger_holds: Option<Vec<(f64, Option<f64>)>>,
    pub track_end: Option<f64>,
    pub track_start: Option<f64>,
    pub firemode_label: Option<String>,
    pub controller: bool,
}

impl Default for SimSettings {
    fn default() -> Self {
        SimSettings {
            distance: 50.0,
            aiming: true,
            stance: "stand".into(),
            firemode_index: 0,
            shots: None,
            fps: 60.0,
            trigger_rpm: None,
            aim_point: "torso".into(),
            aim_offset: None,
            gravity: true,
            health: 100.0,
            runs: 1,
            seed: None,
            record_track: false,
            keep_rays: false,
            trigger_holds: None,
            track_end: None,
            track_start: None,
            firemode_label: None,
            controller: false,
        }
    }
}

/// simulate.firemode_index: by name when given (attachments can add or remove modes), else index.
pub fn firemode_index(stats: &Map<String, Value>, st: &SimSettings) -> usize {
    let fms = firemodes(stats);
    if let Some(l) = st.firemode_label.as_deref().filter(|l| !l.is_empty()) {
        return fms.iter().position(|f| firemode_label(f) == l).unwrap_or(0);
    }
    st.firemode_index.max(0).min(fms.len() as i64 - 1).max(0) as usize
}

#[derive(Clone, Debug)]
pub struct ShotPlan {
    pub fire_times: Vec<f64>,
    pub sample_times: Vec<f64>,
    pub impulse_times: Vec<f64>,
    pub firerates: Vec<f64>,
    pub firemode: Fm,
    pub label: String,
}

fn frame_at_or_after(t: f64, fps: f64) -> f64 {
    (t * fps - 1e-9).ceil() / fps
}

fn frame_of(x: f64, fps: f64) -> f64 {
    (x * fps - 1e-9).ceil()
}

struct RateCtx<'a> {
    base_rate: f64,
    autoburst: f64,
    burstfirerate: f64,
    fm_auto: bool,
    heat_active: bool,
    heatcap: f64,
    heatmin: f64,
    anim_cap: f64,
    heat: &'a mut ScalarSpring,
}

impl RateCtx<'_> {
    fn current_rate(&mut self, t: f64, n_fired: i64) -> f64 {
        let mut rate = self.base_rate;
        if self.autoburst != 0.0 && self.fm_auto && (n_fired as f64) < self.autoburst && self.burstfirerate != 0.0 {
            rate = self.burstfirerate;
        }
        if self.heat_active {
            rate *= self.heat.pos(t);
            if self.heatcap != 0.0 {
                rate = rate.min(self.heatcap);
            }
            if self.heatmin != 0.0 {
                rate = rate.max(self.heatmin);
            }
        }
        rate.min(self.anim_cap).max(1e-6)
    }
}

pub fn plan_shots(cfg: &Config, st: &SimSettings) -> ShotPlan {
    let stats = &cfg.stats;
    let fms = firemodes(stats);
    let idx = firemode_index(stats, st);
    let fm = fms[idx].clone();
    let mag = jget_or(stats, "magsize", 1.0).ceil() as i64;
    let n_shots = st.shots.filter(|s| *s != 0).unwrap_or(mag).max(1);

    let mut base_rate = match stats.get("firerate") {
        Some(v) if jtruthy(v) => v.clone(),
        _ => Value::from(600),
    };
    if let Value::Array(a) = &base_rate {
        base_rate = if jtrue(stats, "variablefirerate") && idx < a.len() { a[idx].clone() } else { a[0].clone() };
    }
    let base_rate = jnum(&base_rate).unwrap_or(600.0);
    let aimedfirerate = if st.aiming { jget(stats, "aimedfirerate").filter(|x| *x != 0.0) } else { None };
    let firecap = jget(stats, "firecap").filter(|x| *x != 0.0);
    let autoburst = jget_or(stats, "autoburst", 0.0);
    let burstfirerate = jget_or(stats, "burstfirerate", 0.0);

    // animation-limited fire rate (FirearmObject._effectiveAnimationFirerate)
    let anims = &cfg.anims;
    let anim_len = |a: &Value| -> f64 {
        let ds = a.get("ds").and_then(Value::as_f64).unwrap_or(0.0);
        let ts = a.get("ts").filter(|v| jtruthy(v)).and_then(Value::as_f64).unwrap_or(0.5);
        let rt = a.get("rt").filter(|v| jtruthy(v)).and_then(Value::as_f64).unwrap_or(0.5);
        ds * ts + rt
    };
    let mut times = vec![];
    if let Some(ofa) = stats.get("onfireanim").filter(|v| jtruthy(v)) {
        let key = match ofa {
            Value::String(s) => s.clone(),
            v => jnum(v).map(py_num_str).unwrap_or_default(),
        };
        if let Some(a) = anims.get(&key) {
            times.push(anim_len(a));
        }
    }
    if jget(stats, "magsize") == Some(1.0) && !jtrue(stats, "chambered") {
        let pre = match stats.get("altreloadlong") {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        if let Some(a) = anims.get(&format!("{pre}reload")).filter(|a| jtruthy(a)) {
            times.push(anim_len(a));
        }
    }
    let longest = times.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let anim_cap = if !times.is_empty() && longest > 0.0 { 60.0 / longest } else { f64::INFINITY };

    let heat_kick = jget_or(stats, "heatfireratekick", 0.0);
    let ignore: Vec<Value> = match stats.get("heatfirerateignorelist") {
        Some(Value::Array(a)) => a.clone(),
        _ => vec![],
    };
    let heat_active = heat_kick != 0.0 && !ignore.iter().any(|v| fm.eq_json(v));
    let mut heat = ScalarSpring::new(
        1.0,
        jget_or(stats, "heatfireratedamping", 3.0),
        jget_or(stats, "heatfireratespeed", 5.0),
        None,
    );

    let fps = st.fps;
    let firedelay = if fm.eq_str("SINGLE") {
        0.0
    } else if fm.eq_str("DOUBLE") {
        jget_or(stats, "doubleactiondelay", 0.0)
    } else {
        jget_or(stats, "firedelay", 0.0)
    };
    let recoildelay = match stats.get("recoildelay") {
        None | Some(Value::Null) => firedelay,
        Some(v) => jnum(v).unwrap_or(firedelay),
    };

    let mut rc = RateCtx {
        base_rate,
        autoburst,
        burstfirerate,
        fm_auto: fm.is_auto(),
        heat_active,
        heatcap: jget_or(stats, "heatfireratecap", 0.0),
        heatmin: jget_or(stats, "heatfireratemin", 0.0),
        anim_cap,
        heat: &mut heat,
    };

    let mut is_auto = fm.is_auto();
    let mut burst_size = 1i64;
    if let Fm::Num(x) = fm {
        burst_size = x.trunc() as i64;
    } else if fm.eq_str("SWITCH") {
        is_auto = true;
    }
    let mut click_interval = if !is_auto { st.trigger_rpm.filter(|r| *r != 0.0).map(|r| 60.0 / r) } else { None };
    if let Some(ci) = click_interval.as_mut()
        && fm.eq_str("BINARY")
    {
        *ci /= 2.0;
    }
    let not_semi_or_auto = !fm.is_auto() && !fm.eq_num(1.0);

    let (fire_times, rates) = if let Some(holds) = st.trigger_holds.as_ref().filter(|h| !h.is_empty()) {
        let mut hs: Vec<(f64, f64)> = holds
            .iter()
            .map(|(a, b)| {
                let b = b.unwrap_or(f64::INFINITY);
                (*a, b.max(frame_at_or_after(*a, fps) + 0.5 / fps))
            })
            .collect();
        hs.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        plan_trigger_holds(stats, &fm, &hs, n_shots, fps, &mut rc, recoildelay, aimedfirerate, firecap, autoburst, heat_kick)
    } else {
        let (mut fire_times, mut rates) = (vec![], vec![]);
        let mut next_shot = 0.0f64;
        let mut frame = 0i64;
        let mut burst = 0i64;
        let mut disable_until = -1.0f64;
        let mut next_click = 0.0f64;
        let mut n_fired = 0i64;
        let mut guard = 0;
        let forcecap = jtrue(stats, "forcecap");
        while n_fired < n_shots && guard < 2_000_000 {
            guard += 1;
            let t = frame as f64 / fps;
            if !is_auto {
                let ready = burst == 0 && (next_shot < t || n_fired == 0) && t >= disable_until;
                let press = match click_interval {
                    None => ready,
                    Some(ci) => {
                        let p = t >= next_click - 1e-9;
                        if p {
                            next_click += ci;
                        }
                        p
                    }
                };
                if press && t >= disable_until {
                    if burst == 0 && (next_shot < t || n_fired == 0) {
                        burst = burst_size;
                    }
                    if next_shot < t {
                        next_shot = t;
                    }
                    if forcecap && let Some(fc) = firecap {
                        disable_until = t + 60.0 / fc * burst_size as f64;
                    }
                }
            }
            let mut now = t;
            while n_fired < n_shots && now >= next_shot - 1e-9 && (is_auto || burst > 0) {
                fire_times.push(t);
                n_fired += 1;
                if burst != 0 {
                    burst -= 1;
                }
                if heat_active {
                    rc.heat.advance(t + recoildelay);
                }
                let rate = rc.current_rate(t, n_fired);
                rates.push(rate);
                if burst <= 0 && firecap.is_some() && not_semi_or_auto {
                    next_shot = now + 60.0 / firecap.unwrap();
                } else if let Some(afr) = aimedfirerate {
                    next_shot += 60.0 / afr;
                } else {
                    next_shot += 60.0 / rate;
                }
                if heat_active {
                    rc.heat.advance(t + recoildelay);
                    rc.heat.v += heat_kick;
                }
                now += SHOT_PROC_TIME;
            }
            frame += 1;
        }
        (fire_times, rates)
    };

    let sample_times = fire_times.iter().map(|ft| if firedelay > 0.0 { frame_at_or_after(ft + firedelay, fps) } else { *ft }).collect();
    let impulse_times = fire_times.iter().map(|ft| if recoildelay > 0.0 { frame_at_or_after(ft + recoildelay, fps) } else { *ft }).collect();
    let label = firemode_label(&fm);
    ShotPlan { fire_times, sample_times, impulse_times, firerates: rates, firemode: fm, label }
}

#[allow(clippy::too_many_arguments)]
fn plan_trigger_holds(
    stats: &Map<String, Value>,
    fm: &Fm,
    holds: &[(f64, f64)],
    n_shots: i64,
    fps: f64,
    rc: &mut RateCtx,
    recoildelay: f64,
    aimedfirerate: Option<f64>,
    firecap: Option<f64>,
    autoburst: f64,
    heat_kick: f64,
) -> (Vec<f64>, Vec<f64>) {
    // events: (frame, kind 0 press / 1 release, hold index)
    let mut events: Vec<(f64, i32, usize)> = vec![];
    for (i, (a, b)) in holds.iter().enumerate() {
        events.push((frame_of(*a, fps), 0, i));
        if *b != f64::INFINITY {
            events.push((frame_of(*b, fps).max(frame_of(*a, fps)), 1, i));
        }
    }
    events.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let burstlock = jtrue(stats, "burstlock");
    let burstcam = jtrue(stats, "burstcam");
    let loose = jtrue(stats, "loosefiring");
    let forcecap = jtrue(stats, "forcecap");
    let v102 = if fm.eq_str("BINARY") { Fm::Num(1.0) } else { fm.clone() };
    let fm_auto = fm.is_auto();
    let (mut fire_times, mut rates) = (vec![], vec![]);
    let (mut next_shot, mut burst, mut auto, mut nshots, mut disable_until) = (-1.0f64, 0i64, false, 0i64, f64::NEG_INFINITY);
    let mut ei = 0usize;
    let mut frame = events.first().map(|e| e.0).unwrap_or(0.0);
    let mut n_fired = 0i64;
    let mut guard = 0;
    let heat_active = rc.heat_active;
    while n_fired < n_shots && guard < 200_000 {
        guard += 1;
        let t = frame / fps;
        while ei < events.len() && events[ei].0 <= frame {
            let kind = events[ei].1;
            ei += 1;
            if kind == 0 {
                if t < disable_until {
                    continue;
                }
                if v102.is_auto() {
                    auto = true;
                } else if v102.eq_str("SWITCH") {
                    burst = 999;
                } else if v102.eq_str("DOUBLE") || v102.eq_str("SINGLE") {
                    burst = 1;
                } else if burst == 0 && next_shot < t {
                    burst = match &v102 {
                        Fm::Num(x) => x.trunc() as i64,
                        Fm::Bool(b) => *b as i64,
                        Fm::Str(_) => 1,
                    };
                }
                if burstcam {
                    auto = true;
                }
                if next_shot < t {
                    next_shot = t;
                }
                if forcecap && !auto && let Some(fc) = firecap {
                    let n = match &v102 {
                        Fm::Num(x) => *x,
                        _ => 1.0,
                    };
                    disable_until = t + 60.0 / fc * n;
                }
            } else if !loose {
                if autoburst != 0.0 && auto && nshots > 0 && fm_auto && let Some(fc) = firecap {
                    next_shot = t + 60.0 / fc;
                }
                nshots = 0;
                auto = false;
                if !burstlock && !burstcam && !fm.eq_str("SWITCH") {
                    burst = 0;
                }
                if fm.eq_str("BINARY") {
                    if next_shot < t {
                        next_shot = t;
                    }
                    burst = 1;
                }
            }
        }
        let mut now = t;
        let can_fire = |now: f64, next_shot: f64, auto: bool, burst: i64| -> bool {
            if now < next_shot - 1e-9 {
                return false;
            }
            if burstcam && !fm_auto {
                return auto && burst > 0;
            }
            auto || burst > 0
        };
        while n_fired < n_shots && can_fire(now, next_shot, auto, burst) {
            fire_times.push(t);
            n_fired += 1;
            nshots += 1;
            if burst > 0 {
                burst -= 1;
            }
            if heat_active {
                rc.heat.advance(t + recoildelay);
            }
            let rate = rc.current_rate(t, nshots);
            rates.push(rate);
            if burst <= 0 && firecap.is_some() && !fm_auto && !fm.eq_num(1.0) {
                next_shot = now + 60.0 / firecap.unwrap();
            } else if let Some(afr) = aimedfirerate {
                next_shot += 60.0 / afr;
            } else {
                next_shot += 60.0 / rate;
            }
            if heat_active {
                rc.heat.advance(t + recoildelay);
                rc.heat.v += heat_kick;
            }
            now += SHOT_PROC_TIME;
        }
        let mut cands = vec![];
        if ei < events.len() {
            cands.push(events[ei].0);
        }
        let could_fire = if burstcam && !fm_auto { auto && burst > 0 } else { auto || burst > 0 };
        if could_fire {
            cands.push((frame + 1.0).max(frame_of(next_shot, fps)));
        }
        if cands.is_empty() {
            break;
        }
        let m = cands.iter().cloned().fold(f64::INFINITY, f64::min);
        frame = (frame + 1.0).max(m);
    }
    (fire_times, rates)
}
