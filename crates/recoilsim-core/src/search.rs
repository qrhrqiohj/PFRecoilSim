//! The best-setup search (optimizer.OptimizeJob), step for step as the Python engine does it, so
//! it finds the same setups in the same order.
//!
//! Scoring the candidates is left to an [`Evaluator`]: natively it scores them right here, in the
//! browser it hands each batch to the page's workers and waits for them (an async function, so the
//! search can wait without blocking the worker it runs in).
//!
//! Python's details that decide the results, kept as they are:
//! - setups are dicts: insertion-ordered, equal when their attachments are (`Setup`);
//! - the cache of scored setups keeps the order they were first scored in, and sorts are stable,
//!   so ties keep that order;
//! - rank keys are tuples of `round(x / resolution)` (Python's round: half to even), compared
//!   element by element, a shorter tuple first when one is the start of the other.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use serde_json::{Map, Value, json};

use crate::analysis::{ONESHOT_CHANCE, grid_coverage};
use crate::api::Engine;
use crate::gamedata::{Atts, SLOTS};
use crate::np;
use crate::pyround::round;
use crate::rng::Generator;
use crate::value::jtruthy;

pub const RELEVANT_KEYS: [&str; 42] = [
    "recoil", "firerate", "firemodes", "magsize", "damageGraph", "multhead", "multtorso",
    "multlimb", "bulletspeed", "bulletaccel", "spread", "centerspread", "pelletcount", "choke", "xbias", "ybias",
    "hipfirespread", "hipfirespreadrecover", "hipfirestability", "crosssize", "crossexpansion",
    "crossspeed", "crossdamper", "recoildelay", "firedelay", "aimedfirerate", "variablefirerate",
    "burstfirerate", "firecap", "autoburst", "heatfireratekick", "heatfireratespeed",
    "heatfireratedamping", "heatfireratecap", "heatfireratemin", "heatfirerateignorelist",
    "firemodestability", "forcecap", "onfireanim", "requirechamber", "chambered", "altreloadlong",
];
// (optimizer.RELEVANT_KEYS ends with "doubleactiondelay": kept apart so the array length stays obvious)
const RELEVANT_LAST: &str = "doubleactiondelay";
pub const HANDLING_KEYS: [&str; 10] = [
    "aimspeed", "unaimspeed", "walkspeed", "aimwalkspeedmult", "sprintspeed", "unsprintspeed",
    "equipspeed", "unequipspeed", "magnifyspeed", "unmagnifyspeed",
];

const STUD_RES: f64 = 1e-4;
const OSAVG_RES: f64 = 0.01;
const EXHAUSTIVE_MAX: i64 = 3000;
const RUNS_SEARCH: i64 = 200;
const RUNS_FINAL: i64 = 3000;
const KEEP_PER_SLOT: i64 = 6;
const REFINE_STARTS: i64 = 5;
const EXPAND_TOP: i64 = 10;
const TOP_N: i64 = 10;

/// (label, lower is better) of a goal (analysis.METRICS / optimizer.STK_AUTO).
pub fn metric_info(metric: &str) -> Option<(&'static str, bool)> {
    Some(match metric {
        "accuracy" => ("Closest to aim point (avg distance)", true),
        "ttk" => ("Time to kill", true),
        "damage" => ("Damage per mag", false),
        "dps" => ("Damage per second", false),
        "headshots" => ("Headshot rate", false),
        "hits" => ("Hit rate (any body part)", false),
        "stk_torso" => ("First STK range (torso)", false),
        "stk_head" => ("First STK range (head)", false),
        "stk_limb" => ("First STK range (limb)", false),
        "stk_auto" => ("First STK range (auto: limb or torso)", false),
        _ => return None,
    })
}

fn resolution(metric: &str) -> f64 {
    match metric {
        "accuracy" => 1e-4,
        "ttk" | "hits" | "headshots" => 1e-5,
        "damage" | "dps" => 1e-2,
        "stk_torso" | "stk_head" | "stk_limb" | "stk_auto" => 0.1,
        _ => 1e-4,
    }
}

/// name -> (parts key, +1 lower is better / -1 higher is better, smallest difference that counts)
fn tiebreak_def(name: &str) -> Option<(&'static str, f64, f64)> {
    Some(match name {
        "recoil" => ("aim", 1.0, STUD_RES),
        "handling" => ("handling", -1.0, 1e-3),
        "damage" => ("mag_damage", -1.0, 1e-2),
        "climb" => ("climb", 1.0, STUD_RES),
        "spread" => ("spread", 1.0, STUD_RES),
        _ => return None,
    })
}

fn is_stk(metric: &str) -> bool {
    matches!(metric, "stk_torso" | "stk_head" | "stk_limb" | "stk_auto")
}

fn default_tiebreak(metric: &str, recoil_first: bool) -> Vec<String> {
    let v: &[&str] = if is_stk(metric) {
        if recoil_first { &["recoil", "handling"] } else { &["handling", "recoil"] }
    } else {
        &["damage"]
    };
    v.iter().map(|s| s.to_string()).collect()
}

fn snap(v: f64, res: f64) -> f64 {
    if v.abs() < res / 2.0 { 0.0 } else { v }
}

/// Python's int(round(x)), as a float; nan / inf fail as they do there.
fn pyint(x: f64) -> Result<f64, String> {
    if x.is_nan() {
        return Err("ValueError: cannot convert float NaN to integer".into());
    }
    if x.is_infinite() {
        return Err("OverflowError: cannot convert float infinity to integer".into());
    }
    Ok(x.round_ties_even() + 0.0)
}

/// Python tuple order.
fn cmp_key(a: &[f64], b: &[f64]) -> std::cmp::Ordering {
    for (x, y) in a.iter().zip(b) {
        match x.partial_cmp(y) {
            Some(std::cmp::Ordering::Equal) | None => continue,
            Some(o) => return o,
        }
    }
    a.len().cmp(&b.len())
}

fn lt(a: &[f64], b: &[f64]) -> bool {
    cmp_key(a, b) == std::cmp::Ordering::Less
}

/// sorted(items, key=f): keys worked out once, stable.
fn sorted_by<T: Clone>(items: &[T], mut f: impl FnMut(&T) -> Result<Vec<f64>, String>) -> Result<Vec<T>, String> {
    let mut keyed = Vec::with_capacity(items.len());
    for it in items {
        keyed.push((f(it)?, it.clone()));
    }
    keyed.sort_by(|a, b| cmp_key(&a.0, &b.0));
    Ok(keyed.into_iter().map(|x| x.1).collect())
}

/// itertools.product: the last list turns fastest.
fn product<'g>(lists: Vec<&'g Vec<Group>>) -> Vec<Vec<&'g Group>> {
    let mut out: Vec<Vec<&Group>> = vec![vec![]];
    for l in lists {
        let mut next = Vec::with_capacity(out.len() * l.len());
        for prefix in &out {
            for g in l {
                let mut p = prefix.clone();
                p.push(g);
                next.push(p);
            }
        }
        out = next;
    }
    out
}

fn commas(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------------------- setups

/// A setup as the Python search holds it: {slot: attachment} in insertion order.
#[derive(Clone, Debug, Default)]
pub struct Setup(pub Vec<(String, String)>);

/// OptimizeJob._key: the attachments, sorted by slot.
pub type Key = Vec<(String, String)>;

impl Setup {
    pub fn get(&self, slot: &str) -> Option<&str> {
        self.0.iter().find(|e| e.0 == slot).map(|e| e.1.as_str())
    }
    pub fn has(&self, slot: &str) -> bool {
        self.0.iter().any(|e| e.0 == slot)
    }
    pub fn set(&mut self, slot: &str, att: &str) {
        match self.0.iter_mut().find(|e| e.0 == slot) {
            Some(e) => e.1 = att.to_string(),
            None => self.0.push((slot.to_string(), att.to_string())),
        }
    }
    pub fn pop(&mut self, slot: &str) {
        self.0.retain(|e| e.0 != slot);
    }
    pub fn key(&self) -> Key {
        let mut k: Key = self.0.iter().filter(|e| !e.1.is_empty()).cloned().collect();
        k.sort();
        k
    }
    pub fn from_key(k: &Key) -> Setup {
        Setup(k.clone())
    }
    fn same(&self, o: &Setup) -> bool {
        self.key() == o.key()
    }
    fn items(&self) -> HashSet<(String, String)> {
        self.0.iter().cloned().collect()
    }
    pub fn to_json(&self) -> Value {
        Value::Object(self.0.iter().map(|(s, a)| (s.clone(), Value::from(a.clone()))).collect())
    }
    fn atts(&self) -> Atts {
        self.key()
    }
}

fn contains(list: &[Setup], a: &Setup) -> bool {
    list.iter().any(|b| b.same(a))
}

fn distinct(setups: Vec<Setup>) -> Vec<Setup> {
    let mut seen = HashSet::new();
    setups.into_iter().filter(|a| seen.insert(a.key())).collect()
}

fn need(combos: &[Setup]) -> Result<(), String> {
    if combos.is_empty() {
        return Err("ValueError: every setup with these locks and exclusions uses attachments the game doesn't allow together \
                    (turn off Skip restricted, or change the locks)"
            .into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------- groups

#[derive(Clone, Debug)]
pub struct Group {
    pub rep: Option<String>,
    pub members: Vec<Option<String>>,
    pub no_effect: bool,
}

/// optimizer._str_keys + json.dumps(sort_keys=True): floats to 10 decimals, keys sorted.
fn canon(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(k.as_str()).to_string());
                out.push(':');
                canon(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canon(x, out);
            }
            out.push(']');
        }
        Value::Number(n) => match n.as_f64() {
            Some(x) => out.push_str(&Value::from(round(x, 10)).to_string()),
            None => out.push_str(&n.to_string()),
        },
        x => out.push_str(&x.to_string()),
    }
}

/// optimizer.signature: equal for setups that shoot identically (handling too, with `handling`).
pub fn signature(stats: &Map<String, Value>, handling: bool) -> String {
    let mut keys: Vec<&str> = RELEVANT_KEYS.to_vec();
    keys.push(RELEVANT_LAST);
    if handling {
        keys.extend(HANDLING_KEYS);
    }
    keys.sort();
    keys.dedup();
    let mut m = Map::new();
    for k in keys {
        m.insert(k.to_string(), stats.get(k).cloned().unwrap_or(Value::Null));
    }
    let mut s = String::new();
    canon(&Value::Object(m), &mut s);
    s
}

/// optimizer.slot_groups_for: per slot, options grouped by identical shooting stats; the group
/// with the empty slot has rep None.
pub fn slot_groups_for(
    eng: &Rc<RefCell<Engine>>,
    weapon: &str,
    base_lock: &Setup,
    slots: &[&str],
    exclude: Option<&Map<String, Value>>,
    handling: bool,
) -> Result<HashMap<String, Vec<Group>>, String> {
    slot_groups_gd(&mut eng.borrow_mut().gd, weapon, base_lock, slots, exclude, handling)
}

/// slot_groups_for on the game data itself (the page's /api/attachment_groups).
pub fn slot_groups_gd(
    gd: &mut crate::gamedata::GameData,
    weapon: &str,
    base_lock: &Setup,
    slots: &[&str],
    exclude: Option<&Map<String, Value>>,
    handling: bool,
) -> Result<HashMap<String, Vec<Group>>, String> {
    let compile_sig = |gd: &mut crate::gamedata::GameData, s: &Setup| -> Result<String, String> {
        let cfg = gd.compile(weapon, &s.atts()).ok_or_else(|| format!("KeyError: '{weapon}'"))?;
        Ok(signature(&cfg.stats, handling))
    };
    let none_sig = compile_sig(gd, base_lock)?;
    let mut out = HashMap::new();
    for slot in slots {
        let excluded: HashSet<String> = exclude
            .and_then(|m| m.get(*slot))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut candidates: Vec<Option<String>> = vec![None];
        candidates.extend(gd.attachment_order(weapon, slot).into_iter().map(Some));
        candidates.retain(|c| !excluded.contains(c.as_deref().unwrap_or("")));
        if candidates.is_empty() {
            candidates.push(None);
        }
        let mut groups: Vec<(String, Vec<Option<String>>)> = vec![];
        for opt in candidates {
            let sig = match &opt {
                None => none_sig.clone(),
                Some(o) => {
                    let mut a = base_lock.clone();
                    a.set(slot, o);
                    compile_sig(gd, &a)?
                }
            };
            match groups.iter_mut().find(|g| g.0 == sig) {
                Some(g) => g.1.push(opt),
                None => groups.push((sig, vec![opt])),
            }
        }
        let lst = groups
            .into_iter()
            .map(|(sig, members)| {
                let rep = if members.contains(&None) || sig == none_sig { None } else { members[0].clone() };
                Group { rep, members, no_effect: sig == none_sig }
            })
            .collect();
        out.insert(slot.to_string(), lst);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------- restrictions

/// optimizer._Allowed (or _Anything when off): setups the game allows.
struct Allowed {
    on: bool,
    pairs: Vec<HashSet<String>>,
    names: HashSet<String>,
    locked: HashSet<String>,
    group: HashMap<String, HashMap<String, Group>>,
}

impl Allowed {
    fn anything() -> Allowed {
        Allowed { on: false, pairs: vec![], names: HashSet::new(), locked: HashSet::new(), group: HashMap::new() }
    }

    fn new(pairs: Vec<[String; 2]>, groups: &HashMap<String, Vec<Group>>, locked: &[(String, String)]) -> Allowed {
        let held: HashSet<&str> = locked.iter().filter(|x| !x.1.is_empty()).map(|x| x.1.as_str()).collect();
        let pairs: Vec<HashSet<String>> = pairs
            .into_iter()
            .map(|p| p.into_iter().collect::<HashSet<String>>())
            .filter(|p| !p.iter().all(|n| held.contains(n.as_str())))
            .collect();
        let names = pairs.iter().flatten().cloned().collect();
        let mut group = HashMap::new();
        for (s, gs) in groups {
            let mut m = HashMap::new();
            for g in gs {
                for x in g.members.iter().flatten() {
                    m.insert(x.clone(), g.clone());
                }
            }
            group.insert(s.clone(), m);
        }
        Allowed { on: true, pairs, names, locked: locked.iter().map(|x| x.0.clone()).collect(), group }
    }

    fn ok(&self, a: &Setup) -> bool {
        if !self.on {
            return true;
        }
        let have: HashSet<&str> = a.0.iter().filter(|x| !x.1.is_empty()).map(|x| x.1.as_str()).collect();
        !self.pairs.iter().any(|p| p.iter().all(|n| have.contains(n.as_str())))
    }

    fn fix(&self, a: &Setup) -> Option<Setup> {
        if !self.on || self.pairs.is_empty() {
            return Some(a.clone());
        }
        let mut options: Vec<(String, Vec<String>)> = vec![];
        for (s, n) in &a.0 {
            let g = if self.locked.contains(s) { None } else { self.group.get(s).and_then(|m| m.get(n)) };
            let o = match g {
                Some(g) if g.rep.is_some() => {
                    let rep = g.rep.clone().unwrap();
                    let mut v = vec![rep.clone()];
                    v.extend(g.members.iter().flatten().filter(|m| **m != rep).cloned());
                    v
                }
                _ => vec![n.clone()],
            };
            options.push((s.clone(), o));
        }
        let first = Setup(options.iter().map(|(s, o)| (s.clone(), o[0].clone())).collect());
        if self.ok(&first) {
            return Some(first);
        }
        let few: Vec<(String, Vec<String>)> = options
            .iter()
            .map(|(s, o)| {
                if o.len() == 1 {
                    return (s.clone(), o.clone());
                }
                let keep = o
                    .iter()
                    .enumerate()
                    .filter(|(i, m)| self.names.contains(*m) || !o[..*i].iter().any(|x| !self.names.contains(x)))
                    .map(|(_, m)| m.clone())
                    .collect();
                (s.clone(), keep)
            })
            .collect();
        // itertools.product: the last slot turns fastest
        let mut idx = vec![0usize; few.len()];
        if few.iter().any(|(_, o)| o.is_empty()) {
            return None;
        }
        loop {
            let c = Setup(few.iter().zip(&idx).map(|((s, o), i)| (s.clone(), o[*i].clone())).collect());
            if self.ok(&c) {
                return Some(c);
            }
            let mut d = few.len();
            loop {
                if d == 0 {
                    return None;
                }
                d -= 1;
                idx[d] += 1;
                if idx[d] < few[d].1.len() {
                    break;
                }
                idx[d] = 0;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------- scoring

/// One scored setup (what optimizer.evaluate returns).
#[derive(Clone, Debug)]
pub struct EvalOut {
    pub score: f64,
    pub stderr: f64,
    pub third: f64,
    pub summary: Value,
    pub fifth: Fifth,
    pub parts: Map<String, Value>,
}

#[derive(Clone, Debug)]
pub enum Fifth {
    None,
    PerRun(Vec<f64>),
    K(usize, usize, Vec<bool>),
}

/// A number from the engine's JSON ("nan" / "inf" / "-inf" as strings; null = nan).
pub fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => match s.as_str() {
            "nan" => Some(f64::NAN),
            "inf" => Some(f64::INFINITY),
            "-inf" => Some(f64::NEG_INFINITY),
            _ => s.parse().ok(),
        },
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::Null => Some(f64::NAN),
        _ => None,
    }
}

fn pget(parts: Option<&Map<String, Value>>, k: &str, default: f64) -> f64 {
    match parts.and_then(|p| p.get(k)) {
        None => default,
        v => num(v).unwrap_or(default),
    }
}

impl EvalOut {
    /// The engine's eval answer (Engine::eval_task: JSON, kill matrix bytes).
    pub fn from_json(j: &Value, k: Option<&[u8]>) -> Result<EvalOut, String> {
        let f = |key: &str| num(j.get(key)).ok_or_else(|| format!("evaluation without {key}"));
        let fifth = match (j.get("K").and_then(Value::as_object), k) {
            (Some(kk), Some(bytes)) => {
                let n = kk.get("n").and_then(Value::as_u64).unwrap_or(0) as usize;
                let g = kk.get("g").and_then(Value::as_u64).unwrap_or(0) as usize;
                if bytes.len() != n * g {
                    return Err(format!("kill matrix: {} bytes for {n}x{g}", bytes.len()));
                }
                Fifth::K(n, g, bytes.iter().map(|b| *b != 0).collect())
            }
            _ => match j.get("per_run").and_then(Value::as_array) {
                Some(a) => Fifth::PerRun(a.iter().map(|x| num(Some(x)).unwrap_or(f64::NAN)).collect()),
                None => Fifth::None,
            },
        };
        Ok(EvalOut {
            score: f("score")?,
            stderr: f("stderr")?,
            third: f("third")?,
            summary: j.get("summary").cloned().unwrap_or(Value::Null),
            fifth,
            parts: j.get("parts").and_then(Value::as_object).cloned().unwrap_or_default(),
        })
    }

    fn batches(&self, j: usize) -> Vec<f64> {
        self.parts
            .get("batches")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().map(|r| num(r.get(j)).unwrap_or(f64::NAN)).collect())
            .unwrap_or_default()
    }
}

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Scores a batch of setups: `args` are optimizer._eval_task's argument lists. Calls
/// `status.item_done()` as each one finishes.
pub trait Evaluator {
    fn eval<'a>(&'a self, args: Vec<Value>, status: Rc<RefCell<Status>>) -> BoxFut<'a, Result<Vec<EvalOut>, String>>;
}

/// Scores right here, one after the other (native runs and tests).
pub struct LocalEvaluator(pub Rc<RefCell<Engine>>);

impl Evaluator for LocalEvaluator {
    fn eval<'a>(&'a self, args: Vec<Value>, status: Rc<RefCell<Status>>) -> BoxFut<'a, Result<Vec<EvalOut>, String>> {
        let r = (|| {
            let mut out = vec![];
            for a in &args {
                let (j, k) = self.0.borrow_mut().eval_task(a).map_err(|e| e.msg)?;
                out.push(EvalOut::from_json(&j, k.as_deref())?);
                status.borrow_mut().item_done();
            }
            Ok(out)
        })();
        Box::pin(std::future::ready(r))
    }
}

/// Runs a future that never waits (a LocalEvaluator's search) to its end.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

// ---------------------------------------------------------------------------------------- status

/// What the page shows while a search runs (OptimizeJob.status, less id / elapsed).
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub progress: f64,
    pub stage: String,
    pub evaluated: usize,
    pub step_done: usize,
    pub step_total: usize,
    batch: (f64, f64, usize, usize),
}

impl Status {
    pub fn item_done(&mut self) {
        self.evaluated += 1;
        self.step_done += 1;
        self.batch.3 += 1;
        let (p0, p1, n, d) = self.batch;
        self.progress = p0 + (p1 - p0) * d as f64 / n.max(1) as f64;
    }

    pub fn to_json(&self) -> Value {
        json!({"progress": round(self.progress, 4), "stage": self.stage, "evaluated": self.evaluated,
               "step_done": self.step_done, "step_total": self.step_total})
    }
}

// ---------------------------------------------------------------------------------------- the search

#[derive(Clone, Copy)]
enum KeyFn<'a> {
    Combined,
    Crit(&'a str),
}

struct Search<'e> {
    ev: &'e dyn Evaluator,
    status: Rc<RefCell<Status>>,
    req: Map<String, Value>,
    weapon: String,
    metric: String,
    settings: Value,
    tiebreak: Option<Vec<String>>,
    lower_better: bool,
    res: f64,
    oneshot: bool,
    secondary: HashMap<Key, f64>,
    osavg: HashMap<Key, f64>,
    osreach: HashMap<Key, f64>,
    oscov: HashMap<Key, f64>,
    recfirst: HashMap<Key, bool>,
    parts: HashMap<Key, Map<String, Value>>,
    // run_batch's cache: scores in the order setups were first scored
    cache_order: Vec<Key>,
    cache: HashMap<Key, f64>,
    parts_of: HashMap<Key, Map<String, Value>>,
    seed: i64,
    runs_search: i64,
}

fn req_int(req: &Map<String, Value>, k: &str, default: i64) -> Result<i64, String> {
    match req.get(k) {
        None => Ok(default),
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|x| x.trunc() as i64)).ok_or_else(|| format!("{k}: not a number")),
        Some(Value::String(s)) => s.trim().parse().map_err(|_| format!("ValueError: invalid literal for int(): '{s}'")),
        Some(Value::Bool(b)) => Ok(*b as i64),
        Some(_) => Err(format!("TypeError: {k}")),
    }
}

impl<'e> Search<'e> {
    fn set_stage(&self, s: impl Into<String>) {
        self.status.borrow_mut().stage = s.into();
    }
    fn set_progress(&self, p: f64) {
        self.status.borrow_mut().progress = p;
    }
    fn progress(&self) -> f64 {
        self.status.borrow().progress
    }

    fn order(&self, k: &Key) -> Vec<String> {
        match &self.tiebreak {
            Some(t) => t.clone(),
            None => default_tiebreak(&self.metric, self.recfirst.get(k).copied().unwrap_or(false)),
        }
    }

    fn uses_handling(&self) -> bool {
        match &self.tiebreak {
            Some(t) => t.iter().any(|x| x == "handling"),
            None => default_tiebreak(&self.metric, false).iter().any(|x| x == "handling"),
        }
    }

    fn tie_val(&self, k: &Key, name: &str) -> Result<f64, String> {
        let (key, sign, res) = tiebreak_def(name).unwrap();
        let p = self.parts.get(k);
        if name == "recoil" && !p.is_some_and(|p| p.contains_key(key)) {
            return pyint(-self.secondary.get(k).copied().unwrap_or(0.0) / res);
        }
        pyint(sign * pget(p, key, 0.0) / res)
    }

    fn rank_key(&self, score: f64, a: &Setup) -> Result<Vec<f64>, String> {
        let primary = pyint((if self.lower_better { score } else { -score }) / self.res)?;
        let k = a.key();
        let mut out = vec![primary];
        if self.oneshot {
            let g = |m: &HashMap<Key, f64>| m.get(&k).copied().unwrap_or(0.0);
            out.push(-pyint(g(&self.osreach) / self.res)? + 0.0);
            out.push(-pyint(g(&self.oscov) / self.res)? + 0.0);
            out.push(-pyint(g(&self.osavg) / OSAVG_RES)? + 0.0);
        }
        for n in self.order(&k) {
            out.push(self.tie_val(&k, &n)?);
        }
        out.push(k.len() as f64);
        Ok(out)
    }

    fn key_len(&self) -> usize {
        let n = match &self.tiebreak {
            Some(t) => t.len(),
            None => default_tiebreak(&self.metric, false).len(),
        };
        1 + if self.oneshot { 3 } else { 0 } + n
    }

    fn strip_tiers(&self) -> bool {
        self.oneshot || self.tiebreak.is_some()
    }

    fn tiers_worse(&self, c: &Setup, a: &Setup) -> Result<i32, String> {
        let (kc, ka) = (c.key(), a.key());
        if self.oneshot {
            for (d, res) in [(&self.osreach, self.res), (&self.oscov, self.res)] {
                let x = d.get(&ka).copied().unwrap_or(0.0) - d.get(&kc).copied().unwrap_or(0.0);
                if x.abs() >= res {
                    return Ok(if x > 0.0 { 1 } else { -1 });
                }
            }
            let o = self.osavg.get(&ka).copied().unwrap_or(0.0) - self.osavg.get(&kc).copied().unwrap_or(0.0);
            if o.abs() >= OSAVG_RES {
                return Ok(if o > 0.0 { 1 } else { -1 });
            }
        }
        let order = match &self.tiebreak {
            Some(t) => t.clone(),
            None => default_tiebreak(
                &self.metric,
                self.recfirst.get(&ka).copied().unwrap_or(false) && self.recfirst.get(&kc).copied().unwrap_or(false),
            ),
        };
        for n in order {
            let x = self.tie_val(&kc, &n)? - self.tie_val(&ka, &n)?;
            if x != 0.0 {
                return Ok(if x > 0.0 { 1 } else { -1 });
            }
        }
        Ok(0)
    }

    fn better(&self, a: f64, b: f64) -> bool {
        if self.lower_better { a < b } else { a > b }
    }

    fn keyf(&self, kf: KeyFn, a: &Setup) -> Result<Vec<f64>, String> {
        let k = a.key();
        let score = *self.cache.get(&k).ok_or("KeyError: setup not scored")?;
        match kf {
            KeyFn::Combined => self.rank_key(score, a),
            KeyFn::Crit(c) => {
                let v = pget(self.parts_of.get(&k), c, f64::NAN);
                let mut out = vec![pyint(v / STUD_RES)?];
                out.extend(self.rank_key(score, a)?);
                Ok(out)
            }
        }
    }

    /// optimizer._batch
    async fn batch(&mut self, setups: &[Setup], runs: i64, seed: i64, want_summary: bool, progress: (f64, f64), already: usize) -> Result<Vec<EvalOut>, String> {
        {
            let mut st = self.status.borrow_mut();
            st.step_total = setups.len() + already;
            st.step_done = already;
            st.batch = (progress.0, progress.1, setups.len(), 0);
        }
        let mut settings = self.settings.clone();
        if let Some(m) = settings.as_object_mut() {
            m.remove("recoil_overrides");
            m.remove("stat_overrides");
        }
        let args: Vec<Value> = setups
            .iter()
            .map(|a| json!([self.weapon, a.to_json(), settings, self.metric, runs, seed.to_string(), want_summary]))
            .collect();
        let out = self.ev.eval(args, self.status.clone()).await?;
        if out.len() != setups.len() {
            return Err(format!("{} results for {} setups", out.len(), setups.len()));
        }
        for (a, r) in setups.iter().zip(&out) {
            let k = a.key();
            self.secondary.insert(k.clone(), r.third);
            self.osavg.insert(k.clone(), pget(Some(&r.parts), "oneshot_avg", 0.0));
            self.osreach.insert(k.clone(), pget(Some(&r.parts), "os_reach", 0.0));
            self.oscov.insert(k.clone(), pget(Some(&r.parts), "os_cov", 0.0));
            self.recfirst.insert(k.clone(), r.parts.get("recoil_first").is_some_and(jtruthy));
            self.parts.insert(k, r.parts.clone());
        }
        Ok(out)
    }

    /// _optimize's run_batch: scores setups not scored yet, returns every setup's score.
    async fn run_batch(&mut self, setups: &[Setup], p: (f64, f64)) -> Result<Vec<f64>, String> {
        let mut todo = vec![];
        let mut seen = HashSet::new();
        for a in setups {
            let k = a.key();
            if !self.cache.contains_key(&k) && seen.insert(k) {
                todo.push(a.clone());
            }
        }
        if !todo.is_empty() {
            let n_distinct = setups.iter().map(Setup::key).collect::<HashSet<_>>().len();
            let res = self.batch(&todo, self.runs_search, self.seed + 1, false, p, n_distinct - todo.len()).await?;
            for (a, r) in todo.iter().zip(res) {
                let k = a.key();
                self.cache_order.push(k.clone());
                self.cache.insert(k.clone(), r.score);
                self.parts_of.insert(k, r.parts);
            }
        }
        Ok(setups.iter().map(|a| self.cache[&a.key()]).collect())
    }

    fn everything(&self) -> Vec<Setup> {
        self.cache_order.iter().map(Setup::from_key).collect()
    }

    /// OptimizeJob._refine: swap one slot at a time for every option while it improves keyf.
    #[allow(clippy::too_many_arguments)]
    async fn refine(&mut self, starts: Vec<Setup>, kf: KeyFn<'_>, groups: &HashMap<String, Vec<Group>>, free_slots: &[&str], prog: (f64, f64), fix: &Allowed) -> Result<(), String> {
        let n = starts.len();
        for (si, start) in starts.into_iter().enumerate() {
            let mut cur = start;
            self.run_batch(std::slice::from_ref(&cur), (prog.0, prog.0)).await?;
            for pass in 0..5 {
                let mut improved = false;
                for s in free_slots {
                    let mut cands = vec![];
                    for g in &groups[*s] {
                        let mut c = cur.clone();
                        match &g.rep {
                            Some(r) => c.set(s, r),
                            None => c.pop(s),
                        }
                        cands.push(c);
                    }
                    let cands: Vec<Setup> = cands.iter().filter_map(|c| fix.fix(c)).collect();
                    let p = prog.0 + (prog.1 - prog.0) * (si as f64 + (pass as f64 + 0.5) / 5.0) / n.max(1) as f64;
                    self.run_batch(&cands, (p, p)).await?;
                    for c in cands {
                        if lt(&self.keyf(kf, &c)?, &self.keyf(kf, &cur)?) {
                            cur = c;
                            improved = true;
                        }
                    }
                }
                if !improved {
                    break;
                }
            }
        }
        Ok(())
    }

    /// OptimizeJob._diverse_top
    fn diverse_top(&self, ordered: &[Setup], kf: KeyFn, n: usize, plen: usize) -> Result<Vec<Setup>, String> {
        let pre = |a: &Setup| -> Result<Vec<f64>, String> { Ok(self.keyf(kf, a)?.into_iter().take(plen).collect()) };
        let mut top: Vec<Setup> = vec![];
        for a in ordered {
            let items = a.items();
            let ka = pre(a)?;
            let mut skip = false;
            for k in &top {
                let ki = k.items();
                if ki.is_subset(&items) && ki != items && cmp_key(&pre(k)?, &ka) != std::cmp::Ordering::Greater {
                    skip = true;
                    break;
                }
            }
            if skip {
                continue;
            }
            let mut kept = vec![];
            for k in top {
                let ki = k.items();
                let drop = items.is_subset(&ki) && items != ki && cmp_key(&pre(&k)?, &ka) != std::cmp::Ordering::Less;
                if !drop {
                    kept.push(k);
                }
            }
            top = kept;
            top.push(a.clone());
            if top.len() >= n {
                break;
            }
        }
        for a in ordered {
            if top.len() >= n.min(6) {
                break;
            }
            if !contains(&top, a) {
                top.push(a.clone());
            }
        }
        Ok(top)
    }

    fn strip_raw(&self, a: &Setup, crit: &str) -> f64 {
        let k = a.key();
        let sign = if self.lower_better { 1.0 } else { -1.0 };
        if crit == "combined" { sign * self.cache[&k] } else { pget(self.parts_of.get(&k), crit, f64::NAN) }
    }

    /// _optimize's strip: drop attachments whose removal doesn't make the setup worse.
    async fn strip(&mut self, mut a: Setup, crit: &str, free_slots: &[&str], fix: &Allowed) -> Result<Setup, String> {
        let res = if crit == "combined" { self.res } else { STUD_RES };
        let mut changed = true;
        while changed {
            changed = false;
            for s in free_slots {
                if !a.has(s) {
                    continue;
                }
                let mut c = a.clone();
                c.pop(s);
                let c = fix.fix(&c).ok_or("AttributeError: 'NoneType' object has no attribute 'items'")?;
                let p = self.progress();
                self.run_batch(std::slice::from_ref(&c), (p, p)).await?;
                let d = self.strip_raw(&c, crit) - self.strip_raw(&a, crit);
                let worse = if d >= res {
                    true
                } else if crit == "combined" && self.strip_tiers() && d > -res {
                    self.tiers_worse(&c, &a)? > 0
                } else {
                    false
                };
                if !worse {
                    a = c;
                    changed = true;
                    break;
                }
            }
        }
        Ok(a)
    }
}

/// A finalist's row (optimizer: info[key]).
struct Row {
    a: Setup,
    score: f64,
    out: Map<String, Value>,
    climb: f64,
    spread: f64,
    r: EvalOut,
}

fn value_of(r: &Row, crit: &str) -> f64 {
    match crit {
        "combined" => r.score,
        "climb" => r.climb,
        _ => r.spread,
    }
}

/// The search: request as the page sends it to /api/optimize -> OptimizeJob.result.
pub async fn run_search(eng: Rc<RefCell<Engine>>, request: &Value, ev: &dyn Evaluator, status: Rc<RefCell<Status>>) -> Result<Value, String> {
    let request = request.as_object().ok_or("the search request isn't an object")?;
    // a named depth fills in the search sizes
    let depth = request.get("depth").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("thorough");
    let mut req = Map::new();
    let preset: &[(&str, i64)] = match depth {
        "standard" => &[("exhaustive_max", 1200), ("max_combos", 1200), ("runs_search", 150), ("runs_final", 1500), ("keep_per_slot", 5), ("refine_starts", 3), ("expand_top", 5)],
        "quick" => &[("exhaustive_max", 300), ("max_combos", 300), ("runs_search", 80), ("runs_final", 500), ("keep_per_slot", 3), ("refine_starts", 2), ("expand_top", 0)],
        _ => &[],
    };
    for (k, v) in preset {
        req.insert(k.to_string(), json!(v));
    }
    for (k, v) in request {
        req.insert(k.clone(), v.clone());
    }
    let metric = match req.get("metric").and_then(Value::as_str).unwrap_or("accuracy") {
        "oneshot" => "stk_torso".to_string(),
        m => m.to_string(),
    };
    let (label, lower_better) = metric_info(&metric).ok_or_else(|| format!("KeyError: '{metric}'"))?;
    let weapon = req.get("weapon").and_then(Value::as_str).ok_or("KeyError: 'weapon'")?.to_string();
    if !eng.borrow().gd.has_weapon(&weapon) {
        return Err(format!("KeyError: '{weapon}'"));
    }
    let tiebreak = req.get("tiebreak").and_then(Value::as_array).map(|a| {
        a.iter().filter_map(Value::as_str).filter(|t| tiebreak_def(t).is_some()).map(str::to_string).collect::<Vec<_>>()
    });
    let mut s = Search {
        ev,
        status: status.clone(),
        settings: req.get("settings").cloned().filter(Value::is_object).unwrap_or_else(|| json!({})),
        weapon: weapon.clone(),
        res: resolution(&metric),
        oneshot: is_stk(&metric),
        metric: metric.clone(),
        tiebreak,
        lower_better,
        secondary: HashMap::new(),
        osavg: HashMap::new(),
        osreach: HashMap::new(),
        oscov: HashMap::new(),
        recfirst: HashMap::new(),
        parts: HashMap::new(),
        cache_order: vec![],
        cache: HashMap::new(),
        parts_of: HashMap::new(),
        seed: req_int(&req, "seed", 12345)?,
        runs_search: req_int(&req, "runs_search", RUNS_SEARCH)?,
        req,
    };
    let req = s.req.clone();
    let locked: Vec<(String, String)> = req
        .get("locked")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(k, _)| SLOTS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let is_locked = |slot: &str| locked.iter().any(|x| x.0 == slot);
    let runs_final = req_int(&req, "runs_final", RUNS_FINAL)?;
    let mut top_n = req_int(&req, "top_n", TOP_N)?;
    let base_lock = Setup(locked.iter().filter(|x| !x.1.is_empty()).cloned().collect());
    let free_slots: Vec<&str> = SLOTS.iter().copied().filter(|s| !is_locked(s)).collect();
    let wanted: Vec<String> = match req.get("lists").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => vec!["combined".into(), "climb".into(), "spread".into()],
    };
    let mut crits: Vec<&str> = ["combined", "climb", "spread"].into_iter().filter(|c| wanted.iter().any(|w| w == c)).collect();
    if crits.is_empty() {
        crits = vec!["combined"];
    }

    // 1) group attachments with identical shooting stats
    s.set_stage("Finding attachments that change the shooting");
    let mut groups = slot_groups_for(&eng, &weapon, &base_lock, &free_slots, req.get("exclude").and_then(Value::as_object), s.uses_handling())?;
    for (slot, att) in &locked {
        let v = if att.is_empty() { None } else { Some(att.clone()) };
        groups.insert(slot.clone(), vec![Group { rep: v.clone(), members: vec![v], no_effect: false }]);
    }
    s.set_progress(0.04);

    let fix = if req.get("skip_restricted").is_none_or(jtruthy) {
        let pairs = eng.borrow().gd.conflicts(&weapon);
        Allowed::new(pairs, &groups, &locked)
    } else {
        Allowed::anything()
    };
    let fixed = |setups: Vec<Setup>| -> Vec<Setup> { setups.iter().filter_map(|a| fix.fix(a)).collect() };
    let atts_of = |choice: &[&Group]| -> Setup {
        let mut a = base_lock.clone();
        for (slot, g) in SLOTS.iter().zip(choice) {
            match &g.rep {
                Some(r) => a.set(slot, r),
                None => {
                    if a.has(slot) && !is_locked(slot) {
                        a.pop(slot);
                    }
                }
            }
        }
        a
    };
    let n_starts = req_int(&req, "refine_starts", REFINE_STARTS)?.max(0) as usize;
    let best_starts = |scored: &[(f64, Setup)]| -> Vec<Setup> {
        let mut starts: Vec<Setup> = vec![];
        for (_, a) in scored {
            if !contains(&starts, a) {
                starts.push(a.clone());
            }
            if starts.len() >= n_starts {
                break;
            }
        }
        starts
    };

    // per-slot singles (for the "every attachment" table)
    let mut singles: Vec<(&str, Group, Setup)> = vec![];
    for slot in &free_slots {
        for g in &groups[*slot] {
            let mut a = base_lock.clone();
            if let Some(r) = &g.rep {
                a.set(slot, r);
            }
            if let Some(a) = fix.fix(&a) {
                singles.push((slot, g.clone(), a));
            }
        }
    }
    let n_combos: usize = SLOTS.iter().map(|sl| groups[*sl].len()).product();
    let exhaustive = n_combos as i64 <= req_int(&req, "exhaustive_max", EXHAUSTIVE_MAX)?;

    s.set_stage("Testing each attachment on its own");
    let single_setups: Vec<Setup> = singles.iter().map(|x| x.2.clone()).collect();
    s.run_batch(&single_setups, (0.04, 0.12)).await?;
    let sign = if lower_better { 1.0 } else { -1.0 };
    let mut slot_rankings = Map::new();
    let mut ranked_entries: HashMap<String, Vec<(Option<String>, Option<f64>, Option<f64>)>> = HashMap::new();
    for slot in &free_slots {
        let rows: Vec<(f64, &Group, &Setup)> = singles.iter().filter(|x| x.0 == *slot).map(|x| (s.cache[&x.2.key()], &x.1, &x.2)).collect();
        let none_score = rows.iter().find(|r| r.1.rep.is_none()).map(|r| r.0);
        let rows = sorted_by(&rows, |r| {
            let first = match none_score {
                Some(ns) => sign * snap(r.0 - ns, s.res),
                None => sign * r.0,
            };
            let mut k = vec![first];
            k.extend(s.rank_key(r.0, r.2)?.into_iter().skip(1));
            Ok(k)
        })?;
        let none_parts = rows.iter().find(|r| r.1.rep.is_none()).map(|r| s.parts_of[&r.2.key()].clone());
        let mut lst = vec![];
        let mut entries = vec![];
        for (sc, g, a) in &rows {
            let att = a.get(slot).map(str::to_string);
            let same: Vec<Value> = g
                .members
                .iter()
                .filter(|m| m.as_deref() != att.as_deref())
                .filter(|m| {
                    let mut b = (*a).clone();
                    match m {
                        Some(x) => b.set(slot, x),
                        None => b.set(slot, ""),
                    }
                    fix.ok(&b)
                })
                .map(|m| json!(m))
                .collect();
            let p = &s.parts_of[&a.key()];
            let (cd, sd) = match &none_parts {
                Some(np_) => (
                    Some(snap(pget(Some(p), "climb", f64::NAN) - pget(Some(np_), "climb", f64::NAN), STUD_RES)),
                    Some(snap(pget(Some(p), "spread", f64::NAN) - pget(Some(np_), "spread", f64::NAN), STUD_RES)),
                ),
                None => (None, None),
            };
            lst.push(json!({"attachment": att, "same": same, "score": sc,
                            "delta": none_score.map(|ns| snap(sc - ns, s.res)), "climb_delta": cd, "spread_delta": sd}));
            entries.push((att, cd, sd));
        }
        slot_rankings.insert(slot.to_string(), Value::Array(lst));
        ranked_entries.insert(slot.to_string(), entries);
    }

    let scored: Vec<(f64, Setup)>;
    if exhaustive {
        // 2) every distinct combination
        s.set_stage(format!("Testing all {} distinct combinations", commas(n_combos)));
        let combos = distinct(fixed(product(SLOTS.iter().map(|sl| &groups[*sl]).collect()).iter().map(|c| atts_of(c)).collect()));
        need(&combos)?;
        s.set_stage(format!("Testing all {} distinct combinations", commas(combos.len())));
        let scores = s.run_batch(&combos, (0.12, 0.8)).await?;
        let z: Vec<(f64, Setup)> = scores.into_iter().zip(combos).collect();
        scored = sorted_by(&z, |r| s.rank_key(r.0, &r.1))?;
    } else {
        // 3a) combinations of the best options per slot, once per ranking
        let keep = req_int(&req, "keep_per_slot", KEEP_PER_SLOT)?;
        let budget = req_int(&req, "max_combos", EXHAUSTIVE_MAX)?;
        let pool_for = |order: Option<&str>, budget: i64| -> Vec<Setup> {
            let mut finalists: Vec<(&str, Vec<Group>)> = vec![];
            for sl in SLOTS {
                if is_locked(sl) {
                    finalists.push((sl, groups[sl].clone()));
                    continue;
                }
                let entries = &ranked_entries[sl];
                let ordered: Vec<usize> = match order {
                    None => (0..entries.len()).collect(),
                    Some(c) => {
                        let mut ix: Vec<usize> = (0..entries.len()).collect();
                        let v = |i: usize| { let e = &entries[i]; (if c == "climb" { e.1 } else { e.2 }).unwrap_or(0.0) };
                        ix.sort_by(|a, b| v(*a).partial_cmp(&v(*b)).unwrap_or(std::cmp::Ordering::Equal));
                        ix
                    }
                };
                let ranked: Vec<Group> = ordered
                    .iter()
                    .map(|i| groups[sl].iter().find(|g| g.members.contains(&entries[*i].0)).unwrap().clone())
                    .collect();
                let mut lst: Vec<Group> = ranked.into_iter().take(keep.max(0) as usize).collect();
                if let Some(empty) = groups[sl].iter().find(|g| g.rep.is_none()) {
                    if !lst.iter().any(|g| g.rep.is_none() && g.members == empty.members) {
                        lst.push(empty.clone());
                    }
                }
                finalists.push((sl, lst));
            }
            loop {
                let total: i64 = finalists.iter().map(|f| f.1.len() as i64).product();
                if total <= budget {
                    break;
                }
                // max(finalists, key=len): the first slot with the most
                let mut bi = 0;
                for (i, f) in finalists.iter().enumerate() {
                    if f.1.len() > finalists[bi].1.len() {
                        bi = i;
                    }
                }
                let lst = &mut finalists[bi].1;
                if lst.len() <= 2 {
                    break;
                }
                let drop = (0..lst.len()).rev().find(|i| lst[*i].rep.is_some());
                match drop {
                    Some(d) => {
                        lst.remove(d);
                    }
                    None => break,
                }
            }
            let lists: Vec<&Vec<Group>> = finalists.iter().map(|f| &f.1).collect();
            distinct(fixed(product(lists).iter().map(|c| atts_of(c)).collect()))
        };
        let side: Vec<&str> = ["climb", "spread"].into_iter().filter(|c| crits.contains(c)).collect();
        let mut pools: Vec<(&str, Option<&str>)> = vec![];
        if crits.contains(&"combined") {
            pools.push(("combined", None));
        }
        for c in &side {
            pools.push((c, Some(c)));
        }
        let span = 0.43 / pools.len().max(1) as f64;
        let mut sc_: Vec<(f64, Setup)> = vec![];
        for (pi, (crit, okey)) in pools.iter().enumerate() {
            let combos = pool_for(*okey, if *crit == "combined" { budget } else { (budget / 2).max(1) });
            need(&combos)?;
            s.set_stage(format!(
                "Testing {} combinations of the strongest options{}",
                commas(combos.len()),
                if *crit != "combined" { format!(" ({crit})") } else { String::new() }
            ));
            let scores = s.run_batch(&combos, (0.12 + span * pi as f64, 0.12 + span * (pi + 1) as f64)).await?;
            if *crit == "combined" {
                let z: Vec<(f64, Setup)> = scores.into_iter().zip(combos).collect();
                sc_ = sorted_by(&z, |r| s.rank_key(r.0, &r.1))?;
            }
        }
        scored = sc_;

        // 3b) local search over every option, from the best few setups of each list
        if crits.contains(&"combined") {
            s.set_stage("Refining: swapping one slot at a time");
            s.refine(best_starts(&scored), KeyFn::Combined, &groups, &free_slots, (0.55, 0.62), &fix).await?;
        }
        for (i, crit) in side.iter().enumerate() {
            s.set_stage(format!("Refining the lowest-{crit} setups"));
            let kf = KeyFn::Crit(crit);
            let all = s.everything();
            let ordered = sorted_by(&all, |a| s.keyf(kf, a))?;
            let mut starts: Vec<Setup> = vec![];
            for a in ordered {
                if !contains(&starts, &a) {
                    starts.push(a);
                }
                if starts.len() >= n_starts {
                    break;
                }
            }
            s.refine(starts, kf, &groups, &free_slots, (0.62 + 0.05 * i as f64, 0.67 + 0.05 * i as f64), &fix).await?;
        }

        // 3c) every one-slot swap around each list's leading setups
        let n_exp = req_int(&req, "expand_top", EXPAND_TOP)?;
        if n_exp > 0 {
            let want = n_exp.max((if top_n > 0 { top_n } else { n_exp }).min(3 * n_exp)) as usize;
            let distinct_top = |s: &Search, kf: KeyFn| -> Result<Vec<Setup>, String> {
                let all = s.everything();
                let mut out: Vec<Setup> = vec![];
                for a in sorted_by(&all, |a| s.keyf(kf, a))? {
                    let items = a.items();
                    if out.iter().any(|b| b.items().is_subset(&items)) {
                        continue;
                    }
                    out.push(a);
                    if out.len() >= want {
                        break;
                    }
                }
                Ok(out)
            };
            for (i, crit) in crits.iter().enumerate() {
                let kf = if *crit == "combined" { KeyFn::Combined } else { KeyFn::Crit(crit) };
                s.set_stage(format!(
                    "Checking every swap around the best setups{}",
                    if *crit != "combined" { format!(" ({crit})") } else { String::new() }
                ));
                let p0 = 0.72 + 0.1 * i as f64 / crits.len() as f64;
                for _round in 0..3 {
                    let tops = distinct_top(&s, kf)?;
                    let mut cands = vec![];
                    for a in &tops {
                        for sl in &free_slots {
                            for g in &groups[*sl] {
                                let mut c = a.clone();
                                match &g.rep {
                                    Some(r) => c.set(sl, r),
                                    None => c.pop(sl),
                                }
                                cands.push(c);
                            }
                        }
                    }
                    let cands = distinct(fixed(cands));
                    s.run_batch(&cands, (p0, p0 + 0.1 / crits.len() as f64)).await?;
                    let after: Vec<Key> = distinct_top(&s, kf)?.iter().map(Setup::key).collect();
                    if after == tops.iter().map(Setup::key).collect::<Vec<_>>() {
                        break;
                    }
                }
            }
        }
    }
    let _ = &scored;

    // 4) the lists, each re-run with many more mag dumps; kept diverse
    s.set_stage("Final ranking with more mag dumps");
    let everything = s.everything();
    if top_n <= 0 {
        top_n = everything.len() as i64;
    }
    let top_n = top_n as usize;
    let mut picks: Vec<(&str, Vec<Setup>)> = vec![];
    for crit in &crits {
        s.set_stage("Removing attachments that do nothing");
        let kf = if *crit == "combined" { KeyFn::Combined } else { KeyFn::Crit(crit) };
        let ordered = sorted_by(&everything, |a| s.keyf(kf, a))?;
        let mut stripped: Vec<Setup> = vec![];
        for a in ordered {
            let b = s.strip(a, crit, &free_slots, &fix).await?;
            if !contains(&stripped, &b) {
                stripped.push(b);
            }
            if stripped.len() >= top_n * 2 {
                break;
            }
        }
        let plen = if *crit == "combined" && s.strip_tiers() { s.key_len() } else { 1 };
        let ordered = sorted_by(&stripped, |a| s.keyf(kf, a))?;
        picks.push((crit, s.diverse_top(&ordered, kf, top_n, plen)?));
    }
    s.set_stage("Final ranking with more mag dumps");
    let mut union: Vec<Setup> = vec![];
    for (_, lst) in &picks {
        for a in lst {
            if !contains(&union, a) {
                union.push(a.clone());
            }
        }
    }
    let mut setups = union.clone();
    setups.push(base_lock.clone());
    let mut finals = s.batch(&setups, runs_final, s.seed + 2, true, (0.82, 1.0), 0).await?;
    let base_raw = finals.pop().unwrap();
    let mut rows: HashMap<Key, Row> = HashMap::new();
    for (a, r) in union.iter().zip(finals) {
        let k = a.key();
        s.secondary.insert(k.clone(), r.third);
        let mut out = Map::new();
        out.insert("slots".into(), Value::Object(SLOTS.iter().map(|sl| (sl.to_string(), json!(a.get(sl)))).collect()));
        out.insert("score".into(), json!(r.score));
        out.insert("score_err".into(), json!(r.stderr));
        out.insert("handling".into(), json!(pget(Some(&r.parts), "handling", 0.0)));
        let (climb, spread) = (pget(Some(&r.parts), "climb", f64::NAN), pget(Some(&r.parts), "spread", f64::NAN));
        out.insert("climb".into(), json!(climb));
        out.insert("spread".into(), json!(spread));
        out.insert("attachments".into(), a.to_json());
        let mut alts = Map::new();
        for sl in SLOTS {
            let cur = a.get(sl);
            let g = groups[sl].iter().find(|g| g.rep.as_deref() == cur || g.members.iter().any(|m| m.as_deref() == cur));
            let list: Vec<Value> = match g {
                None => vec![],
                Some(g) => g
                    .members
                    .iter()
                    .flatten()
                    .filter(|m| Some(m.as_str()) != cur)
                    .filter(|m| {
                        let mut b = a.clone();
                        b.set(sl, m);
                        fix.ok(&b)
                    })
                    .take(12)
                    .map(|m| json!(m))
                    .collect(),
            };
            alts.insert(sl.to_string(), Value::Array(list));
        }
        out.insert("alternatives".into(), Value::Object(alts));
        out.insert("summary".into(), r.summary.clone());
        rows.insert(k, Row { a: a.clone(), score: r.score, out, climb, spread, r });
    }

    let res_of = |crit: &str| if crit == "combined" { s.res } else { STUD_RES };
    let paired = |r: &Row, k: &Row, crit: &str| -> (f64, f64) {
        if crit == "combined" && s.oneshot {
            let (Fifth::K(n, g, m), Fifth::K(n2, g2, m2)) = (&r.r.fifth, &k.r.fifth) else {
                return (r.score - k.score, 0.0); // several-shot kills: no randomness
            };
            if n != n2 {
                return (r.score - k.score, 0.0);
            }
            let summ = r.r.summary.as_object();
            let chance = summ.and_then(|m| num(m.get("oneshot_chance"))).unwrap_or(ONESHOT_CHANCE);
            let mode = summ.and_then(|m| m.get("oneshot_mode")).and_then(Value::as_str).unwrap_or("coverage").to_string();
            let mut brng = Generator::new(7);
            let (ka, kb) = ((*n, *g, m.clone()), (*n2, *g2, m2.clone()));
            let mut ds = vec![];
            for _ in 0..60 {
                let ix: Vec<usize> = (0..*n).map(|_| brng.integers(0, *n as i64) as usize).collect();
                ds.push(grid_coverage(&ka, chance, Some(&ix), 2.0, &mode) - grid_coverage(&kb, chance, Some(&ix), 2.0, &mode));
            }
            return (r.score - k.score, np::std(&ds));
        }
        if crit == "combined" {
            let (Fifth::PerRun(x), Fifth::PerRun(y)) = (&r.r.fifth, &k.r.fifth) else { return (f64::NAN, f64::NAN) };
            let d: Vec<f64> = x.iter().zip(y).map(|(a, b)| a - b).collect();
            return (np::mean(&d), np::std(&d) / (d.len() as f64).sqrt().max(1.0));
        }
        let j = if crit == "climb" { 0 } else { 1 };
        let (x, y) = (r.r.batches(j), k.r.batches(j));
        let d: Vec<f64> = x.iter().zip(&y).map(|(a, b)| a - b).collect();
        (value_of(r, crit) - value_of(k, crit), np::std(&d) / (d.len() as f64).sqrt().max(1.0))
    };
    let better = |x: f64, y: f64, crit: &str| if crit == "combined" { s.better(x, y) } else { x < y };

    let mut lists = Map::new();
    for (crit, pk) in &picks {
        let keys: Vec<Key> = pk.iter().map(Setup::key).collect();
        let order = sorted_by(&keys, |k| {
            let r = &rows[k];
            if *crit == "combined" {
                s.rank_key(r.score, &r.a)
            } else {
                let mut v = vec![pyint(value_of(r, crit) / STUD_RES)?];
                v.extend(s.rank_key(r.score, &r.a)?);
                Ok(v)
            }
        })?;
        let mut kept: Vec<&Key> = vec![];
        for kr in &order {
            let r = &rows[kr];
            let items = r.a.items();
            let mut redundant = false;
            for kk in &order {
                let k = &rows[kk];
                let ki = k.a.items();
                if !(ki.is_subset(&items) && ki != items) {
                    continue;
                }
                let (diff, se) = paired(r, k, crit);
                if better(value_of(r, crit), value_of(k, crit), crit) && diff.abs() > 2.0 * se && diff.abs() >= res_of(crit) {
                    continue;
                }
                if *crit == "combined" && s.strip_tiers() && diff.abs() < res_of(crit) && s.tiers_worse(&k.a, &r.a)? > 0 {
                    continue; // same goal, better on the tie-breakers
                }
                redundant = true;
                break;
            }
            if !redundant {
                kept.push(kr);
            }
        }
        let mut out = vec![];
        for (i, kr) in kept.iter().enumerate() {
            let r = &rows[*kr];
            let first = &rows[kept[0]];
            let (diff, se) = paired(r, first, crit);
            let mut e = r.out.clone();
            e.insert("vs_best".into(), json!(diff));
            e.insert("vs_best_err".into(), json!(se));
            e.insert("vs_best_real".into(), json!(i == 0 || (diff.abs() > 2.0 * se && diff.abs() >= res_of(crit))));
            out.push(Value::Object(e));
        }
        lists.insert(crit.to_string(), Value::Array(out));
    }

    let mut no_effect = Map::new();
    for sl in &free_slots {
        let n: usize = groups[*sl].iter().filter(|g| g.no_effect).map(|g| g.members.iter().flatten().count()).sum();
        no_effect.insert(sl.to_string(), json!(n));
    }
    let results = match lists.get("combined") {
        Some(Value::Array(a)) if !a.is_empty() => Value::Array(a.clone()),
        _ => lists[crits[0]].clone(),
    };
    let unique: Map<String, Value> = SLOTS.iter().map(|sl| (sl.to_string(), json!(groups[*sl].len()))).collect();
    let simulated = s.cache.len() + setups.len();
    Ok(json!({
        "metric": metric,
        "metric_label": label,
        "tiebreak": s.tiebreak,
        "better": if lower_better { "lower" } else { "higher" },
        "baseline": {"score": base_raw.score, "score_err": base_raw.stderr, "attachments": base_lock.to_json(),
                     "climb": pget(Some(&base_raw.parts), "climb", f64::NAN), "spread": pget(Some(&base_raw.parts), "spread", f64::NAN),
                     "summary": base_raw.summary},
        "results": results,
        "lists": lists,
        "slot_rankings": slot_rankings,
        "searched": {"unique_options": unique, "combinations": n_combos, "exhaustive": exhaustive,
                     "simulated": simulated, "no_effect": no_effect, "skip_restricted": fix.on,
                     "runs_search": s.runs_search, "runs_final": runs_final},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_rounding_and_tuples() {
        assert_eq!(pyint(2.5).unwrap(), 2.0);
        assert_eq!(pyint(3.5).unwrap(), 4.0);
        assert_eq!(pyint(-0.4).unwrap(), 0.0);
        assert!(pyint(f64::NAN).is_err());
        assert!(lt(&[1.0, 2.0], &[1.0, 2.0, 0.0]));
        assert!(lt(&[1.0, 2.0, 5.0], &[1.0, 3.0]));
        assert_eq!(commas(1234567), "1,234,567");
        assert_eq!(commas(999), "999");
    }
}
