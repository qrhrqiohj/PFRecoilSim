//! Gun stats in the game's own text format (stat_lua.py): writing a gun's stats as the weapon
//! editor's export, reading such text back, and the "blank gun" edit.

use serde_json::{Map, Value, json};

use crate::edit::{NOT_STATS, OTHER, STATS, clean, editable, is_bool, limits, num, py_eq, py_g, stat_def};
use crate::gamedata::GameData;

/// the order the game's export has them in; anything else follows
const ORDER: &str = "type suppression shelloffset shelldirection firesoundid firepitch firevolume magsize sparerounds chamber firerate variablefirerate firemodes boltlock
weldexception firecap forcecap aimedfirerate burstfirerate pelletcount spread centerspread crosssize crossexpansion crossspeed
crossdamper hipfirespread hipfirestability hipfirespreadrecover damageGraph multhead multtorso multlimb bulletspeed
penetrationdepth aimwalkspeedmult walkspeed zoom walkswayamphipmult walkswayampaimmult walkswayrothipmult walkswayrotaimmult
idleswaycyclespeed idleswayamphipmult idleswayampaimmult simpleswayparameters mainoffset aimoffset sprintoffset equipoffset
proneoffset larmoffset larmaimoffset larmsprintoffset larmequip rarmoffset rarmaimoffset rarmsprintoffset rarmequip boltoffset bolttime aimspeed unaimspeed sprintspeed unsprintspeed magnifyspeed unmagnifyspeed equipspeed unequipspeed equiptime
unequiptime ammotype";

/// The game's importer refuses stats without these: the FIVE-0's stand in until the data has them.
const STAND_IN: &str = "
gunData.firesoundid = \"rbxassetid://17286162019\"
gunData.firepitch = 1
gunData.firevolume = 1
gunData.simpleswayparameters = {
\tposDamping = v3(0.75, 0.55, 0.75);
\tposSpeed = v3(10, 10, 20);
\tangDamping = v3(0.75, 0.75, 0.75);
\tangSpeed = v3(13, 13, 13);
\tposImpToPosImpMult = 1;
\tposImpToAngImpMult = 1;
\tangImpToPosImpMult = 1;
\tangImpToAngImpMult = 1;
\tposVelToPosTargMult = 1;
\tposVelToAngTargMult = 1;
\tangVelToPosTargMult = 1;
\tangVelToAngTargMult = 1;
}
gunData.larmoffset = cf(-0.45, -0.25, -0.4)*angles(110*deg, -5*deg, 25*deg)
gunData.larmaimoffset = cf(-0.32, -0.15, -0.41)*angles(103*deg, -1*deg, 17*deg)
gunData.larmsprintoffset = cf(-0.43, -0.18, -0.3)*angles(110*deg, -6*deg, 21*deg)
gunData.larmequip = cf(-0.2, -0.3, 0.4)*angles(90*deg, 0*deg, 10*deg)
gunData.rarmoffset = cf(0.18, -0.25, 0.9)*angles(95*deg, 0*deg, -5*deg)
gunData.rarmaimoffset = cf(0.3, -0.3, 0.6)*angles(103*deg, 0*deg, -16*deg)
gunData.rarmsprintoffset = cf(-0.05, -0.15, 0.84)*angles(95*deg, -1*deg, 4*deg)
gunData.rarmequip = cf(0.1, -0.3, 0.8)*angles(90*deg, 0*deg, 0*deg)
";

fn is_ident(k: &str) -> bool {
    let mut c = k.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_alphanumeric() || ch == '_')
}

// ------------------------------------------------------------------------------- writing
/// stat_lua._n: integers without a point, others to 10 significant digits.
fn n(x: f64) -> String {
    if x.is_infinite() {
        return if x > 0.0 { "math.huge".into() } else { "-math.huge".into() };
    }
    if x.is_finite() && x.fract() == 0.0 {
        if x == 0.0 {
            return "0".into();
        }
        return format!("{x:.0}");
    }
    py_g(x, 10)
}

fn angle(rad: f64) -> String {
    let d = crate::pyround::round(rad.to_degrees(), 2);
    format!("{}*deg", n(if d == 0.0 { 0.0 } else { d }))
}

fn is_func(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.contains_key("__func"))
}

fn key(k: &str) -> String {
    if let Some(r) = k.strip_prefix('#') {
        let d = r.strip_prefix('-').unwrap_or(r);
        if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
            return format!("[{r}]");
        }
    }
    if is_ident(k) { k.to_string() } else { format!("[{}]", lua(&Value::String(k.to_string()), 0)) }
}

fn scalar(v: &Value) -> bool {
    !v.is_array() && !v.is_object()
}

fn inline(v: &Value, ind: usize) -> String {
    if let Some(o) = v.as_object().filter(|o| !o.is_empty() && o.values().all(scalar)) {
        let mut keys: Vec<&String> = o.keys().collect();
        keys.sort_by(|a, b| (a.as_str() != "distance", a.as_str()).cmp(&(b.as_str() != "distance", b.as_str())));
        return format!("{{{}}}", keys.iter().map(|k| format!("{} = {}", key(k), lua(&o[*k], 0))).collect::<Vec<_>>().join("; "));
    }
    lua(v, ind)
}

fn rot_angles(x: f64, y: f64, z: f64) -> [f64; 12] {
    let (cx, sx, cy, sy, cz, sz) = (x.cos(), x.sin(), y.cos(), y.sin(), z.cos(), z.sin());
    [0.0, 0.0, 0.0, cy * cz, -cy * sz, sy, cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy,
     sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy]
}

/// stat_lua._lua: a value as Lua text.
fn lua(v: &Value, ind: usize) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::String(s) if s == "__nil" => "nil".into(),
        Value::Bool(b) => (if *b { "true" } else { "false" }).into(),
        Value::Number(x) => n(x.as_f64().unwrap_or(0.0)),
        Value::String(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")),
        Value::Array(a) => {
            if a.iter().all(scalar) {
                return format!("{{{}}}", a.iter().map(|x| lua(x, 0)).collect::<Vec<_>>().join(", "));
            }
            let pad = "\t".repeat(ind + 1);
            format!("{{\n{}{}}}", a.iter().map(|x| format!("{pad}{};\n", inline(x, ind + 1))).collect::<String>(), "\t".repeat(ind))
        }
        Value::Object(o) => {
            if o.is_empty() || o.get("__empty").is_some_and(crate::value::jtruthy) {
                return "{}".into();
            }
            if let Some(c) = o.get("__cf").and_then(Value::as_array) {
                let c: Vec<f64> = c.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
                if c.len() == 12 {
                    let (r00, r01, r02, r12, r22) = (c[3], c[4], c[5], c[8], c[11]);
                    let (rx, ry, rz) = ((-r12).atan2(r22), r02.clamp(-1.0, 1.0).asin(), (-r01).atan2(r00));
                    let back = rot_angles(rx, ry, rz);
                    let worst = back[3..].iter().zip(&c[3..]).map(|(p, q)| (p - q).abs()).fold(0.0, f64::max);
                    if worst > 1e-3 {
                        return format!("cf({})", c.iter().map(|x| n(*x)).collect::<Vec<_>>().join(", "));
                    }
                    return format!("cf({}, {}, {})*angles({}, {}, {})", n(c[0]), n(c[1]), n(c[2]), angle(rx), angle(ry), angle(rz));
                }
            }
            for (k, f) in [("__v3", "v3"), ("__v2", "v2"), ("__c3", "Color3.new")] {
                if let Some(a) = o.get(k).and_then(Value::as_array) {
                    let parts: Vec<String> = a.iter().map(|x| n(crate::pyround::round(x.as_f64().unwrap_or(0.0), 6))).collect();
                    return format!("{f}({})", parts.join(", "));
                }
            }
            let pad = "\t".repeat(ind + 1);
            let body: String = o.iter().filter(|(_, x)| !is_func(x)).map(|(k, x)| format!("{pad}{} = {};\n", key(k), lua(x, ind + 1))).collect();
            format!("{{\n{body}{}}}", "\t".repeat(ind))
        }
    }
}

/// stat_lua.to_lua: the gun's stats (with its edits, before attachments) as text, and the names
/// of the values in it that only stand in for the gun's own.
pub fn to_lua(gd: &GameData, edit: Option<&Map<String, Value>>, weapon: &str, extra: Option<&Value>) -> (String, Vec<String>) {
    let raw = &gd.raw_weapons[weapon];
    let empty = Map::new();
    let data = raw.get("data").and_then(Value::as_object).unwrap_or(&empty);
    let mut known = raw.get("editor").and_then(Value::as_object).cloned().unwrap_or_default();
    if let Some(Value::Object(x)) = extra {
        for (k, v) in x {
            if is_ident(k) && !data.contains_key(k) && stat_def(k).is_none() {
                known.insert(k.clone(), v.clone());
            }
        }
    }
    let (stand_in, _, _) = from_lua(STAND_IN);
    let fill: Vec<(String, Value)> = stand_in.into_iter().filter(|(k, _)| !known.contains_key(k)).collect();
    let mut vals = data.clone();
    for (k, v) in &fill {
        vals.insert(k.clone(), v.clone());
    }
    for (k, v) in &known {
        vals.insert(k.clone(), v.clone());
    }
    for (k, v) in edit.into_iter().flatten() {
        if !k.starts_with('@') {
            vals.insert(k.clone(), v.clone());
        }
    }
    let order: Vec<&str> = ORDER.split_whitespace().collect();
    let mut keys: Vec<&String> = order.iter().filter_map(|k| vals.get_key_value(*k).map(|x| x.0)).collect();
    let mut rest: Vec<&String> = vals.keys().filter(|k| !order.contains(&k.as_str())).collect();
    rest.sort();
    keys.extend(rest);
    let text: Vec<String> = keys
        .into_iter()
        .filter(|k| !NOT_STATS.contains(&k.as_str()) && !vals[k.as_str()].is_null() && !is_func(&vals[k.as_str()]))
        .map(|k| format!("gunData.{k} = {}", lua(&vals[k.as_str()], 0)))
        .collect();
    (text.join("\n") + "\n", fill.into_iter().map(|x| x.0).collect())
}

// ------------------------------------------------------------------------------- reading
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Str(String),
    Num(String),
    Name(String),
    Op(String),
    End,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let t: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| t.get(i + k) == Some(&c));
    let find_close = |from: usize| -> Option<usize> { (from..t.len().saturating_sub(1)).find(|&j| t[j] == ']' && t[j + 1] == ']') };
    while i < t.len() {
        let c = t[i];
        if c.is_whitespace() {
            while i < t.len() && t[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        if starts(i, "--[[")
            && let Some(j) = find_close(i + 4)
        {
            i = j + 2;
            continue;
        }
        if starts(i, "--") {
            while i < t.len() && t[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // strings
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            let mut ok = false;
            while j < t.len() {
                if t[j] == '\\' {
                    if j + 1 < t.len() && t[j + 1] != '\n' {
                        j += 2;
                        continue;
                    }
                    break;
                }
                if t[j] == '\n' {
                    break;
                }
                if t[j] == c {
                    ok = true;
                    break;
                }
                j += 1;
            }
            if ok {
                out.push(Tok::Str(t[i..=j].iter().collect()));
                i = j + 1;
                continue;
            }
        }
        if starts(i, "[[")
            && let Some(j) = find_close(i + 2)
        {
            out.push(Tok::Str(t[i..j + 2].iter().collect()));
            i = j + 2;
            continue;
        }
        // numbers: hex, or \d+\.?\d* / \.\d+ with an exponent
        if c == '0' && matches!(t.get(i + 1), Some('x') | Some('X')) && t.get(i + 2).is_some_and(char::is_ascii_hexdigit) {
            let mut j = i + 2;
            while j < t.len() && t[j].is_ascii_hexdigit() {
                j += 1;
            }
            out.push(Tok::Num(t[i..j].iter().collect()));
            i = j;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && t.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let mut j = i;
            if c.is_ascii_digit() {
                while j < t.len() && t[j].is_ascii_digit() {
                    j += 1;
                }
                if t.get(j) == Some(&'.') {
                    j += 1;
                    while j < t.len() && t[j].is_ascii_digit() {
                        j += 1;
                    }
                }
            } else {
                j += 1;
                while j < t.len() && t[j].is_ascii_digit() {
                    j += 1;
                }
            }
            if matches!(t.get(j), Some('e') | Some('E')) {
                let mut k = j + 1;
                if matches!(t.get(k), Some('+') | Some('-')) {
                    k += 1;
                }
                let e0 = k;
                while k < t.len() && t[k].is_ascii_digit() {
                    k += 1;
                }
                if k > e0 {
                    j = k;
                }
            }
            out.push(Tok::Num(t[i..j].iter().collect()));
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut j = i + 1;
            while j < t.len() && (t[j].is_alphanumeric() || t[j] == '_') {
                j += 1;
            }
            out.push(Tok::Name(t[i..j].iter().collect()));
            i = j;
            continue;
        }
        let op = ["...", "..", "==", "~=", "<=", ">="].into_iter().find(|o| starts(i, o));
        match op {
            Some(o) => {
                out.push(Tok::Op(o.to_string()));
                i += o.chars().count();
            }
            None => {
                out.push(Tok::Op(c.to_string()));
                i += 1;
            }
        }
    }
    out.extend([Tok::End, Tok::End, Tok::End, Tok::End]);
    out
}

/// A value while reading: Python's int / float, CFrames apart from lists.
#[derive(Clone, Debug)]
enum Rv {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Cf(Vec<f64>),
    List(Vec<Rv>),
    Dict(Vec<(String, Rv)>),
}

#[derive(Debug)]
struct Bad;

impl Rv {
    fn num(&self) -> Result<f64, Bad> {
        match self {
            Rv::Int(i) => Ok(*i as f64),
            Rv::Float(x) => Ok(*x),
            _ => Err(Bad),
        }
    }

    /// stat_lua._json: CFrames to {"__cf": [...]} rounded to 5 places (as floats)
    fn to_json(&self) -> Value {
        match self {
            Rv::Nil => Value::Null,
            Rv::Bool(b) => json!(b),
            Rv::Int(i) => json!(i),
            Rv::Float(x) => json!(x),
            Rv::Str(s) => json!(s),
            Rv::Cf(c) => json!({"__cf": c.iter().map(|x| crate::pyround::round(*x, 5) + 0.0).collect::<Vec<_>>()}),
            Rv::List(a) => Value::Array(a.iter().map(Rv::to_json).collect()),
            Rv::Dict(d) => {
                let mut m = Map::new();
                for (k, v) in d {
                    m.insert(k.clone(), v.to_json());
                }
                Value::Object(m)
            }
        }
    }
}

fn arith(a: &Rv, b: &Rv, op: char) -> Result<Rv, Bad> {
    if let (Rv::Int(x), Rv::Int(y)) = (a, b) {
        let r = match op {
            '+' => x.checked_add(*y),
            '-' => x.checked_sub(*y),
            '*' => x.checked_mul(*y),
            _ => None,
        };
        if let Some(r) = r {
            return Ok(Rv::Int(r));
        }
    }
    let (x, y) = (a.num()?, b.num()?);
    Ok(Rv::Float(match op {
        '+' => x + y,
        '-' => x - y,
        '*' => x * y,
        _ => x / y,
    }))
}

fn cf_mul(a: &[f64], b: &[f64]) -> Vec<f64> {
    let (ra, rb) = (&a[3..], &b[3..]);
    let mut out: Vec<f64> = (0..3).map(|i| a[i] + (0..3).map(|k| ra[3 * i + k] * b[k]).sum::<f64>()).collect();
    for i in 0..3 {
        for j in 0..3 {
            out.push((0..3).map(|k| ra[3 * i + k] * rb[3 * k + j]).sum());
        }
    }
    out
}

struct Reader {
    t: Vec<Tok>,
    i: usize,
    depth: usize,
}

impl Reader {
    fn peek(&self, v: &str) -> bool {
        matches!(&self.t[self.i], Tok::Op(s) | Tok::Name(s) if s == v)
    }

    fn take(&mut self, v: &str) -> Result<(), Bad> {
        if !self.peek(v) {
            return Err(Bad);
        }
        self.i += 1;
        Ok(())
    }

    fn expr(&mut self) -> Result<Rv, Bad> {
        self.depth += 1;
        if self.depth > 180 {
            return Err(Bad); // Python's recursion limit
        }
        let mut a = self.term()?;
        while self.peek("+") || self.peek("-") {
            let op = if self.peek("+") { '+' } else { '-' };
            self.i += 1;
            let b = self.term()?;
            a = match (&a, &b) {
                (Rv::Cf(c), Rv::Dict(d)) if d.iter().any(|x| x.0 == "__v3") => {
                    let v3 = &d.iter().find(|x| x.0 == "__v3").unwrap().1;
                    let Rv::List(v) = v3 else { return Err(Bad) };
                    let mut c = c.clone();
                    for k in 0..3 {
                        let x = v.get(k).ok_or(Bad)?.num()?;
                        c[k] = if op == '+' { c[k] + x } else { c[k] - x };
                    }
                    Rv::Cf(c)
                }
                _ => arith(&a, &b, op)?,
            };
        }
        self.depth -= 1;
        Ok(a)
    }

    fn term(&mut self) -> Result<Rv, Bad> {
        let mut a = self.unary()?;
        while self.peek("*") || self.peek("/") {
            let op = if self.peek("*") { '*' } else { '/' };
            self.i += 1;
            let b = self.unary()?;
            a = match (&a, &b, op) {
                (Rv::Cf(x), Rv::Cf(y), '*') => Rv::Cf(cf_mul(x, y)),
                (_, _, '*') => arith(&a, &b, '*')?,
                _ => {
                    a.num()?;
                    if b.num()? == 0.0 {
                        return Err(Bad);
                    }
                    arith(&a, &b, '/')?
                }
            };
        }
        Ok(a)
    }

    fn unary(&mut self) -> Result<Rv, Bad> {
        if self.peek("-") {
            self.i += 1;
            return match self.unary()? {
                Rv::Int(i) => i.checked_neg().map(Rv::Int).ok_or(Bad),
                Rv::Float(x) => Ok(Rv::Float(-x)),
                _ => Err(Bad),
            };
        }
        self.atom()
    }

    fn args(&mut self) -> Result<Vec<Rv>, Bad> {
        self.take("(")?;
        let mut out = vec![];
        while !self.peek(")") {
            if matches!(self.t[self.i], Tok::End) {
                return Err(Bad);
            }
            out.push(self.expr()?);
            if !self.peek(")") {
                self.take(",")?;
            }
        }
        self.take(")")?;
        Ok(out)
    }

    fn atom_inner(&mut self) -> Result<Rv, Bad> {
        let tok = self.t[self.i].clone();
        match tok {
            Tok::Num(v) => {
                self.i += 1;
                if v.starts_with("0x") || v.starts_with("0X") {
                    return i64::from_str_radix(&v[2..], 16).map(Rv::Int).map_err(|_| Bad);
                }
                if v.chars().all(|c| c.is_ascii_digit()) {
                    return Ok(v.parse::<i64>().map(Rv::Int).unwrap_or_else(|_| Rv::Float(v.parse().unwrap_or(f64::INFINITY))));
                }
                v.parse::<f64>().map(Rv::Float).map_err(|_| Bad)
            }
            Tok::Str(v) => {
                self.i += 1;
                if v.starts_with('[') {
                    let c: Vec<char> = v.chars().collect();
                    return Ok(Rv::Str(c[2..c.len() - 2].iter().collect()));
                }
                let c: Vec<char> = v.chars().collect();
                let inner = &c[1..c.len() - 1];
                let mut s = String::new();
                let mut k = 0;
                while k < inner.len() {
                    if inner[k] == '\\' && k + 1 < inner.len() && inner[k + 1] != '\n' {
                        s.push(match inner[k + 1] {
                            'n' => '\n',
                            't' => '\t',
                            o => o,
                        });
                        k += 2;
                    } else {
                        s.push(inner[k]);
                        k += 1;
                    }
                }
                Ok(Rv::Str(s))
            }
            Tok::Op(o) if o == "(" => {
                self.i += 1;
                let a = self.expr()?;
                self.take(")")?;
                Ok(a)
            }
            Tok::Op(o) if o == "{" => self.table(),
            Tok::Name(mut v) => {
                self.i += 1;
                while self.peek(".") && matches!(self.t[self.i + 1], Tok::Name(_)) {
                    if let Tok::Name(nx) = &self.t[self.i + 1] {
                        v = format!("{v}.{nx}");
                    }
                    self.i += 2;
                }
                if !self.peek("(") {
                    return match v.as_str() {
                        "deg" => Ok(Rv::Float(std::f64::consts::PI / 180.0)),
                        "pi" | "math.pi" => Ok(Rv::Float(std::f64::consts::PI)),
                        "math.huge" | "huge" => Ok(Rv::Float(f64::INFINITY)),
                        "true" => Ok(Rv::Bool(true)),
                        "false" => Ok(Rv::Bool(false)),
                        "nil" => Ok(Rv::Nil),
                        "CFrame.identity" => Ok(Rv::Cf(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])),
                        _ => Err(Bad),
                    };
                }
                let a = self.args()?;
                if v == "math.rad" && a.len() == 1 {
                    return Ok(Rv::Float(a[0].num()?.to_radians()));
                }
                let a: Vec<f64> = a.iter().map(Rv::num).collect::<Result<_, _>>()?;
                // ints stay ints for v3 / v2 / Color3 (Python keeps them)
                if (v == "cf" || v == "CFrame.new") && (a.len() == 12 || a.len() == 0 || a.len() == 3) {
                    if a.len() == 12 {
                        return Ok(Rv::Cf(a));
                    }
                    let mut c = if a.is_empty() { vec![0.0, 0.0, 0.0] } else { a.clone() };
                    c.extend([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
                    return Ok(Rv::Cf(c));
                }
                if ["angles", "CFrame.Angles", "CFrame.fromEulerAnglesXYZ", "CFrame.fromEulerAngles"].contains(&v.as_str()) && a.len() == 3 {
                    return Ok(Rv::Cf(rot_angles(a[0], a[1], a[2]).to_vec()));
                }
                Err(Bad)
            }
            _ => Err(Bad),
        }
    }

    fn table(&mut self) -> Result<Rv, Bad> {
        self.take("{")?;
        let mut arr: Vec<Rv> = vec![];
        let mut keyed: Vec<(String, Rv)> = vec![];
        let put = |keyed: &mut Vec<(String, Rv)>, k: String, v: Rv| match keyed.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 = v,
            None => keyed.push((k, v)),
        };
        while !self.peek("}") {
            if matches!(self.t[self.i], Tok::End) {
                return Err(Bad);
            }
            if self.peek("[") {
                self.i += 1;
                let k = self.expr()?;
                self.take("]")?;
                self.take("=")?;
                let v = self.expr()?;
                let ks = match &k {
                    Rv::Int(i) => format!("#{i}"),
                    Rv::Float(x) if x.is_finite() => format!("#{}", x.trunc() as i64),
                    Rv::Float(_) => return Err(Bad),
                    Rv::Str(s) => s.clone(),
                    Rv::Bool(b) => (if *b { "True" } else { "False" }).into(),
                    Rv::Nil => "None".into(),
                    _ => return Err(Bad),
                };
                put(&mut keyed, ks, v);
            } else if let (Tok::Name(k), Tok::Op(eq)) = (&self.t[self.i], &self.t[self.i + 1])
                && eq == "="
            {
                let k = k.clone();
                self.i += 2;
                let v = self.expr()?;
                put(&mut keyed, k, v);
            } else {
                arr.push(self.expr()?);
            }
            if !self.peek("}") {
                if !(self.peek(",") || self.peek(";")) {
                    return Err(Bad);
                }
                self.i += 1;
            }
        }
        self.take("}")?;
        if keyed.is_empty() {
            return Ok(if arr.is_empty() { Rv::Dict(vec![("__empty".into(), Rv::Bool(true))]) } else { Rv::List(arr) });
        }
        let mut all: Vec<(String, Rv)> = arr.into_iter().enumerate().map(|(i, v)| (format!("#{}", i + 1), v)).collect();
        for (k, v) in keyed {
            put(&mut all, k, v);
        }
        let n = all.len();
        let mut seq = true;
        for i in 1..=n {
            if !all.iter().any(|x| x.0 == format!("#{i}")) {
                seq = false;
                break;
            }
        }
        if seq {
            let mut out = vec![];
            for i in 1..=n {
                out.push(all.iter().find(|x| x.0 == format!("#{i}")).unwrap().1.clone());
            }
            return Ok(Rv::List(out));
        }
        Ok(Rv::Dict(all))
    }
}

/// v3(...) and friends need the Python ints kept: handled here, before `atom` turns them to floats.
fn vec_call(r: &mut Reader) -> Option<Result<Rv, Bad>> {
    let Tok::Name(v) = r.t[r.i].clone() else { return None };
    let names: [(&[&str], &str, usize); 3] =
        [(&["v3", "Vector3.new"], "__v3", 3), (&["v2", "Vector2.new"], "__v2", 2), (&["Color3.new"], "__c3", 3)];
    // dotted name
    let mut name = v.clone();
    let mut j = r.i + 1;
    while matches!(&r.t[j], Tok::Op(o) if o == ".") && matches!(r.t[j + 1], Tok::Name(_)) {
        if let Tok::Name(nx) = &r.t[j + 1] {
            name = format!("{name}.{nx}");
        }
        j += 2;
    }
    if !matches!(&r.t[j], Tok::Op(o) if o == "(") {
        return None;
    }
    let fromrgb = name == "Color3.fromRGB" || name == "rgb";
    let hit = names.iter().find(|(ns, _, _)| ns.contains(&name.as_str()));
    if hit.is_none() && !fromrgb {
        return None;
    }
    r.i = j;
    Some((|| {
        let a = r.args()?;
        for x in &a {
            x.num()?;
        }
        if fromrgb {
            if a.len() == 3 {
                return Ok(Rv::Dict(vec![("__c3".into(), Rv::List(a.iter().map(|x| Rv::Float(x.num().unwrap() / 255.0)).collect()))]));
            }
            return Err(Bad);
        }
        let (_, key, n) = hit.unwrap();
        if a.len() > *n {
            return Err(Bad);
        }
        let mut a = a;
        while a.len() < *n {
            a.push(Rv::Int(0));
        }
        Ok(Rv::Dict(vec![(key.to_string(), Rv::List(a))]))
    })())
}

impl Reader {
    fn atom(&mut self) -> Result<Rv, Bad> {
        if let Some(r) = vec_call(self) {
            return r;
        }
        self.atom_inner()
    }
}

/// stat_lua.from_lua: {stat: value}, names that couldn't be read, and whether recoil was in there.
pub fn from_lua(text: &str) -> (Vec<(String, Value)>, Vec<String>, bool) {
    let text: String = text.chars().take(400000).collect();
    let mut r = Reader { t: tokenize(&text), i: 0, depth: 0 };
    let mut out: Vec<(String, Value)> = vec![];
    let (mut bad, mut recoil) = (vec![], false);
    while !matches!(r.t[r.i], Tok::End) {
        let mut name = None;
        let mut at = 0;
        if matches!(&r.t[r.i], Tok::Name(g) if g == "gunData") {
            if matches!(&r.t[r.i + 1], Tok::Op(o) if o == ".")
                && let Tok::Name(nm) = &r.t[r.i + 2]
            {
                name = Some(nm.clone());
                at = r.i + 3;
            } else if matches!(&r.t[r.i + 1], Tok::Op(o) if o == "[")
                && let Tok::Str(s) = &r.t[r.i + 2]
                && matches!(&r.t[r.i + 3], Tok::Op(o) if o == "]")
            {
                let c: Vec<char> = s.chars().collect();
                name = Some(c[1..c.len() - 1].iter().collect());
                at = r.i + 4;
            }
        }
        if name.as_deref() == Some("recoil") {
            recoil = true;
        }
        let ok = name.as_deref().is_some_and(|n| n != "recoil") && matches!(&r.t[at], Tok::Op(o) if o == "=");
        if !ok {
            r.i += 1;
            continue;
        }
        let name = name.unwrap();
        r.i = at + 1;
        r.depth = 0;
        match r.expr() {
            Ok(v) => match out.iter_mut().find(|x| x.0 == name) {
                Some(x) => x.1 = v.to_json(),
                None => out.push((name, v.to_json())),
            },
            Err(Bad) => bad.push(name),
        }
    }
    (out, bad, recoil)
}

/// stat_lua._same: equal but for how the text rounds (angles to a hundredth of a degree).
fn same(a: &Value, b: &Value, tol: f64) -> bool {
    if is_bool(a) || is_bool(b) {
        return a == b;
    }
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return (x - y).abs() <= tol * 1f64.max(x.abs());
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.keys().all(|k| y.contains_key(k))
                && x.iter().all(|(k, v)| same(v, &y[k], if ["__cf", "__v3", "__c3"].contains(&k.as_str()) { 5e-4 } else { tol }))
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q, tol)),
        _ => a == b,
    }
}

/// A non-finite number read from the text (math.huge): JSON can't hold it; Python's checks of
/// it give these.
fn nonfinite_error(kind: Option<&str>) -> String {
    match kind {
        Some("text") => "it has to be text",
        Some("bool") => "it's on or off",
        Some("list") => "it has to be a list of values",
        Some("modes") => "it needs 1 to 8 fire modes",
        Some("graph") => "it needs 1 to 30 points",
        None => "it has to look like the game's value",
        _ => "it has to be a number",
    }
    .into()
}

/// stat_lua.read: text -> what it sets, what's the game's own, what RecoilSim doesn't use...
pub fn read(gd: &GameData, weapon: &str, text: &str) -> Result<Value, String> {
    let (vals, unread, recoil) = from_lua_keep(text);
    if vals.is_empty() && unread.is_empty() {
        return Err(format!("no gunData.<stat> = ... lines found{}", if recoil { " (recoil goes in the Recoil tab)" } else { "" }));
    }
    let empty = Map::new();
    let data = gd.raw_weapons[weapon].get("data").and_then(Value::as_object).unwrap_or(&empty);
    let (mut set, mut same_l, mut ignored, mut extra) = (Map::new(), vec![], vec![], Map::new());
    let mut bad: Vec<String> = unread.iter().map(|n| format!("{n}: couldn't be read")).collect();
    for (k, (v, nonfinite)) in vals {
        if !editable(gd, weapon, &k) {
            ignored.push(k.clone());
            if !NOT_STATS.contains(&k.as_str()) && !v.is_null() {
                extra.insert(k, v);
            }
            continue;
        }
        let game = data.get(&k).cloned().unwrap_or(Value::Null);
        // math.huge against a number: Python's tolerance (inf <= inf) calls it the same
        let inf_same = nonfinite.is_some_and(|x| !x.is_nan()) && num(&game).is_some();
        if inf_same
            || (nonfinite.is_none() && same(&v, &game, 1e-6))
            || (v.is_null() && game.is_null() && nonfinite.is_none())
            || (game.as_array().is_some_and(Vec::is_empty) && v == json!({"__empty": true}))
        {
            same_l.push(k);
            continue;
        }
        if nonfinite.is_some() {
            bad.push(format!("{k}: {}", if k.starts_with('@') { "it has to be a number".to_string() } else { nonfinite_error(stat_def(&k).map(|s| s.2)) }));
            continue;
        }
        match clean(&k, &v, &game) {
            Ok(c) => {
                set.insert(k, c);
            }
            Err(e) => bad.push(format!("{k}: {e}")),
        }
    }
    Ok(json!({"set": set, "same": same_l, "ignored": ignored, "extra": extra, "bad": bad, "recoil": recoil}))
}

/// from_lua, remembering which values were a bare non-finite number.
fn from_lua_keep(text: &str) -> (Vec<(String, (Value, Option<f64>))>, Vec<String>, bool) {
    let text: String = text.chars().take(400000).collect();
    let mut r = Reader { t: tokenize(&text), i: 0, depth: 0 };
    let mut out: Vec<(String, (Value, Option<f64>))> = vec![];
    let (mut bad, mut recoil) = (vec![], false);
    while !matches!(r.t[r.i], Tok::End) {
        let mut name = None;
        let mut at = 0;
        if matches!(&r.t[r.i], Tok::Name(g) if g == "gunData") {
            if matches!(&r.t[r.i + 1], Tok::Op(o) if o == ".")
                && let Tok::Name(nm) = &r.t[r.i + 2]
            {
                name = Some(nm.clone());
                at = r.i + 3;
            } else if matches!(&r.t[r.i + 1], Tok::Op(o) if o == "[")
                && let Tok::Str(s) = &r.t[r.i + 2]
                && matches!(&r.t[r.i + 3], Tok::Op(o) if o == "]")
            {
                let c: Vec<char> = s.chars().collect();
                name = Some(c[1..c.len() - 1].iter().collect());
                at = r.i + 4;
            }
        }
        if name.as_deref() == Some("recoil") {
            recoil = true;
        }
        let ok = name.as_deref().is_some_and(|n| n != "recoil") && matches!(&r.t[at], Tok::Op(o) if o == "=");
        if !ok {
            r.i += 1;
            continue;
        }
        let name = name.unwrap();
        r.i = at + 1;
        r.depth = 0;
        match r.expr() {
            Ok(v) => {
                let nf = match &v {
                    Rv::Float(x) if !x.is_finite() => Some(*x),
                    _ => None,
                };
                let item = (v.to_json(), nf);
                match out.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 = item,
                    None => out.push((name, item)),
                }
            }
            Err(Bad) => bad.push(name),
        }
    }
    (out, bad, recoil)
}

/// stat_lua.blank: an edit that empties the gun (numbers as low as the simulator takes them,
/// multipliers 1, everything optional off).
pub fn blank(gd: &GameData, weapon: &str) -> Map<String, Value> {
    let empty = Map::new();
    let data = gd.raw_weapons[weapon].get("data").and_then(Value::as_object).unwrap_or(&empty);
    let mut out = Map::new();
    for (k, _label, kind, _d, group) in STATS {
        let Some(v) = data.get(*k).filter(|v| !v.is_null()) else { continue };
        if *group == OTHER {
            continue;
        }
        let low = limits(k).map_or(json!(0), |l| if l.0.fract() == 0.0 { json!(l.0 as i64) } else { json!(l.0) });
        let mut new = match *kind {
            "graph" => json!([{"damage": 0, "distance": 0}]),
            "modes" => json!([true]),
            "rates" | "num" => low,
            "mult" => json!(1),
            "text" => json!(""),
            "bool" => json!(false),
            "sec" => json!(0),
            _ => Value::Null, // list, rpm
        };
        if ["pelletcount", "spread", "centerspread", "xbias", "ybias", "autoburst"].contains(k) || k.starts_with("heatfirerate") {
            new = Value::Null;
        }
        if *k == "chamber" {
            new = if v.is_boolean() { json!(false) } else { json!(0) };
        }
        let Ok(new) = clean(k, &new, v) else { continue };
        if !py_eq(&new, v) || is_bool(&new) != is_bool(v) {
            out.insert(k.to_string(), new);
        }
    }
    out
}
