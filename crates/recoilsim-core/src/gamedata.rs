//! Loads the exported game data and compiles a gun + attachments into the stats the simulator
//! needs, as recoilsim/gamedata.py does (ContentUtils.compileWeaponData).

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::models::{ModelLibrary, Pose, fire_pose};
use crate::modifiers::compile_modifiers;
use crate::recoil::Recoil;
use crate::value::{Key, Lv, Table, from_json, jtruthy, to_plain};

pub const SLOTS: [&str; 5] = ["Optics", "Barrel", "Underbarrel", "Other", "Ammo"];

/// The game's loadout class order (gamedata.CLASS_ORDER).
pub const CLASS_ORDER: [&str; 12] = [
    "ASSAULT RIFLE",
    "BATTLE RIFLE",
    "CARBINE",
    "SHOTGUN",
    "PDW",
    "DMR",
    "LMG",
    "SNIPER RIFLE",
    "PISTOLS",
    "MACHINE PISTOLS",
    "REVOLVERS",
    "OTHER",
];

pub fn class_index(cls: &str) -> usize {
    CLASS_ORDER.iter().position(|c| *c == cls).unwrap_or(CLASS_ORDER.len())
}

pub fn lua_round(x: f64) -> f64 {
    if x >= 0.0 { (x + 0.5).floor() } else { -(-x + 0.5).floor() }
}

/// Attachments as (slot, name), in slot order, empty names left out.
pub type Atts = Vec<(String, String)>;

pub fn att_of<'a>(atts: &'a Atts, slot: &str) -> Option<&'a str> {
    atts.iter().find(|(s, _)| s == slot).map(|(_, a)| a.as_str()).filter(|a| !a.is_empty())
}

/// From a JSON object {slot: name}: non-empty names, slot order.
pub fn atts_from_json(v: Option<&Value>) -> Atts {
    let mut out = Atts::new();
    if let Some(Value::Object(m)) = v {
        for (k, x) in m {
            if let Some(s) = x.as_str().filter(|s| !s.is_empty()) {
                out.push((k.clone(), s.to_string()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// One compiled setup (gamedata.WeaponConfig).
#[derive(Clone, Debug)]
pub struct Config {
    pub name: String,
    pub displayname: String,
    pub weapon_class: String,
    pub attachments: Atts,
    /// every compiled stat, as plain JSON (lua.to_plain)
    pub stats: Map<String, Value>,
    pub recoil: Recoil,
    pub anims: Map<String, Value>,
    /// where bullets leave the gun; None: from the camera
    pub pose: Option<PoseSet>,
}

#[derive(Clone, Debug, Default)]
pub struct PoseSet {
    pub hip: Option<Pose>,
    pub aim: Option<Pose>,
}

struct WeaponEntry {
    class: String,
    data: Lv,
    attachments: HashMap<String, Lv>,
    anims: Map<String, Value>,
}

struct AttEntry {
    mods: Lv,
}

pub struct GameData {
    pub meta: Value,
    pub raw_weapons: Map<String, Value>,
    pub raw_attachments: Map<String, Value>,
    unlock: Value,
    weapons: HashMap<String, Rc<WeaponEntry>>,
    atts: HashMap<String, Option<Rc<AttEntry>>>,
    cache: HashMap<(String, Atts), Rc<Config>>,
    base_stats: HashMap<String, Rc<Config>>,
    pub models: Option<ModelLibrary>,
    /// edited guns (the Recoil and Gun stats tabs, worked out by the Python side): their own
    /// data and animations instead of the game's
    edits: HashMap<String, (Lv, Map<String, Value>)>,
    /// compile without working out where shots leave the gun (killprofiles: only some setups need
    /// it); the setups compiled meanwhile are dropped when it's turned off (clear_cache)
    pub skip_pose: bool,
    /// batch::default_exclude_map, worked out once (it reads only the game's own data)
    pub exclude_map: std::cell::OnceCell<Map<String, Value>>,
}

impl GameData {
    pub fn from_json(raw: Value, models: Option<Value>) -> Result<GameData, String> {
        let Value::Object(mut raw) = raw else { return Err("game data isn't an object".into()) };
        let take_map = |raw: &mut Map<String, Value>, k: &str| match raw.remove(k) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let raw_weapons = take_map(&mut raw, "weapons");
        let raw_attachments = take_map(&mut raw, "attachments");
        let unlock = raw.remove("unlock").unwrap_or(Value::Null);
        let mut meta = Map::new();
        for k in ["version", "exportedAt", "source"] {
            meta.insert(k.into(), raw.get(k).cloned().unwrap_or(Value::Null));
        }
        Ok(GameData {
            meta: Value::Object(meta),
            raw_weapons,
            raw_attachments,
            unlock,
            weapons: HashMap::new(),
            atts: HashMap::new(),
            cache: HashMap::new(),
            base_stats: HashMap::new(),
            models: models.map(ModelLibrary::new),
            edits: HashMap::new(),
            skip_pose: false,
            exclude_map: std::cell::OnceCell::new(),
        })
    }

    pub fn weapon_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.raw_weapons.keys().cloned().collect();
        v.sort();
        v
    }

    pub fn has_weapon(&self, w: &str) -> bool {
        self.raw_weapons.contains_key(w)
    }

    fn weapon_entry(&mut self, name: &str) -> Option<Rc<WeaponEntry>> {
        if let Some(e) = self.weapons.get(name) {
            return Some(e.clone());
        }
        let w = self.raw_weapons.get(name)?;
        let mut attachments = HashMap::new();
        if let Some(Value::Object(m)) = w.get("attachments") {
            for (slot, v) in m {
                attachments.insert(slot.clone(), if v.is_object() { from_json(v) } else { Lv::Tab(Table::new()) });
            }
        }
        let e = Rc::new(WeaponEntry {
            class: w.get("class").and_then(Value::as_str).unwrap_or("").to_string(),
            data: from_json(w.get("data").unwrap_or(&Value::Null)),
            attachments,
            anims: match w.get("anims") {
                Some(Value::Object(m)) => m.clone(),
                _ => Map::new(),
            },
        });
        self.weapons.insert(name.to_string(), e.clone());
        Some(e)
    }

    fn attachment_entry(&mut self, name: &str) -> Option<Rc<AttEntry>> {
        if let Some(e) = self.atts.get(name) {
            return e.clone();
        }
        let e = self.raw_attachments.get(name).map(|a| {
            let mods = a.get("mods").filter(|m| jtruthy(m)).map(from_json).unwrap_or(Lv::Tab(Table::new()));
            Rc::new(AttEntry { mods })
        });
        self.atts.insert(name.to_string(), e.clone());
        e
    }

    /// Edited guns: {weapon: (exporter-JSON data, animations)}; guns not listed use the game's.
    /// Drops the compiled setups of guns whose edit changed.
    pub fn set_edits(&mut self, edits: HashMap<String, (Value, Map<String, Value>)>) {
        let new: HashMap<String, (Lv, Map<String, Value>)> =
            edits.into_iter().map(|(w, (d, a))| (w, (from_json(&d), a))).collect();
        let changed: Vec<String> = self.edits.keys().chain(new.keys()).cloned().collect();
        self.edits = new;
        if !changed.is_empty() {
            self.cache.retain(|(w, _), _| !changed.contains(w));
            self.base_stats.retain(|w, _| !changed.contains(w));
        }
    }

    /// Forgets every compiled setup.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.base_stats.clear();
    }

    pub fn clear_edits(&mut self) {
        if !self.edits.is_empty() {
            self.set_edits(HashMap::new());
        }
    }

    // ------------------------------------------------------------------ unlocks & menus
    fn unlock_map(&self, k: &str) -> Option<&Map<String, Value>> {
        self.unlock.get(k).and_then(Value::as_object)
    }

    pub fn unlock_rank(&self, weapon: &str) -> Option<f64> {
        self.unlock_map("ranks").and_then(|m| m.get(weapon)).and_then(Value::as_f64)
    }

    /// The rank as the data has it (an integer or not), null when the gun isn't unlocked by rank.
    pub fn unlock_rank_raw(&self, weapon: &str) -> Value {
        self.unlock_map("ranks").and_then(|m| m.get(weapon)).cloned().unwrap_or(Value::Null)
    }

    /// Kills an attachment needs by default, as the data has it (null when not listed).
    pub fn att_kills_raw(&self, att: &str) -> Value {
        self.unlock_map("attKills").and_then(|m| m.get(att)).cloned().unwrap_or(Value::Null)
    }

    pub fn kill_req(&self, weapon: &str, slot: &str, att: &str) -> i64 {
        let over = self.unlock_map("over").and_then(|m| m.get(weapon)).and_then(|o| o.get(format!("{slot}|{att}")));
        let k = match over.and_then(Value::as_f64) {
            Some(k) => k,
            None => {
                let all_free = self.unlock.get("allFree").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == weapon));
                if all_free { 0.0 } else { self.unlock_map("attKills").and_then(|m| m.get(att)).and_then(Value::as_f64).unwrap_or(0.0) }
            }
        };
        (k as i64).max(0)
    }

    pub fn is_test_attachment(&self, weapon: &str, slot: &str, att: &str) -> bool {
        let key = format!("{slot}|{att}");
        self.unlock_map("test")
            .and_then(|m| m.get(weapon))
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(&key)))
    }

    pub fn is_test_weapon(&self, weapon: &str) -> bool {
        let d = &self.raw_weapons[weapon]["data"];
        d.get("supertest").is_some_and(jtruthy) || d.get("admin").is_some_and(jtruthy)
    }

    pub fn raw_displayname(&self, weapon: &str) -> String {
        self.raw_weapons[weapon]["data"]
            .get("displayname")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(weapon)
            .to_string()
    }

    pub fn weapon_class(&self, weapon: &str) -> String {
        self.raw_weapons[weapon].get("class").and_then(Value::as_str).unwrap_or("").to_string()
    }

    /// Menu order (gamedata.rank_key): normal guns by unlock rank, then test / admin guns.
    pub fn rank_key(&self, weapon: &str) -> (bool, bool, f64, String) {
        let r = self.unlock_rank(weapon);
        (self.is_test_weapon(weapon), r.is_none(), r.unwrap_or(0.0), self.raw_displayname(weapon))
    }

    pub fn cmp_rank(&self, a: &str, b: &str) -> std::cmp::Ordering {
        let (x, y) = (self.rank_key(a), self.rank_key(b));
        x.0.cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.partial_cmp(&y.2).unwrap_or(std::cmp::Ordering::Equal)).then(x.3.cmp(&y.3))
    }

    /// Attachment names a gun offers in a slot, in the data's order.
    pub fn slot_attachments(&self, weapon: &str, slot: &str) -> Vec<String> {
        match self.raw_weapons.get(weapon).and_then(|w| w.get("attachments")).and_then(|a| a.get(slot)) {
            Some(Value::Object(m)) => m.keys().cloned().collect(),
            _ => vec![],
        }
    }

    /// A slot's options in the game's loadout order (gamedata.attachment_options): by kills
    /// needed, then shown name; test-only ones last.
    pub fn attachment_order(&self, weapon: &str, slot: &str) -> Vec<String> {
        let Some(Value::Object(m)) = self.raw_weapons.get(weapon).and_then(|w| w.get("attachments")).and_then(|a| a.get(slot)) else {
            return vec![];
        };
        let mut opts: Vec<((bool, i64, String), String)> = m
            .iter()
            .map(|(name, set_entry)| {
                let nonempty = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
                let disp = nonempty(set_entry.get("displayname"))
                    .or_else(|| nonempty(self.raw_attachments.get(name).and_then(|a| a.get("displayname"))))
                    .unwrap_or_else(|| name.clone());
                ((self.is_test_attachment(weapon, slot, name), self.kill_req(weapon, slot, name), disp), name.clone())
            })
            .collect();
        opts.sort_by(|a, b| a.0.cmp(&b.0));
        opts.into_iter().map(|x| x.1).collect()
    }

    /// Every slot's options as the page lists them (gamedata.attachment_options): name, shown
    /// name, category, description, kills to unlock, test-only; in the game's loadout order.
    pub fn attachment_options(&self, weapon: &str) -> Map<String, Value> {
        let mut out = Map::new();
        for slot in SLOTS {
            let set = self.raw_weapons.get(weapon).and_then(|w| w.get("attachments")).and_then(|a| a.get(slot));
            let mut opts: Vec<((bool, i64, String), Value)> = vec![];
            if let Some(Value::Object(m)) = set {
                for (name, set_entry) in m {
                    let a = self.raw_attachments.get(name);
                    let field = |k: &str| a.and_then(|a| a.get(k)).filter(|v| jtruthy(v)).cloned();
                    let nonempty = |v: Option<&Value>| v.filter(|v| jtruthy(v)).cloned();
                    let disp = nonempty(set_entry.as_object().and_then(|o| o.get("displayname")))
                        .or_else(|| field("displayname"))
                        .unwrap_or_else(|| Value::String(name.clone()));
                    let (test, kills) = (self.is_test_attachment(weapon, slot, name), self.kill_req(weapon, slot, name));
                    let mut o = Map::new();
                    o.insert("name".into(), Value::String(name.clone()));
                    o.insert("displayname".into(), disp.clone());
                    o.insert("category".into(), field("category").unwrap_or_else(|| "Unlisted".into()));
                    o.insert("info".into(), field("info").unwrap_or_else(|| "".into()));
                    o.insert("kills".into(), kills.into());
                    o.insert("test".into(), test.into());
                    let key = (test, kills, disp.as_str().map(str::to_string).unwrap_or_else(|| disp.to_string()));
                    opts.push((key, Value::Object(o)));
                }
            }
            opts.sort_by(|a, b| a.0.cmp(&b.0));
            out.insert(slot.to_string(), Value::Array(opts.into_iter().map(|x| x.1).collect()));
        }
        out
    }

    /// Pairs of attachments the game doesn't allow together on a gun (gamedata.conflicts).
    pub fn conflicts(&self, weapon: &str) -> Vec<[String; 2]> {
        let Some(w) = self.raw_weapons.get(weapon) else { return vec![] };
        let have: std::collections::HashSet<&str> = SLOTS
            .iter()
            .filter_map(|s| w.get("attachments").and_then(|a| a.get(*s)).and_then(Value::as_object))
            .flat_map(|m| m.keys().map(String::as_str))
            .collect();
        let Some(Value::Array(c)) = w.get("data").and_then(|d| d.get("attachmentConflict")) else { return vec![] };
        c.iter()
            .filter_map(|p| {
                let a = p.as_array()?;
                if a.len() != 2 {
                    return None;
                }
                let (x, y) = (a[0].as_str()?, a[1].as_str()?);
                (have.contains(x) && have.contains(y)).then(|| [x.to_string(), y.to_string()])
            })
            .collect()
    }

    // ------------------------------------------------------------------ compile
    /// The bare gun's stats (optimizer._base_stats).
    pub fn base(&mut self, weapon: &str) -> Option<Rc<Config>> {
        if let Some(c) = self.base_stats.get(weapon) {
            return Some(c.clone());
        }
        let c = self.compile(weapon, &Atts::new())?;
        self.base_stats.insert(weapon.to_string(), c.clone());
        Some(c)
    }

    pub fn compile(&mut self, weapon: &str, attachments: &Atts) -> Option<Rc<Config>> {
        let mut atts: Atts = attachments.iter().filter(|(_, a)| !a.is_empty()).cloned().collect();
        atts.sort_by(|a, b| a.0.cmp(&b.0));
        let key = (weapon.to_string(), atts.clone());
        if let Some(c) = self.cache.get(&key) {
            return Some(c.clone());
        }
        let entry = self.weapon_entry(weapon)?;
        let (base, anims) = match self.edits.get(weapon) {
            Some((d, a)) => (d.clone(), a.clone()),
            None => (entry.data.clone(), entry.anims.clone()),
        };

        let mut mods: Vec<(String, Table)> = vec![];
        let bucket = |mods: &mut Vec<(String, Table)>, k: &str| -> usize {
            match mods.iter().position(|(m, _)| m == k) {
                Some(i) => i,
                None => {
                    mods.push((k.to_string(), Table::new()));
                    mods.len() - 1
                }
            }
        };
        // 1) global attachment modifiers, in slot order
        for slot in SLOTS {
            let Some(att) = att_of(&atts, slot) else { continue };
            let offered = entry.attachments.get(slot).and_then(Lv::tab).is_some_and(|t| t.contains(&Key::s(att)));
            if !offered {
                continue;
            }
            let Some(adata) = self.attachment_entry(att) else { continue };
            let Some(mt) = adata.mods.tab() else { continue };
            for (mtype, lst) in mt.pairs() {
                let Lv::Tab(lst) = lst else { continue };
                let b = bucket(&mut mods, &mtype.to_str());
                for (_, m) in lst.pairs() {
                    let mut m = m.clone();
                    if let Lv::Tab(mm) = &mut m {
                        let is_alt = matches!(mm.g("indexPath"), Lv::Tab(p) if matches!(p.gi(1), Lv::Str(s) if s == "altaimdata") && p.length() == 1);
                        if is_alt && mm.g("value").truthy() {
                            let mt = mtype.to_str();
                            if let Some(Lv::Tab(val)) = mm.get_mut(&Key::s("value")) {
                                if mt == "setters" {
                                    for k in val.pair_keys() {
                                        if let Some(Lv::Tab(v)) = val.get_mut(&k) {
                                            v.set_s("name", Lv::Str(att.to_string()));
                                        }
                                    }
                                } else if mt == "tableInserters" {
                                    val.set_s("name", Lv::Str(att.to_string()));
                                }
                            }
                        }
                    }
                    mods[b].1.append(m);
                }
            }
        }
        // 2) weapon-specific overrides from the attachment set
        for slot in SLOTS {
            let Some(att) = att_of(&atts, slot) else { continue };
            let set_entry = entry.attachments.get(slot).and_then(Lv::tab).and_then(|t| t.get(&Key::s(att)));
            let Some(Lv::Tab(se)) = set_entry else { continue };
            let Lv::Tab(smods) = se.g("mods") else { continue };
            for (mtype, lst) in smods.pairs() {
                let Lv::Tab(lst) = lst else { continue };
                let b = bucket(&mut mods, &mtype.to_str());
                for (_, m) in lst.pairs() {
                    mods[b].1.append(m.clone());
                }
            }
        }

        let mut data = if mods.is_empty() { base } else { compile_modifiers(&base, &mods) };
        let Lv::Tab(d) = &mut data else { return None };
        for k in ["sparerounds", "magsize"] {
            if let Some(x) = d.g(k).num() {
                d.set_s(k, Lv::Num(lua_round(x)));
            }
        }
        if let Some(Lv::Tab(graph)) = d.get(&Key::s("damageGraph"))
            && graph.length() > 0
        {
            let mut pts: Vec<Table> = graph.values().into_iter().filter_map(|v| v.tab().cloned()).collect();
            let dist = |p: &Table| p.get(&Key::s("distance")).and_then(Lv::num).unwrap_or(0.0);
            pts.sort_by(|a, b| dist(a).partial_cmp(&dist(b)).unwrap_or(std::cmp::Ordering::Equal));
            let mut g = Table::new();
            for p in pts {
                g.append(Lv::Tab(p));
            }
            if let Some(Lv::Tab(first)) = g.get(&Key::Int(1)).cloned()
                && dist(&first) > 0.0
            {
                let mut z = Table::new();
                z.set_s("distance", Lv::Num(0.0));
                z.set_s("damage", first.g("damage").clone());
                g.insert_at(1, Lv::Tab(z));
            }
            d.set_s("damageGraph", Lv::Tab(g));
        }

        // fire rate capped by the animations (firing / chambering / single-round reload)
        if !d.g("firerate").is_nil() {
            let anim_time = |name: &str| -> f64 {
                match anims.get(name) {
                    Some(a) if jtruthy(a) => {
                        let ds = a.get("ds").and_then(Value::as_f64).unwrap_or(0.0);
                        let ts = a.get("ts").filter(|v| jtruthy(v)).and_then(Value::as_f64).unwrap_or(0.5);
                        ds * ts
                    }
                    _ => 0.0,
                }
            };
            let mut times = vec![];
            let ofa = d.g("onfireanim");
            if ofa.truthy() {
                times.push(anim_time(&format!("onfire{}", ofa.py_str())));
            }
            if d.g("requirechamber").truthy() && anims.contains_key("onfire") {
                let n = if ofa.truthy() { format!("onfire{}", ofa.py_str()) } else { "onfire".into() };
                times.push(anim_time(&n));
            }
            if d.g("magsize").num() == Some(1.0) && !d.g("chambered").truthy() {
                let alt = d.g("altreloadlong");
                let pre = if alt.truthy() { alt.py_str() } else { String::new() };
                times.push(anim_time(&format!("{pre}reload")));
            }
            let longest = times.iter().cloned().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| if x > m { x } else { m })));
            let longest = longest.unwrap_or(0.0);
            let cap = if longest != 0.0 { 60.0 / longest } else { f64::INFINITY };
            if let Some(fr) = d.get_mut(&Key::s("firerate")) {
                match fr {
                    Lv::Tab(t) => {
                        for k in t.pair_keys() {
                            if let Some(Lv::Num(x)) = t.get_mut(&k)
                                && *x > cap
                            {
                                *x = cap;
                            }
                        }
                    }
                    Lv::Num(x) => {
                        if *x > cap {
                            *x = cap;
                        }
                    }
                    _ => {}
                }
            }
        }

        let recoil = Recoil::from_lv(d.g("recoil"));
        let plain = match to_plain(&data) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let displayname = plain.get("displayname").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(weapon).to_string();
        let mut cfg = Config {
            name: weapon.to_string(),
            displayname,
            weapon_class: entry.class.clone(),
            attachments: atts.clone(),
            stats: plain,
            recoil,
            anims,
            pose: None,
        };
        if self.models.is_some() && !self.skip_pose {
            cfg.pose = fire_pose(self, weapon, &atts, &cfg.stats);
        }
        let cfg = Rc::new(cfg);
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        self.cache.insert(key, cfg.clone());
        Some(cfg)
    }
}
