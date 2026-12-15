//! Builds a gun's model with its attachments (WeaponUtils.constructWeapon) and works out where
//! bullets leave it, as recoilsim/models.py does: the barrel at the hip, the sight when aimed.

use serde_json::{Map, Value};

use crate::gamedata::{Atts, GameData, SLOTS, att_of};
use crate::value::jtruthy;

pub type M4 = [[f64; 4]; 4];
pub type M3 = [[f64; 3]; 3];

pub const EYE4: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

pub fn mul4(a: &M4, b: &M4) -> M4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            m[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    m
}

pub fn cf_from(c: &[f64]) -> M4 {
    let mut m = EYE4;
    for i in 0..3 {
        m[i][3] = c[i];
        for j in 0..3 {
            m[i][j] = c[3 + 3 * i + j];
        }
    }
    m
}

pub fn cf_inv(m: &M4) -> M4 {
    let mut out = EYE4;
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = m[j][i];
        }
    }
    for i in 0..3 {
        out[i][3] = -(out[i][0] * m[0][3] + out[i][1] * m[1][3] + out[i][2] * m[2][3]);
    }
    out
}

pub fn cf_translate(x: f64, y: f64, z: f64) -> M4 {
    let mut m = EYE4;
    m[0][3] = x;
    m[1][3] = y;
    m[2][3] = z;
    m
}

/// models.cf_to: 12 components rounded to 5 places.
pub fn cf_to(m: &M4) -> Vec<f64> {
    let mut v = vec![m[0][3], m[1][3], m[2][3]];
    for row in m.iter().take(3) {
        v.extend_from_slice(&row[..3]);
    }
    v.iter().map(|x| crate::pyround::round(*x, 5)).collect()
}

fn nums(v: &Value) -> Option<Vec<f64>> {
    v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
}

/// A weapon-data CFrame value: {"__cf": [..]} or a list of 12.
fn cf_value(v: Option<&Value>) -> Option<M4> {
    let v = v?;
    if let Some(c) = v.get("__cf").and_then(nums).filter(|c| c.len() >= 12) {
        return Some(cf_from(&c));
    }
    nums(v).filter(|c| c.len() == 12).map(|c| cf_from(&c))
}

/// `v is not None and v is not False`
fn truthy_lua(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

/// A part of the built model.
#[derive(Clone, Debug)]
pub struct Part<'a> {
    pub n: String,
    pub m: M4,
    pub stay: bool,
    /// transparency / colour overrides (for the 3D view)
    pub t: Option<f64>,
    pub c: Option<String>,
    /// its record in the model library (for the 3D view)
    pub rec: &'a Value,
}

fn part(rec: &Value) -> Part<'_> {
    Part {
        n: rec.get("n").and_then(Value::as_str).unwrap_or("").to_string(),
        m: rec.get("cf").and_then(nums).filter(|c| c.len() >= 12).map(|c| cf_from(&c)).unwrap_or(EYE4),
        stay: false,
        t: None,
        c: None,
        rec,
    }
}

fn find<'a, 'b>(parts: &'a [Part<'b>], name: &str) -> Option<&'a Part<'b>> {
    parts.iter().find(|p| p.n == name)
}

fn find_i(parts: &[Part<'_>], name: &str) -> Option<usize> {
    parts.iter().position(|p| p.n == name)
}

fn as_map(v: Option<&Value>) -> Map<String, Value> {
    match v {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    }
}

fn as_list(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(m)) => {
            if m.keys().all(|k| k.starts_with('#')) {
                let mut ks: Vec<(i64, &Value)> =
                    m.iter().map(|(k, v)| (k[1..].parse::<i64>().unwrap_or(0), v)).collect();
                ks.sort_by_key(|x| x.0);
                ks.into_iter().map(|(_, v)| v).collect()
            } else {
                m.values().collect()
            }
        }
        _ => vec![],
    }
}

/// as_map without the copy: the object's entries (none if it isn't one).
fn entries(v: Option<&Value>) -> impl Iterator<Item = (&String, &Value)> {
    v.and_then(Value::as_object).into_iter().flatten()
}

/// as_map(v).get(k) without the copy.
fn entry<'a>(v: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    v.and_then(Value::as_object).and_then(|m| m.get(k))
}

pub struct ModelLibrary {
    weapons: Map<String, Value>,
    attachments: Map<String, Value>,
    shared: Map<String, Value>,
    meshes: Map<String, Value>,
}

impl ModelLibrary {
    pub fn new(v: Value) -> ModelLibrary {
        let Value::Object(mut v) = v else {
            return ModelLibrary { weapons: Map::new(), attachments: Map::new(), shared: Map::new(), meshes: Map::new() };
        };
        let mut take = |k: &str| match v.remove(k) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        ModelLibrary { weapons: take("weapons"), attachments: take("attachments"), shared: take("shared"), meshes: take("meshes") }
    }

    pub fn has_weapon(&self, w: &str) -> bool {
        self.weapons.contains_key(w)
    }

    /// ContentInterface.getAttachmentModel
    fn attachment_model(&self, name: &Value, variant: Option<&Value>) -> Option<&Value> {
        fn truthy(m: Option<&Value>) -> Option<&Value> {
            m.filter(|m| jtruthy(m))
        }
        let name_s = name.as_str();
        let entry = name_s.and_then(|n| self.attachments.get(n));
        if let Some(var) = variant.filter(|v| jtruthy(v)) {
            if let Some(vs) = var.as_str() {
                if let Some(m) = truthy(entry.and_then(|e| e.get(vs))).or_else(|| truthy(self.shared.get(vs))) {
                    return Some(m);
                }
            }
            if let Some(m) = truthy(self.attachment_model(var, None)) {
                return Some(m);
            }
        }
        let mut m = name_s.and_then(|n| self.shared.get(n));
        if let Some(main) = entry.and_then(|e| e.get("Main")).filter(|v| jtruthy(v)) {
            m = Some(main);
        }
        m
    }

    fn clone_model(&self, name: &Value, variant: Option<&Value>) -> Option<Vec<Part<'_>>> {
        let m = self.attachment_model(name, variant)?;
        if !jtruthy(m) {
            return None;
        }
        Some(as_list(Some(m)).into_iter().map(part).collect())
    }
}

/// ContentInterface.getAttachmentData: the attachment's fields with the gun's own on top.
fn attachment_data(gd: &GameData, weapon: &str, slot: &str, att: &str) -> Option<Map<String, Value>> {
    let set_entry = gd.raw_weapons.get(weapon)?.get("attachments")?.get(slot)?.get(att)?;
    let mut data = as_map(gd.raw_attachments.get(att).and_then(|a| a.get("fields")));
    for (k, v) in entries(set_entry.get("fields")) {
        data.insert(k.clone(), v.clone());
    }
    Some(data)
}

/// Move a clone's parts so its Node lands on `target` (the Node itself left out).
fn place<'a>(clone: &[Part<'a>], node: usize, target: &M4) -> Vec<Part<'a>> {
    let node_inv = cf_inv(&clone[node].m);
    let t = mul4(target, &node_inv);
    clone
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != node)
        .map(|(_, r)| {
            let mut p = r.clone();
            p.m = mul4(&t, &r.m);
            p
        })
        .collect()
}

struct Ctx {
    target: Option<M4>,
    sidemount: Vec<(String, M4)>,
    slot: String,
    att: String,
    data: Map<String, Value>,
}

fn sget<'a>(v: &'a [(String, M4)], k: &str) -> Option<&'a M4> {
    v.iter().rev().find(|(n, _)| n == k).map(|(_, m)| m)
}

fn str_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub struct Built<'a> {
    pub parts: Vec<Part<'a>>,
    pub main: Part<'a>,
}

pub fn construct_weapon<'a>(gd: &'a GameData, weapon: &str, atts: &Atts, stats: &Map<String, Value>) -> Option<Built<'a>> {
    let lib = gd.models.as_ref()?;
    let model = lib.weapons.get(weapon)?;
    let mut parts: Vec<Part<'a>> = as_list(model.get("parts")).into_iter().map(part).collect();
    let mut nodes: Vec<(String, Part<'a>)> = entries(model.get("nodes")).map(|(k, v)| (k.clone(), part(v))).collect();
    let node = |nodes: &Vec<(String, Part<'a>)>, k: &str| nodes.iter().find(|(n, _)| n == k).map(|(_, p)| p.m);
    let mainpart = str_of(stats, "mainpart").unwrap_or("Trigger");
    let main = find(&parts, mainpart)?.clone();
    let (removeparts, transparencymod, partcolormod) = (stats.get("removeparts"), stats.get("transparencymod"), stats.get("partcolormod"));
    parts.retain(|p| p.n != "Hitbox" && !truthy_lua(entry(removeparts, &p.n)));
    for p in parts.iter_mut() {
        if let Some(t) = entry(transparencymod, &p.n).and_then(Value::as_f64) {
            p.t = Some(t);
        }
        if let Some(c) = entry(partcolormod, &p.n).and_then(nums).filter(|c| c.len() == 3) {
            p.c = Some(c.iter().map(|x| format!("{:02x}", crate::pyround::round(x * 255.0, 0) as i64)).collect());
        }
    }
    for (k, v) in entries(stats.get("menuNodeOverride")) {
        if let Some(v) = v.as_str()
            && let Some(i) = nodes.iter().position(|(n, _)| n == v)
        {
            let (_, p) = nodes.remove(i);
            nodes.retain(|(n, _)| n != k);
            nodes.push((k.clone(), p));
        }
    }

    let equipped: Vec<&str> = atts.iter().map(|(_, a)| a.as_str()).filter(|a| !a.is_empty()).collect();
    for slot in SLOTS {
        let Some(att) = att_of(atts, slot) else { continue };
        let Some(mut adata) = attachment_data(gd, weapon, slot, att) else { continue };
        for (other, ov) in as_map(adata.get("conditionalOverrides")) {
            if equipped.contains(&other.as_str())
                && let Value::Object(o) = ov
            {
                for (k, v) in o {
                    adata.insert(k, v);
                }
            }
        }
        let target = str_of(&adata, "node").and_then(|n| node(&nodes, n));
        let mut ctx = Ctx { target, sidemount: vec![], slot: slot.to_string(), att: att.to_string(), data: adata };
        if ctx.data.get("sidemount").is_some_and(jtruthy) {
            process_sidemount(lib, &mut parts, &nodes, &mut ctx);
        } else if ctx.target.is_none() {
            ctx.target = node(&nodes, &format!("{slot}Node"));
        }
        if ctx.data.get("auxmodels").is_some_and(jtruthy) {
            process_aux(lib, &mut parts, &nodes, &mut ctx, stats);
        }
        weld_attachment(lib, &mut parts, &nodes, &ctx);
    }
    let (removeabs, transabs) = (stats.get("removepartsabsolute"), stats.get("transparencymodabsolute"));
    parts.retain(|p| !truthy_lua(entry(removeabs, &p.n)));
    for p in parts.iter_mut() {
        if let Some(t) = entry(transabs, &p.n).and_then(Value::as_f64) {
            p.t = Some(t);
        }
    }
    Some(Built { parts, main })
}

fn process_sidemount<'a>(lib: &'a ModelLibrary, parts: &mut Vec<Part<'a>>, nodes: &[(String, Part<'a>)], ctx: &mut Ctx) {
    let att = Value::String(ctx.att.clone());
    let Some(clone) = lib.clone_model(&att, ctx.data.get("sidemount")) else { return };
    let node_m = |k: &str| nodes.iter().find(|(n, _)| n == k).map(|(_, p)| p.m);
    let mut anchor = str_of(&ctx.data, "mountnode").and_then(node_m);
    if anchor.is_none() {
        anchor = match ctx.slot.as_str() {
            "Underbarrel" => node_m("UnderMountNode"),
            "Optics" => node_m("MountNode"),
            _ => None,
        };
    }
    let altnode = str_of(&ctx.data, "altnode").map(str::to_string);
    if let Some(a) = &altnode {
        ctx.target = find(&clone, a).map(|p| p.m);
    }
    let Some(node) = find_i(&clone, "Node") else { return };
    let Some(anchor) = anchor else { return };
    let nodeside = ctx.data.get("nodeside").and_then(Value::as_str).map(str::to_string);
    for mut p in place(&clone, node, &anchor) {
        let is_slot_node = p.n == format!("{}Node", ctx.slot);
        if (is_slot_node && ctx.target.is_none()) || nodeside.as_deref() == Some(p.n.as_str()) {
            ctx.target = Some(p.m);
        } else if p.n == "SightMark" {
            p.stay = true;
        }
        ctx.sidemount.push((p.n.clone(), p.m));
        parts.push(p);
    }
    if let Some(a) = &altnode
        && ctx.target.is_some()
        && let Some(p) = find(parts, a)
    {
        ctx.target = Some(p.m);
    }
}

fn process_aux<'a>(lib: &'a ModelLibrary, parts: &mut Vec<Part<'a>>, nodes: &[(String, Part<'a>)], ctx: &mut Ctx, stats: &Map<String, Value>) {
    let ignore = stats.get("ignoreAuxMount");
    let mut placed: Vec<(String, Vec<(String, M4)>)> = vec![];
    let att = Value::String(ctx.att.clone());
    let auxmodels: Vec<Value> = as_list(ctx.data.get("auxmodels")).into_iter().cloned().collect();
    for (i, aux) in auxmodels.iter().enumerate() {
        let i = i + 1;
        let Value::Object(aux) = aux else { continue };
        let name = match aux.get("Name").filter(|v| jtruthy(v)) {
            Some(n) => n.as_str().map(str::to_string).unwrap_or_else(|| n.to_string()),
            None => {
                let post = match aux.get("PostName") {
                    None | Some(Value::Null) => "None".to_string(),
                    Some(Value::String(s)) => s.clone(),
                    Some(v) => v.to_string(),
                };
                format!("{} {}", ctx.att, post)
            }
        };
        if truthy_lua(entry(ignore, &name)) {
            continue;
        }
        let Some(clone) = lib.clone_model(&att, Some(&Value::String(name.clone()))) else { continue };
        let node = find_i(&clone, "Node");
        placed.retain(|(n, _)| *n != name);
        placed.push((name.clone(), vec![]));
        let aux_node = aux.get("Node").and_then(Value::as_str);
        let in_side = aux_node.and_then(|n| sget(&ctx.sidemount, n)).copied();
        let target = if aux.get("sidemount").is_some_and(jtruthy) && in_side.is_some() {
            in_side
        } else {
            let am = aux.get("auxmount").filter(|v| jtruthy(v)).and_then(Value::as_str);
            let from_aux = am.and_then(|am| placed.iter().find(|(n, _)| n == am)).and_then(|(_, ps)| aux_node.and_then(|n| sget(ps, n))).copied();
            if am.is_some() && from_aux.is_some() {
                from_aux
            } else {
                aux_node.and_then(|n| nodes.iter().find(|(k, _)| k == n).map(|(_, p)| p.m))
            }
        };
        let (Some(node), Some(target)) = (node, target) else { continue };
        let mainnode = aux.get("mainnode").filter(|v| jtruthy(v)).and_then(Value::as_str).map(str::to_string);
        for mut p in place(&clone, node, &target) {
            if p.n == format!("{i}Node") && ctx.target.is_none() {
                ctx.target = Some(p.m);
            } else if p.n == "SightMark" {
                p.stay = true;
            }
            if mainnode.as_deref() == Some(p.n.as_str()) {
                ctx.target = Some(p.m);
            }
            placed.last_mut().unwrap().1.push((p.n.clone(), p.m));
            parts.push(p);
        }
    }
}

fn weld_attachment<'a>(lib: &'a ModelLibrary, parts: &mut Vec<Part<'a>>, nodes: &[(String, Part<'a>)], ctx: &Ctx) {
    let att = Value::String(ctx.att.clone());
    let data = &ctx.data;
    let altmodel = data.get("altmodel").filter(|v| jtruthy(v));
    let Some(model) = lib.attachment_model(&att, altmodel) else { return };
    if !jtruthy(model) {
        return;
    }
    let copies = data.get("copy").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let copynodes = as_list(data.get("copynodes"));
    let replacemag = data.get("replacemag").is_some_and(jtruthy);
    let replacepart = data.get("replacepart").filter(|v| jtruthy(v)).and_then(Value::as_str).map(str::to_string);
    for i in 0..=copies {
        let clone: Vec<Part<'a>> = as_list(Some(model)).into_iter().map(part).collect();
        let node = find_i(&clone, "Node");
        let target = if i == 0 {
            ctx.target
        } else {
            copynodes
                .get(i as usize - 1)
                .and_then(|v| v.as_str())
                .and_then(|n| nodes.iter().find(|(k, _)| k == n).map(|(_, p)| p.m))
        };
        let (Some(target), Some(node)) = (target, node) else { continue };
        let mag_name = if i == 0 { "Mag".to_string() } else { format!("Mag{}", i + 1) };
        let replaced = |n: &str| (replacemag && n == mag_name) || replacepart.as_deref() == Some(n);
        parts.retain(|p| {
            let n = p.n.as_str();
            let drop = match ctx.slot.as_str() {
                "Optics" => n == "Iron" || n == "IronGlow" || (n == "SightMark" && !p.stay) || replaced(n),
                "Underbarrel" => n == "Grip" || replaced(n),
                s => (s == "Barrel" && n == "Barrel") || replaced(n),
            };
            !drop
        });
        for mut p in place(&clone, node, &target) {
            if replacemag && p.n == "AttMag" {
                p.n = mag_name.clone();
            }
            if let Some(rp) = &replacepart
                && p.n == "Part"
            {
                p.n = rp.clone();
            }
            parts.push(p);
        }
    }
}

// ------------------------------------------------------------------ poses
/// Where bullets leave the gun for one stance (models.fire_pose).
#[derive(Clone, Debug)]
pub struct Pose {
    pub p: [f64; 3],
    pub ra: M3,
    pub w: [f64; 3],
    pub rf: M3,
}

fn rot3(m: &M4) -> M3 {
    [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]]
}

pub struct AimPose<'a> {
    pub mainoffset: M4,
    pub v10: Option<M4>,
    pub sight: Option<Part<'a>>,
}

/// FirearmStats aim offset (models._aim_pose).
pub fn aim_pose<'a>(stats: &Map<String, Value>, parts: &[Part<'a>], main: &Part<'a>) -> AimPose<'a> {
    let mainoffset = cf_value(stats.get("mainoffset")).unwrap_or_else(|| cf_translate(0.75, -1.0, -1.2));
    let sight_name = str_of(stats, "sight").unwrap_or("SightMark");
    let sight = find(parts, sight_name).or_else(|| find(parts, "SightMark")).cloned();
    let v10 = sight.as_ref().map(|s| {
        let v7 = mul4(&mul4(&cf_inv(&mainoffset), &cf_inv(&s.m)), &main.m);
        let mut v10 = v7;
        match stats.get("aimzdist").filter(|v| !v.is_null()) {
            Some(az) => {
                let off = stats.get("aimzoffset").filter(|v| jtruthy(v)).and_then(Value::as_f64).unwrap_or(0.0);
                v10[2][3] -= az.as_f64().unwrap_or(0.0) + off;
            }
            None => v10[2][3] -= v7[2][3],
        }
        if let Some(rel) = cf_value(stats.get("aimreloffset")) {
            v10 = mul4(&v10, &rel);
        }
        v10
    });
    AimPose { mainoffset, v10, sight }
}

pub fn fire_pose(gd: &GameData, weapon: &str, atts: &Atts, stats: &Map<String, Value>) -> Option<crate::gamedata::PoseSet> {
    let built = construct_weapon(gd, weapon, atts, stats)?;
    let main_inv = cf_inv(&built.main.m);
    let ap = aim_pose(stats, &built.parts, &built.main);
    let barrel = find(&built.parts, str_of(stats, "barrel").unwrap_or("Flame"));
    let pose = |v175: &M4, part: Option<&Part<'_>>| -> Option<Pose> {
        let part = part?;
        let off = mul4(&main_inv, &part.m);
        let mut rot175 = *v175;
        for row in rot175.iter_mut().take(3) {
            row[3] = 0.0;
        }
        let f = mul4(&rot175, &off);
        let pm = mul4(&ap.mainoffset, &cf_translate(v175[0][3], v175[1][3], v175[2][3]));
        Some(Pose { p: [pm[0][3], pm[1][3], pm[2][3]], ra: rot3(&ap.mainoffset), w: [f[0][3], f[1][3], f[2][3]], rf: rot3(&f) })
    };
    Some(crate::gamedata::PoseSet {
        hip: pose(&EYE4, barrel),
        aim: ap.v10.as_ref().and_then(|v| pose(v, ap.sight.as_ref())),
    })
}

/// models.weapon_scene: the gun's parts in main-part space and where it sits in front of the
/// camera at the hip and aimed, for the 3D view. None without a model.
pub fn weapon_scene(gd: &GameData, weapon: &str, atts: &Atts, stats: &Map<String, Value>) -> Option<Value> {
    let lib = gd.models.as_ref()?;
    let built = construct_weapon(gd, weapon, atts, stats)?;
    let main_inv = cf_inv(&built.main.m);
    let mut out_parts = vec![];
    let mut meshes = Map::new();
    for p in &built.parts {
        let t = p.t.or_else(|| p.rec.get("t").and_then(Value::as_f64)).unwrap_or(0.0);
        if t >= 0.99 {
            continue;
        }
        let mut rec = p.rec.as_object().cloned().unwrap_or_default();
        rec.remove("cf");
        rec.insert("n".into(), Value::String(p.n.clone()));
        if let Some(t) = p.t {
            rec.insert("t".into(), t.into());
        }
        if let Some(c) = &p.c {
            rec.insert("c".into(), Value::String(c.clone()));
        }
        rec.insert("cf".into(), cf_to(&mul4(&main_inv, &p.m)).into());
        if let Some(mid) = rec.get("mid").and_then(Value::as_str)
            && let Some(m) = lib.meshes.get(mid)
        {
            meshes.insert(mid.to_string(), m.clone());
        }
        out_parts.push(Value::Object(rec));
    }
    let ap = aim_pose(stats, &built.parts, &built.main);
    let hip = ap.mainoffset;
    let aim = ap.v10.as_ref().map(|v| mul4(&ap.mainoffset, v)).unwrap_or(hip);
    let pos = |m: &M4| vec![m[0][3], m[1][3], m[2][3]];
    let muzzle = find(&built.parts, str_of(stats, "barrel").unwrap_or("Flame"))
        .map(|b| pos(&mul4(&main_inv, &b.m)))
        .unwrap_or_else(|| vec![0.0, 0.2, -3.0]);
    let sight = ap.sight.as_ref().map(|s| pos(&mul4(&main_inv, &s.m)));
    let zoom = stats.get("zoom").filter(|v| jtruthy(v)).and_then(Value::as_f64).unwrap_or(1.0);
    Some(serde_json::json!({
        "parts": out_parts,
        "meshes": meshes,
        "hip": cf_to(&hip),
        "aim": cf_to(&aim),
        "muzzle": muzzle,
        "sight": sight,
        "zoom": zoom,
        "blackscope": stats.get("blackscope").is_some_and(jtruthy),
        "real_meshes": !lib.meshes.is_empty(),
    }))
}
