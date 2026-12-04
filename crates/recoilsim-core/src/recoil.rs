//! A compiled recoil table, read the way recoilsim/simulate.py reads the plain one: groups
//! (hipCameraBody, aimRotationRecovery, ...) of axes x / y / z, each a list of layer rows
//! [damping, speed, mean, variance] and, in the table form, a recovery `delay`.

use crate::value::{Key, Lv, Table};

pub const AXES: [&str; 3] = ["x", "y", "z"];

#[derive(Clone, Debug, Default)]
pub struct Axis {
    pub rows: Vec<Vec<f64>>,
    /// the table form's `delay` (a plain list has none)
    pub delay: f64,
    /// a plain list of rows (mean_path zeroes the variance of these only, as Python does)
    pub is_list: bool,
}

/// A group that's a table with keys (Python: a dict). Others read as empty.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub axes: [Option<Axis>; 3],
}

impl Group {
    /// `_layers(tbl, axis)`
    pub fn layers(&self, j: usize) -> &[Vec<f64>] {
        self.axes[j].as_ref().map(|a| a.rows.as_slice()).unwrap_or(&[])
    }
    /// `_delay(tbl, axis)`
    pub fn delay(&self, j: usize) -> f64 {
        self.axes[j].as_ref().map(|a| a.delay).unwrap_or(0.0)
    }
    /// `axis in tbl`
    pub fn has(&self, j: usize) -> bool {
        self.axes[j].is_some()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Recoil {
    pub groups: Vec<(String, Group)>,
}

/// Is a table plain-converted to a dict (not a list)? to_plain makes pure arrays and empty
/// tables lists.
fn is_dict(t: &Table) -> bool {
    !t.is_empty() && t.length() != t.len()
}

fn row_of(v: &Lv) -> Option<Vec<f64>> {
    match v {
        Lv::Tab(t) if t.is_empty() || t.length() == t.len() => {
            Some((1..=t.length() as i64).map(|i| t.gi(i).num().unwrap_or(f64::NAN)).collect())
        }
        Lv::Vec(v) => Some(v.clone()),
        _ => None,
    }
}

impl Recoil {
    pub fn from_lv(v: &Lv) -> Recoil {
        let mut out = Recoil::default();
        let Lv::Tab(t) = v else { return out };
        if !is_dict(t) {
            return out;
        }
        for (k, g) in t.items() {
            let Key::Str(name) = k else { continue };
            let Lv::Tab(gt) = g else { continue };
            if !is_dict(gt) {
                continue;
            }
            let mut group = Group::default();
            for (j, ax) in AXES.iter().enumerate() {
                let Some(rows) = gt.get(&Key::s(ax)) else { continue };
                let mut a = Axis::default();
                if let Lv::Tab(rt) = rows {
                    if is_dict(rt) {
                        let mut ints: Vec<i64> =
                            rt.items().filter_map(|(k, _)| if let Key::Int(i) = k { Some(*i) } else { None }).collect();
                        ints.sort();
                        a.rows = ints.iter().filter_map(|i| row_of(rt.gi(*i))).collect();
                        let d = rt.g("delay");
                        a.delay = if d.truthy() { d.num().unwrap_or(0.0) } else { 0.0 };
                    } else {
                        a.is_list = true;
                        a.rows = rt.values().into_iter().filter_map(row_of).collect();
                    }
                } else if let Lv::Vec(_) = rows {
                    a.is_list = true; // a single row as a vector: Python can't index it, nothing
                }
                group.axes[j] = Some(a);
            }
            out.groups.push((name.clone(), group));
        }
        out
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.iter().find(|(n, _)| n == name).map(|(_, g)| g)
    }

    /// mean_path's deterministic copy: every list row's variance set to 0.
    pub fn without_variance(&self) -> Recoil {
        let mut r = self.clone();
        for (_, g) in r.groups.iter_mut() {
            for a in g.axes.iter_mut().flatten() {
                if a.is_list {
                    for row in a.rows.iter_mut() {
                        if row.len() >= 4 {
                            row[3] = 0.0;
                        }
                    }
                }
            }
        }
        r
    }
}
