//! Scores one setup for the best-setup search: recoilsim/optimizer.py's evaluate() and _summary().

use serde_json::{Map, Value, json};

use crate::analysis::{
    ONESHOT_CHANCE, Profile, STK_STEP, aim_error, apply_compensation, band_text, best_stk, grid_coverage,
    OneShotMemo, handling_score, mean_path, one_shot_averages, one_shot_mode, one_shot_profile_memo, oneshot_target, pattern_parts,
    score_runs, stk_profile, summarize,
};
use crate::gamedata::{Atts, Config, GameData};
use crate::np;
use crate::plan::SimSettings;
use crate::rng::Generator;
use crate::simulate::{SimResult, simulate};
use crate::value::{jf, jget_or, jnum, jtruthy};

pub const STK_METRICS: [&str; 3] = ["stk_torso", "stk_head", "stk_limb"];

pub fn is_stk(metric: &str) -> bool {
    STK_METRICS.contains(&metric) || metric == "stk_auto"
}

/// One evaluation (optimizer.evaluate's return tuple).
#[derive(Debug, Clone)]
pub struct Eval {
    pub score: f64,
    pub stderr: f64,
    pub third: f64,
    pub summary: Option<Value>,
    /// per-run scores (other goals), with want_summary
    pub per_run: Option<Vec<f64>>,
    /// per-run kills on the distance grid (First STK goals), with want_summary
    pub k: Option<(usize, usize, Vec<bool>)>,
    /// climb, spread, handling, aim, mag_damage, os_reach, os_cov, oneshot_avg, recoil_first, batches
    pub parts: Map<String, Value>,
}

fn sget<'a>(s: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    s.get(k).filter(|v| !v.is_null())
}

fn s_num(s: &Map<String, Value>, k: &str, d: f64) -> f64 {
    sget(s, k).and_then(|v| match v {
        Value::String(t) => t.parse().ok(),
        v => jnum(v),
    })
    .unwrap_or(d)
}

fn s_bool(s: &Map<String, Value>, k: &str, d: bool) -> bool {
    sget(s, k).map(jtruthy).unwrap_or(d)
}

/// A seed as numpy reads it: a whole number of any size (words, least significant first).
pub fn seed_words(v: &Value) -> Option<Vec<u32>> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Some(crate::rng::words_from_decimal(&u.to_string()).unwrap())
            } else {
                n.as_f64().filter(|x| *x >= 0.0 && x.fract() == 0.0).map(|x| crate::rng::words_from_decimal(&format!("{x:.0}")).unwrap())
            }
        }
        Value::String(s) if !s.is_empty() => crate::rng::words_from_decimal(s),
        _ => None,
    }
}

/// The search's SimSettings from a request's settings (drop held over unless "drop").
pub fn search_settings(settings: &Map<String, Value>, shots: Option<i64>, runs: usize, seed: Option<Vec<u32>>, keep_rays: bool) -> SimSettings {
    SimSettings {
        distance: s_num(settings, "distance", 50.0),
        aiming: s_bool(settings, "aiming", true),
        stance: sget(settings, "stance").and_then(Value::as_str).unwrap_or("stand").to_string(),
        firemode_index: s_num(settings, "firemode_index", 0.0) as i64,
        firemode_label: sget(settings, "firemode_label").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
        shots,
        fps: s_num(settings, "fps", 60.0),
        trigger_rpm: sget(settings, "trigger_rpm").filter(|v| jtruthy(v)).and_then(jnum),
        aim_point: sget(settings, "aim_point").and_then(Value::as_str).unwrap_or("torso").to_string(),
        aim_offset: sget(settings, "aim_offset").and_then(jnum),
        gravity: s_bool(settings, "drop", false),
        runs,
        seed,
        keep_rays,
        controller: s_bool(settings, "controller", false),
        ..SimSettings::default()
    }
}

fn magsize(c: &Config) -> i64 {
    jget_or(&c.stats, "magsize", 0.0).ceil() as i64
}

/// The finder's numbers for a setup (optimizer._summary).
fn summary(gd_res: &SimResult, cfg: &Config, st: &SimSettings, health: f64, comp: f64, shots_forced: bool) -> Value {
    const KEYS: [&str; 13] = [
        "aim_error", "hit_rate", "head_rate", "torso_rate", "limb_rate", "avg_mag_damage", "kill_rate", "ttk_mean",
        "ttk_median", "stk_mean", "random_radius", "final_climb", "effective_rpm",
    ];
    const PER_MAG: [&str; 6] = ["avg_mag_damage", "kill_rate", "ttk_mean", "ttk_median", "stk_mean", "effective_rpm"];
    let s = summarize(gd_res, st, health);
    let mut out = Map::new();
    for k in KEYS {
        out.insert(k.into(), s[k].clone());
    }
    if shots_forced {
        let mut st2 = st.clone();
        st2.shots = None;
        st2.keep_rays = false;
        let mut res2 = simulate(cfg, &st2);
        if comp > 0.0 {
            let (path, _, _) = mean_path(cfg, &st2, false);
            apply_compensation(&mut res2, &path, comp);
        }
        let s2 = summarize(&res2, &st2, health);
        for k in PER_MAG {
            out.insert(k.into(), s2[k].clone());
        }
    }
    out.insert("mag_rounds".into(), json!(magsize(cfg)));
    Value::Object(out)
}

/// numpy's array_split of `n` runs into `b` slices.
fn array_split(n: usize, b: usize) -> Vec<std::ops::Range<usize>> {
    let (q, r) = (n / b, n % b);
    let mut out = vec![];
    let mut start = 0;
    for i in 0..b {
        let len = q + usize::from(i < r);
        out.push(start..start + len);
        start += len;
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate(
    gd: &mut GameData,
    weapon: &str,
    attachments: &Atts,
    settings: &Map<String, Value>,
    metric: &str,
    runs: usize,
    seed: Option<Vec<u32>>,
    want_summary: bool,
) -> Result<Eval, String> {
    let health = s_num(settings, "health", 100.0);
    let comp = s_num(settings, "compensation", 0.0) / 100.0;
    let cfg = gd.compile(weapon, attachments).ok_or_else(|| format!("KeyError: '{weapon}'"))?;
    let base = gd.base(weapon).ok_or_else(|| format!("KeyError: '{weapon}'"))?;
    let given = sget(settings, "shots").filter(|v| jtruthy(v)).and_then(jnum).map(|x| x as i64);
    let mut shots = given;
    if shots.is_none() && metric != "damage" && metric != "dps" {
        shots = Some(magsize(&base)).filter(|x| *x != 0);
    }
    let shots_forced = shots.is_some() && given.is_none() && shots != Some(magsize(&cfg));
    let st = search_settings(settings, shots, runs, seed, is_stk(metric));
    let mut res = simulate(&cfg, &st);
    let oneshot = is_stk(metric);
    let (climb, spread) = pattern_parts(&res, 0..res.runs);
    let mut parts = Map::new();
    parts.insert("climb".into(), jf(climb));
    parts.insert("spread".into(), jf(spread));
    parts.insert("handling".into(), json!(handling_score(&cfg.stats, &base.stats)));
    let batches = if want_summary {
        let b: Vec<Value> = array_split(res.runs, 20)
            .into_iter()
            .filter(|r| !r.is_empty())
            .map(|r| { let (c, s) = pattern_parts(&res, r); json!([jf(c), jf(s)]) })
            .collect();
        Some(Value::Array(b))
    } else {
        None
    };
    if comp > 0.0 {
        let (path, _, _) = mean_path(&cfg, &st, false);
        apply_compensation(&mut res, &path, comp);
    }
    let aim = aim_error(&res);
    parts.insert("aim".into(), jf(np::mean(&aim)));
    let per = res.shots * res.pellets;
    let mag: Vec<f64> = (0..res.runs).map(|r| np::sum(&res.damage[r * per..(r + 1) * per])).collect();
    parts.insert("mag_damage".into(), jf(np::mean(&mag)));

    if oneshot {
        let chance = sget(settings, "oneshot_chance").filter(|v| jtruthy(v)).and_then(jnum).unwrap_or(ONESHOT_CHANCE * 100.0) / 100.0;
        let mode = one_shot_mode(&base.stats, &cfg.weapon_class);
        // the damage at each distance, worked out once for every profile of this simulation
        let memo = std::cell::RefCell::new(OneShotMemo::new());
        let stk_for = |part: &str| -> Result<(f64, i64, Profile), String> {
            let mut k0 = best_stk(&cfg.stats, health, part).filter(|k| *k != 0).unwrap_or(99);
            let tcy = oneshot_target(part);
            let prof;
            if jget_or(&cfg.stats, "pelletcount", 1.0).trunc() > 1.0 && k0 < 99 {
                let k_lo = ["head", "torso", "limb"].iter().map(|p| best_stk(&cfg.stats, health, p).filter(|k| *k != 0).unwrap_or(99)).min().unwrap();
                let mut found = None;
                for k in k_lo..k0 + 4 {
                    let p = one_shot_profile_memo(&res, &cfg, health, tcy, chance, want_summary, None, k as usize, &mut memo.borrow_mut())?;
                    if !p.bands.is_empty() {
                        k0 = k;
                        found = Some(p);
                        break;
                    }
                }
                prof = match found {
                    Some(p) => p,
                    None => stk_profile(&cfg, health, part, k0),
                };
            } else if k0 == 1 {
                prof = one_shot_profile_memo(&res, &cfg, health, tcy, chance, want_summary, None, 1, &mut memo.borrow_mut())?;
            } else {
                prof = stk_profile(&cfg, health, part, k0);
            }
            Ok((prof.get(mode) - STK_STEP * k0 as f64, k0, prof))
        };
        let (part, (score, k0, prof)) = if metric == "stk_auto" {
            let mut best: Option<(&str, (f64, i64, Profile))> = None;
            for p in ["torso", "limb"] {
                let r = stk_for(p)?;
                if best.as_ref().is_none_or(|b| r.0 > b.1.0 + 1e-9) {
                    best = Some((p, r));
                }
            }
            best.unwrap()
        } else {
            let p = metric.split_once('_').map(|x| x.1).unwrap_or("torso");
            let p: &str = match p {
                "head" => "head",
                "limb" => "limb",
                _ => "torso",
            };
            (p, stk_for(p)?)
        };
        parts.insert("os_reach".into(), jf(prof.reach));
        parts.insert("os_cov".into(), jf(prof.coverage));
        parts.insert("oneshot_avg".into(), jf(prof.avg));
        parts.insert("recoil_first".into(), json!(k0 > 1));
        let mut boots = vec![score];
        if want_summary && let Some(kk) = &prof.k {
            let mut brng = Generator::new(99);
            let n = kk.0;
            boots = (0..40)
                .map(|_| {
                    let idx: Vec<usize> = (0..n).map(|_| brng.integers(0, n as i64) as usize).collect();
                    grid_coverage(kk, chance, Some(&idx), prof.step, mode)
                })
                .collect();
        }
        let mut summ = None;
        if want_summary {
            let mut s = summary(&res, &cfg, &st, health, comp, shots_forced);
            let m = s.as_object_mut().unwrap();
            m.insert("oneshot_chance".into(), json!(chance));
            m.insert("oneshot_mode".into(), json!(mode));
            m.insert("first_stk".into(), json!(k0));
            m.insert("oneshot_part".into(), json!(part));
            m.insert("oneshot_band".into(), json!(if k0 < 99 { format!("{k0}-shot: {}", band_text(&prof.bands)) } else { "–".into() }));
            m.insert("oneshot_avg".into(), one_shot_averages(&res, &cfg, health, if k0 == 1 { Some((part, &prof)) } else { None }, &mut memo.borrow_mut()));
            parts.insert("batches".into(), batches.clone().unwrap_or(Value::Null));
            summ = Some(s);
        }
        return Ok(Eval {
            score,
            stderr: np::std(&boots),
            third: -np::mean(&aim),
            summary: summ,
            per_run: None,
            k: if want_summary { prof.k.clone() } else { None },
            parts,
        });
    }
    let (scores, ks) = score_runs(&res, health, metric)?;
    let mut summ = None;
    if want_summary {
        summ = Some(summary(&res, &cfg, &st, health, comp, shots_forced));
        parts.insert("batches".into(), batches.unwrap_or(Value::Null));
    }
    Ok(Eval {
        score: np::mean(&scores),
        stderr: np::std(&scores) / (scores.len() as f64).sqrt().max(1.0),
        third: np::mean(&ks.mag_damage),
        summary: summ,
        per_run: if want_summary { Some(scores) } else { None },
        k: None,
        parts,
    })
}

impl Eval {
    /// As JSON for the page's Python search (arrays plain, the K matrix as 0/1 rows).
    pub fn to_json(&self) -> Value {
        let k = self.k.as_ref().map(|(n, g, m)| json!({"n": n, "g": g, "bits": m.iter().map(|b| *b as u8).collect::<Vec<u8>>()}));
        json!({
            "score": jf(self.score), "stderr": jf(self.stderr), "third": jf(self.third), "summary": self.summary,
            "per_run": self.per_run.as_ref().map(|v| v.iter().map(|x| jf(*x)).collect::<Vec<_>>()), "K": k, "parts": self.parts,
        })
    }
}
