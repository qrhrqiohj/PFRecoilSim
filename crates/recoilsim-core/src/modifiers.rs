//! The game's attachment stat-modifier pipeline, as recoilsim/modifiers.py has it
//! (StatModifierUtils / compileModifiers): modifier groups apply in a fixed order (setters,
//! adders, inserters, removers, relative multipliers, true multipliers, ...).
//!
//! Python works on (parent table, key) pairs; here a target is the path of keys from the root,
//! which names the same place (the data is a tree: every value is copied in, never shared).

use crate::value::{Key, Lv, Table, to_number};

pub const MODIFIER_ORDER: [&str; 9] = [
    "setters",
    "adders",
    "tableInserters",
    "tableRemovers",
    "relativeMultipliers",
    "trueMultipliers",
    "tableRelativeMultipliers",
    "tableTrueMultipliers",
    "functionMods",
];

#[derive(Clone, Debug)]
enum PathElem {
    All,
    Val(Lv),
}

type Path = Vec<Key>;

pub fn get_path<'a>(root: &'a Lv, path: &[Key]) -> Option<&'a Lv> {
    let mut cur = root;
    for k in path {
        cur = cur.tab()?.get(k)?;
    }
    Some(cur)
}

pub fn get_path_mut<'a>(root: &'a mut Lv, path: &[Key]) -> Option<&'a mut Lv> {
    let mut cur = root;
    for k in path {
        cur = cur.tab_mut()?.get_mut(k)?;
    }
    Some(cur)
}

/// The table a path's last key is in.
fn parent_mut<'a>(root: &'a mut Lv, path: &[Key]) -> Option<&'a mut Table> {
    get_path_mut(root, &path[..path.len() - 1])?.tab_mut()
}

fn resolve_neg(parent: &Table, v: &Lv) -> Option<Key> {
    if let Lv::Num(x) = v
        && *x < 0.0
    {
        return Some(Key::Int(parent.length() as i64 + 1 + x.trunc() as i64));
    }
    v.as_key()
}

fn expand_element(parent: &Table, elem: &PathElem) -> Vec<Key> {
    match elem {
        PathElem::All => parent.pair_keys(),
        PathElem::Val(Lv::Tab(t)) => t.values().into_iter().filter_map(|v| resolve_neg(parent, v)).collect(),
        PathElem::Val(v) => resolve_neg(parent, v).into_iter().collect(),
    }
}

fn path_list(index_path: &Lv) -> Vec<PathElem> {
    match index_path {
        Lv::Tab(t) => t.values().into_iter().map(|v| PathElem::Val(v.clone())).collect(),
        _ => vec![],
    }
}

fn collect_targets(out: &mut Vec<Path>, prefix: &mut Path, parent: &Table, path: &[PathElem], i: usize) {
    let last = i == path.len() - 1;
    for key in expand_element(parent, &path[i]) {
        if last {
            let mut p = prefix.clone();
            p.push(key);
            out.push(p);
        } else if let Some(Lv::Tab(child)) = parent.get(&key) {
            prefix.push(key);
            collect_targets(out, prefix, child, path, i + 1);
            prefix.pop();
        }
    }
}

fn resolve_targets(data: &Lv, path: &[PathElem]) -> Vec<Path> {
    let mut out = vec![];
    if let (false, Some(t)) = (path.is_empty(), data.tab()) {
        collect_targets(&mut out, &mut vec![], t, path, 0);
    }
    out
}

fn effective_path(entry: &Table) -> Vec<PathElem> {
    let mut path = path_list(entry.g("indexPath"));
    if entry.g("valueIndex").is_nil() {
        return path;
    }
    let il = entry.g("indexList");
    path.push(if il.is_nil() { PathElem::All } else { PathElem::Val(il.clone()) });
    path.push(PathElem::Val(entry.g("valueIndex").clone()));
    path
}

fn prio(e: &Table) -> f64 {
    let v = e.g("priority");
    if v.truthy() { v.num().unwrap_or(0.0) } else { 0.0 }
}

fn abs_prio(e: &Table) -> f64 {
    let v = e.g("absolutePriority");
    if v.truthy() { v.num().unwrap_or(0.0) } else { 0.0 }
}

/// Entries in Luau order, as (sequence key, entry table).
fn entry_list(entries: &Table) -> Vec<(Key, &Table)> {
    entries.pairs().into_iter().filter_map(|(k, v)| v.tab().map(|t| (k, t))).collect()
}

/// An ordered map from target path to something, first-seen order (Python dict semantics).
struct Slots<T> {
    items: Vec<(Path, T)>,
}

impl<T> Slots<T> {
    fn new() -> Self {
        Slots { items: vec![] }
    }
    fn find(&self, p: &Path) -> Option<usize> {
        self.items.iter().position(|(q, _)| q == p)
    }
}

fn apply_setters(data: &mut Lv, entries: &Table) {
    let mut winners: Slots<(f64, f64, f64, Lv)> = Slots::new(); // (abs, prio, seq, value)
    for (seq, entry) in entry_list(entries) {
        if matches!(entry.g("value"), Lv::Str(s) if s == "__cf") {
            continue;
        }
        let seqn = match seq {
            Key::Int(i) => i as f64,
            Key::Num(x) => x,
            Key::Str(_) => f64::NAN,
        };
        for path in resolve_targets(data, &path_list(entry.g("indexPath"))) {
            let (a, p) = (abs_prio(entry), prio(entry));
            match winners.find(&path) {
                Some(i) => {
                    let cur = &winners.items[i].1;
                    let better = if a == cur.0 {
                        if p == cur.1 { cur.2 < seqn } else { cur.1 < p }
                    } else {
                        cur.0 < a
                    };
                    if better {
                        winners.items[i].1 = (a, p, seqn, entry.g("value").clone());
                    }
                }
                None => winners.items.push((path, (a, p, seqn, entry.g("value").clone()))),
            }
        }
    }
    // a winner inside a table another winner replaces writes into the old table: lost
    let paths: Vec<Path> = winners.items.iter().map(|(p, _)| p.clone()).collect();
    for (path, (_, _, _, value)) in winners.items {
        if paths.iter().any(|q| q.len() < path.len() && path.starts_with(q)) {
            continue;
        }
        if let Some(t) = parent_mut(data, &path) {
            t.set(path.last().unwrap().clone(), value);
        }
    }
}

fn apply_adders(data: &mut Lv, entries: &Table) {
    let mut sums: Slots<f64> = Slots::new();
    for (_, entry) in entry_list(entries) {
        let v = entry.g("value");
        let add = if v.truthy() { v.num().unwrap_or(0.0) } else { 0.0 };
        for path in resolve_targets(data, &path_list(entry.g("indexPath"))) {
            match sums.find(&path) {
                Some(i) => sums.items[i].1 += add,
                None => sums.items.push((path, add)),
            }
        }
    }
    for (path, s) in sums.items {
        if let Some(t) = parent_mut(data, &path) {
            let k = path.last().unwrap().clone();
            let cur = t.get(&k).cloned().unwrap_or(Lv::Nil);
            let base = if cur.truthy() { cur.num() } else { Some(0.0) };
            if let Some(b) = base {
                t.set(k, Lv::Num(b + s)); // a table or text: Python's TypeError, skipped
            }
        }
    }
}

fn gather_multiplier_groups(data: &Lv, entries: &Table) -> Slots<Vec<Lv>> {
    let mut groups: Slots<Vec<Lv>> = Slots::new();
    for (_, entry) in entry_list(entries) {
        for path in resolve_targets(data, &effective_path(entry)) {
            match groups.find(&path) {
                Some(i) => groups.items[i].1.push(entry.g("value").clone()),
                None => groups.items.push((path, vec![entry.g("value").clone()])),
            }
        }
    }
    groups
}

fn apply_true_multipliers(data: &mut Lv, entries: &Table) {
    for (path, vals) in gather_multiplier_groups(data, entries).items {
        let mut n = 1.0;
        for v in &vals {
            if let Some(x) = v.num() {
                n *= x;
            }
        }
        let Some(base) = get_path_mut(data, &path) else { continue };
        match base {
            Lv::Tab(t) => {
                for i in 1..=t.length() as i64 {
                    if let Some(Lv::Num(x)) = t.get_mut(&Key::Int(i)) {
                        *x *= n;
                    }
                }
            }
            Lv::Num(x) => *x *= n,
            Lv::Vec(v) => v.iter_mut().for_each(|x| *x *= n),
            _ => {}
        }
    }
}

fn apply_relative_multipliers(data: &mut Lv, entries: &Table) {
    for (path, vals) in gather_multiplier_groups(data, entries).items {
        let (mut pos, mut neg) = (1.0f64, 1.0f64);
        for v in &vals {
            let Some(x) = v.num() else { continue };
            if x > 0.0 {
                pos += x;
            } else {
                neg += -x;
            }
        }
        let Some(base) = get_path_mut(data, &path) else { continue };
        match base {
            Lv::Num(x) => *x = *x * pos / neg,
            Lv::Vec(v) => v.iter_mut().for_each(|x| *x = *x * pos / neg),
            _ => {} // the game's pcall fails on tables / booleans
        }
    }
}

fn index_list(v: &Lv) -> Vec<Lv> {
    match v {
        Lv::Tab(t) => t.values().into_iter().cloned().collect(),
        x => vec![x.clone()],
    }
}

fn insert_one(tbl: &mut Table, value: &Lv, idx: &Lv) {
    if let Some(num) = to_number(idx) {
        let mut num = num.trunc() as i64;
        if num < 0 {
            let n = match tbl.length() { 0 => 1, n => n } as i64;
            num = n + 1 + num;
        }
        let num = num.min(tbl.length() as i64 + 1).max(1);
        tbl.insert_at(num, value.clone());
    } else if let Some(k) = idx.as_key() {
        tbl.set(k, value.clone());
    }
}

fn apply_inserters(data: &mut Lv, entries: &Table) {
    let mut list = entry_list(entries);
    // _priority_ascending: (absolutePriority, priority, sequence) - a stable sort
    list.sort_by(|a, b| {
        let ka = (abs_prio(a.1), prio(a.1), seq_num(&a.0));
        let kb = (abs_prio(b.1), prio(b.1), seq_num(&b.0));
        ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
    });
    for (_, entry) in list {
        for path in resolve_targets(data, &path_list(entry.g("indexPath"))) {
            let Some(parent) = parent_mut(data, &path) else { continue };
            let k = path.last().unwrap().clone();
            if !matches!(parent.get(&k), Some(Lv::Tab(_))) {
                parent.set(k.clone(), Lv::Tab(Table::new()));
            }
            let tbl = parent.get_mut(&k).unwrap().tab_mut().unwrap();
            let value = entry.g("value");
            if !entry.g("overrideIndex").is_nil() {
                for idx in index_list(entry.g("overrideIndex")) {
                    if let Some(key) = idx.as_key() {
                        tbl.set(key, value.clone());
                    }
                }
            } else if !entry.g("insertIndex").is_nil() {
                for idx in index_list(entry.g("insertIndex")) {
                    insert_one(tbl, value, &idx);
                }
            }
        }
    }
}

fn seq_num(k: &Key) -> f64 {
    match k {
        Key::Int(i) => *i as f64,
        Key::Num(x) => *x,
        Key::Str(_) => 0.0,
    }
}

fn apply_removers(data: &mut Lv, entries: &Table) {
    let mut plans: Slots<(Vec<i64>, Vec<Key>)> = Slots::new();
    for (_, entry) in entry_list(entries) {
        for path in resolve_targets(data, &path_list(entry.g("indexPath"))) {
            let Some(Lv::Tab(tbl)) = get_path(data, &path) else { continue };
            let len = tbl.length() as i64;
            let i = match plans.find(&path) {
                Some(i) => i,
                None => {
                    plans.items.push((path, (vec![], vec![])));
                    plans.items.len() - 1
                }
            };
            if entry.g("removeIndex").is_nil() {
                continue;
            }
            for idx in index_list(entry.g("removeIndex")) {
                match to_number(&idx) {
                    Some(x) => {
                        let mut num = x.trunc() as i64;
                        if num < 0 {
                            num += len + 1;
                        }
                        plans.items[i].1.0.push(num);
                    }
                    None => {
                        if let Some(k) = idx.as_key() {
                            plans.items[i].1.1.push(k);
                        }
                    }
                }
            }
        }
    }
    for (path, (mut arr, hashes)) in plans.items {
        let Some(Lv::Tab(tbl)) = get_path_mut(data, &path) else { continue };
        arr.sort_by(|a, b| b.cmp(a));
        let mut last = None;
        for idx in arr {
            if Some(idx) != last {
                last = Some(idx);
                tbl.remove_at(idx);
            }
        }
        for k in hashes {
            tbl.remove(&k);
        }
    }
}

/// compile_modifiers: `modifiers` maps a modifier type to its entries (a 1.. table).
pub fn compile_modifiers(base: &Lv, modifiers: &[(String, Table)]) -> Lv {
    let mut data = base.clone();
    for mtype in MODIFIER_ORDER {
        let Some((_, entries)) = modifiers.iter().find(|(k, _)| k == mtype) else { continue };
        if entries.is_empty() {
            continue;
        }
        match mtype {
            "setters" => apply_setters(&mut data, entries),
            "adders" => apply_adders(&mut data, entries),
            "tableInserters" => apply_inserters(&mut data, entries),
            "tableRemovers" => apply_removers(&mut data, entries),
            "relativeMultipliers" | "tableRelativeMultipliers" => apply_relative_multipliers(&mut data, entries),
            "trueMultipliers" | "tableTrueMultipliers" => apply_true_multipliers(&mut data, entries),
            _ => {} // functionMods: functions can't be exported
        }
    }
    data
}
