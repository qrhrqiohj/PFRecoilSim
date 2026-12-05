//! Lua-style tables, as recoilsim/lua.py has them: the game data is exported from Luau, where
//! arrays start at 1 and a table can mix an array part and a hash part. Every table here is an
//! insertion-ordered map (Python dicts keep insertion order, and the engine relies on it), with
//! integer keys for the array part.
//!
//! Exporter JSON (see lua.py):
//!   arrays -> lists; mixed / hash tables -> objects with integer keys written "#<n>";
//!   {"__empty": true} an empty table; {"__v3": [x,y,z]} / {"__v2": [x,y]} / {"__c3": [r,g,b]}
//!   vectors; {"__cf": [12]} a CFrame; {"__func": ..} and "__nil" are nothing.

use serde_json::{Map, Number, Value};

/// A table key: the array part's integers, other numbers, strings.
#[derive(Clone, Debug)]
pub enum Key {
    Int(i64),
    Num(f64),
    Str(String),
}

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        match (self, o) {
            (Key::Int(a), Key::Int(b)) => a == b,
            (Key::Num(a), Key::Num(b)) => a == b,
            (Key::Int(a), Key::Num(b)) | (Key::Num(b), Key::Int(a)) => (*a as f64) == *b,
            (Key::Str(a), Key::Str(b)) => a == b,
            _ => false,
        }
    }
}

impl Key {
    pub fn s(s: &str) -> Key {
        Key::Str(s.to_string())
    }
    /// Python's `_norm_key`: a whole float is an integer key.
    pub fn from_num(x: f64) -> Key {
        if x.fract() == 0.0 && x.abs() < 9.0e15 { Key::Int(x as i64) } else { Key::Num(x) }
    }
    fn num(&self) -> Option<f64> {
        match self {
            Key::Int(i) => Some(*i as f64),
            Key::Num(x) => Some(*x),
            Key::Str(_) => None,
        }
    }
    /// How Python's `str(key)` writes it (JSON object keys).
    pub fn to_str(&self) -> String {
        match self {
            Key::Int(i) => i.to_string(),
            Key::Num(x) => py_float_str(*x),
            Key::Str(s) => s.clone(),
        }
    }
}

/// A value: nil, booleans, numbers (Python ints and floats alike), strings, vectors (Vector3,
/// Vector2, Color3), CFrames and tables.
#[derive(Clone, Debug, Default)]
pub enum Lv {
    #[default]
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    Vec(Vec<f64>),
    Cf(Vec<f64>),
    Tab(Table),
}

impl Lv {
    pub fn is_nil(&self) -> bool {
        matches!(self, Lv::Nil)
    }
    /// Python truthiness (lua.py's code uses Python's `if x`).
    pub fn truthy(&self) -> bool {
        match self {
            Lv::Nil => false,
            Lv::Bool(b) => *b,
            Lv::Num(x) => *x != 0.0,
            Lv::Str(s) => !s.is_empty(),
            Lv::Vec(v) | Lv::Cf(v) => !v.is_empty(),
            Lv::Tab(t) => !t.is_empty(),
        }
    }
    /// A number (Python's isinstance(v, (int, float)) counts booleans as numbers too).
    pub fn num(&self) -> Option<f64> {
        match self {
            Lv::Num(x) => Some(*x),
            Lv::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
    /// A number that isn't a boolean.
    pub fn real(&self) -> Option<f64> {
        match self {
            Lv::Num(x) => Some(*x),
            _ => None,
        }
    }
    pub fn tab(&self) -> Option<&Table> {
        match self {
            Lv::Tab(t) => Some(t),
            _ => None,
        }
    }
    pub fn tab_mut(&mut self) -> Option<&mut Table> {
        match self {
            Lv::Tab(t) => Some(t),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Lv::Str(s) => Some(s),
            _ => None,
        }
    }
    /// Python `==` between two values (True == 1, 1 == 1.0).
    pub fn py_eq(&self, o: &Lv) -> bool {
        match (self, o) {
            (Lv::Nil, Lv::Nil) => true,
            (Lv::Str(a), Lv::Str(b)) => a == b,
            (Lv::Vec(a), Lv::Vec(b)) | (Lv::Cf(a), Lv::Cf(b)) => a == b,
            (a, b) if a.num().is_some() && b.num().is_some() => a.num() == b.num(),
            _ => false,
        }
    }
    /// The key a value names (`_norm_key`).
    pub fn as_key(&self) -> Option<Key> {
        match self {
            Lv::Num(x) => Some(Key::from_num(*x)),
            Lv::Bool(b) => Some(Key::Int(*b as i64)),
            Lv::Str(s) => Some(Key::Str(s.clone())),
            _ => None,
        }
    }
    /// Python's `str(v)` for the values f-strings in the engine format.
    pub fn py_str(&self) -> String {
        match self {
            Lv::Nil => "None".into(),
            Lv::Bool(b) => if *b { "True" } else { "False" }.into(),
            Lv::Num(x) => py_num_str(*x),
            Lv::Str(s) => s.clone(),
            _ => String::new(),
        }
    }
}

/// How Python writes a JSON number it read: integers without ".0".
pub fn py_num_str(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e16 { format!("{}", x as i64) } else { py_float_str(x) }
}

pub fn py_float_str(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e16 { format!("{x:.1}") } else { format!("{x}") }
}

/// An insertion-ordered table.
#[derive(Clone, Debug, Default)]
pub struct Table {
    items: Vec<(Key, Lv)>,
}

impl Table {
    pub fn new() -> Self {
        Table { items: Vec::new() }
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    fn pos(&self, k: &Key) -> Option<usize> {
        self.items.iter().position(|(kk, _)| kk == k)
    }
    pub fn get(&self, k: &Key) -> Option<&Lv> {
        self.pos(k).map(|i| &self.items[i].1)
    }
    pub fn get_mut(&mut self, k: &Key) -> Option<&mut Lv> {
        self.pos(k).map(move |i| &mut self.items[i].1)
    }
    pub fn contains(&self, k: &Key) -> bool {
        self.pos(k).is_some()
    }
    /// `t.get(name)`: Nil when missing.
    pub fn g(&self, name: &str) -> &Lv {
        static NIL: Lv = Lv::Nil;
        self.items.iter().find(|(k, _)| matches!(k, Key::Str(s) if s == name)).map(|x| &x.1).unwrap_or(&NIL)
    }
    pub fn gi(&self, i: i64) -> &Lv {
        static NIL: Lv = Lv::Nil;
        self.get(&Key::Int(i)).unwrap_or(&NIL)
    }
    /// `t[k] = v`: in place when the key exists, else at the end.
    pub fn set(&mut self, k: Key, v: Lv) {
        match self.pos(&k) {
            Some(i) => self.items[i].1 = v,
            None => self.items.push((k, v)),
        }
    }
    pub fn set_s(&mut self, k: &str, v: Lv) {
        self.set(Key::s(k), v)
    }
    pub fn remove(&mut self, k: &Key) -> Option<Lv> {
        self.pos(k).map(|i| self.items.remove(i).1)
    }
    pub fn items(&self) -> impl Iterator<Item = &(Key, Lv)> {
        self.items.iter()
    }
    /// Lua `#t`: the border of the array part.
    pub fn length(&self) -> usize {
        // the array part usually comes first, in order: 1..n without searching
        let mut n = self.in_order() as i64;
        while self.contains(&Key::Int(n + 1)) {
            n += 1;
        }
        n as usize
    }
    /// How many items from the start have the keys 1, 2, 3...
    fn in_order(&self) -> usize {
        self.items.iter().enumerate().take_while(|(i, (k, _))| matches!(k, Key::Int(x) if *x == *i as i64 + 1)).count()
    }
    /// The keys in Luau's iteration order: the array part, then the other numbers (sorted),
    /// then everything else as inserted (lua.pairs).
    pub fn pair_keys(&self) -> Vec<Key> {
        let n = self.length() as i64;
        let mut out: Vec<Key> = (1..=n).map(Key::Int).collect();
        let rest: Vec<&Key> = self
            .items
            .iter()
            .map(|(k, _)| k)
            .filter(|k| !matches!(k, Key::Int(i) if *i >= 1 && *i <= n))
            .collect();
        let mut nums: Vec<&Key> = rest.iter().copied().filter(|k| k.num().is_some()).collect();
        nums.sort_by(|a, b| a.num().unwrap().partial_cmp(&b.num().unwrap()).unwrap_or(std::cmp::Ordering::Equal));
        out.extend(nums.into_iter().cloned());
        out.extend(rest.into_iter().filter(|k| k.num().is_none()).cloned());
        out
    }
    pub fn pairs(&self) -> Vec<(Key, &Lv)> {
        self.pair_keys().into_iter().map(|k| { let v = self.get(&k).unwrap(); (k, v) }).collect()
    }
    pub fn values(&self) -> Vec<&Lv> {
        self.pairs().into_iter().map(|(_, v)| v).collect()
    }
    /// `table.insert(t, pos, v)`.
    pub fn insert_at(&mut self, pos: i64, v: Lv) {
        let n = self.length() as i64;
        let pos = pos.max(1);
        if pos > n + 1 {
            self.set(Key::Int(pos), v);
            return;
        }
        let mut i = n;
        while i >= pos {
            let x = self.get(&Key::Int(i)).cloned().unwrap_or_default();
            self.set(Key::Int(i + 1), x);
            i -= 1;
        }
        self.set(Key::Int(pos), v);
    }
    pub fn append(&mut self, v: Lv) {
        let n = self.length() as i64;
        self.set(Key::Int(n + 1), v);
    }
    /// `table.remove(t, pos)`.
    pub fn remove_at(&mut self, pos: i64) {
        let n = self.length() as i64;
        if pos < 1 || pos > n {
            self.remove(&Key::Int(pos));
            return;
        }
        for i in pos..n {
            let x = self.get(&Key::Int(i + 1)).cloned().unwrap_or_default();
            self.set(Key::Int(i), x);
        }
        self.remove(&Key::Int(n));
    }
}

/// Exporter JSON -> tables (lua.from_json).
pub fn from_json(v: &Value) -> Lv {
    match v {
        Value::Null => Lv::Nil,
        Value::Bool(b) => Lv::Bool(*b),
        Value::Number(n) => Lv::Num(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => {
            if s == "__nil" {
                Lv::Nil
            } else {
                Lv::Str(s.clone())
            }
        }
        Value::Array(a) => {
            let mut t = Table::new();
            for (i, x) in a.iter().enumerate() {
                t.items.push((Key::Int(i as i64 + 1), from_json(x)));
            }
            Lv::Tab(t)
        }
        Value::Object(o) => {
            if o.len() == 1 {
                let (k, x) = o.iter().next().unwrap();
                let nums = || x.as_array().map(|a| a.iter().map(|y| y.as_f64().unwrap_or(0.0)).collect::<Vec<f64>>());
                match k.as_str() {
                    "__empty" if x.as_bool() == Some(true) => return Lv::Tab(Table::new()),
                    "__v3" | "__v2" | "__c3" => return Lv::Vec(nums().unwrap_or_default()),
                    "__cf" => return Lv::Cf(nums().unwrap_or_default()),
                    "__func" => return Lv::Nil,
                    _ => {}
                }
            }
            let mut t = Table::new();
            for (k, x) in o {
                let key = match k.strip_prefix('#').and_then(|d| d.parse::<i64>().ok()) {
                    Some(i) => Key::Int(i),
                    None => Key::Str(k.clone()),
                };
                t.set(key, from_json(x));
            }
            Lv::Tab(t)
        }
    }
}

fn num_json(x: f64) -> Value {
    Number::from_f64(x).map(Value::Number).unwrap_or(Value::Null)
}

/// Tables -> plain JSON (lua.to_plain): pure arrays become lists, an empty table an empty
/// list, other tables objects with string keys, vectors lists, CFrames {"__cf": [..]}.
pub fn to_plain(v: &Lv) -> Value {
    match v {
        Lv::Nil => Value::Null,
        Lv::Bool(b) => Value::Bool(*b),
        Lv::Num(x) => num_json(*x),
        Lv::Str(s) => Value::String(s.clone()),
        Lv::Vec(a) => Value::Array(a.iter().map(|x| num_json(*x)).collect()),
        Lv::Cf(a) => {
            let mut m = Map::new();
            m.insert("__cf".into(), Value::Array(a.iter().map(|x| num_json(*x)).collect()));
            Value::Object(m)
        }
        Lv::Tab(t) => {
            let n = t.length();
            if t.is_empty() {
                return Value::Array(vec![]);
            }
            if n == t.len() {
                if t.in_order() == n {
                    return Value::Array(t.items.iter().map(|(_, x)| to_plain(x)).collect());
                }
                return Value::Array((1..=n as i64).map(|i| to_plain(t.gi(i))).collect());
            }
            let mut m = Map::new();
            for (k, x) in t.items() {
                m.insert(k.to_str(), to_plain(x));
            }
            Value::Object(m)
        }
    }
}

/// lua.to_number: numbers, or strings that read as one; not booleans.
pub fn to_number(v: &Lv) -> Option<f64> {
    match v {
        Lv::Num(x) => Some(*x),
        Lv::Str(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

// --------------------------------------------------------------------- plain JSON helpers
/// Python truthiness of a plain JSON value.
/// A float for JSON that keeps nan / inf (as "nan", "inf", "-inf": Python's float() reads them).
pub fn jf(x: f64) -> Value {
    if x.is_finite() {
        Value::from(x)
    } else if x.is_nan() {
        Value::from("nan")
    } else {
        Value::from(if x > 0.0 { "inf" } else { "-inf" })
    }
}

pub fn jtruthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// A plain JSON value as a number (booleans count, as Python's int does).
pub fn jnum(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `d.get(k) or default` for numbers.
pub fn jget_or(m: &Map<String, Value>, k: &str, default: f64) -> f64 {
    match m.get(k) {
        Some(v) if jtruthy(v) => jnum(v).unwrap_or(default),
        _ => default,
    }
}

/// `d.get(k)` as a number when it is one and is truthy-agnostic (None when missing / not a number).
pub fn jget(m: &Map<String, Value>, k: &str) -> Option<f64> {
    m.get(k).and_then(jnum)
}

pub fn jtrue(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).map(jtruthy).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_order_and_insert() {
        let v: Value = serde_json::from_str(r##"{"b":1,"#2":"two","#1":"one","a":2,"#5":5,"#4":4}"##).unwrap();
        let Lv::Tab(mut t) = from_json(&v) else { panic!() };
        let keys: Vec<String> = t.pair_keys().iter().map(|k| k.to_str()).collect();
        assert_eq!(keys, ["1", "2", "4", "5", "b", "a"]);
        t.insert_at(1, Lv::Str("zero".into()));
        assert_eq!(t.gi(1).str(), Some("zero"));
        assert_eq!(t.gi(3).str(), Some("two"));
        // 1..5 now all there (lua.py gives 5, then 4)
        assert_eq!(t.length(), 5);
        t.remove_at(1);
        assert_eq!(t.gi(1).str(), Some("one"));
        assert_eq!(t.length(), 4);
    }
}
