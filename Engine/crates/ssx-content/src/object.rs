use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use serde::Deserialize;

use crate::Kind;
use crate::id::ContentId;
use crate::manifest::line_col;
use crate::material::Problem;
use crate::model::Collision;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshRecord {
    pub geometry: String,
    pub model: Option<ContentId>,
    pub material: Option<ContentId>,
    pub skeleton: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectLods {
    Records(Vec<Vec<MeshRecord>>),
    Model { model: ContentId, materials: BTreeMap<String, ContentId>, material: Option<ContentId> },
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectCollision {
    None,
    Decoded { path: String, collision: Arc<Collision> },
    Model(ContentId),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidBody {
    pub offset: [f32; 3],
    pub axis: [f32; 3],
    pub half_height: f32,
    pub radius: f32,
    pub fat: f32,
    pub inv_mass: f32,
    pub inv_inertia: [f32; 3],
    pub max_speed: f32,
    pub max_angular_speed: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub material: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Any,
    AboveZero,
    NotNegative,
}

pub const RIGID_BODY_FIELDS: [(&str, usize, Bound); 12] = [
    ("offset", 3, Bound::Any),
    (RIGID_BODY_AXIS, 3, Bound::Any),
    ("half_height", 1, Bound::AboveZero),
    ("radius", 1, Bound::AboveZero),
    ("fat", 1, Bound::NotNegative),
    ("inv_mass", 1, Bound::AboveZero),
    ("inv_inertia", 3, Bound::NotNegative),
    ("max_speed", 1, Bound::Any),
    ("max_angular_speed", 1, Bound::Any),
    ("linear_damping", 1, Bound::Any),
    ("angular_damping", 1, Bound::Any),
    ("material", 3, Bound::NotNegative),
];

pub const RIGID_BODY_AXIS: &str = "axis";
pub const AXIS_TOLERANCE: f32 = 1e-3;

fn and_list(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

impl RigidBody {
    fn values(&self, name: &str) -> &[f32] {
        match name {
            "offset" => &self.offset,
            RIGID_BODY_AXIS => &self.axis,
            "half_height" => std::slice::from_ref(&self.half_height),
            "radius" => std::slice::from_ref(&self.radius),
            "fat" => std::slice::from_ref(&self.fat),
            "inv_mass" => std::slice::from_ref(&self.inv_mass),
            "inv_inertia" => &self.inv_inertia,
            "max_speed" => std::slice::from_ref(&self.max_speed),
            "max_angular_speed" => std::slice::from_ref(&self.max_angular_speed),
            "linear_damping" => std::slice::from_ref(&self.linear_damping),
            "angular_damping" => std::slice::from_ref(&self.angular_damping),
            "material" => &self.material,
            _ => &[],
        }
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if RIGID_BODY_FIELDS.iter().flat_map(|(n, _, _)| self.values(n)).any(|v| !v.is_finite()) {
            out.push("a value that is not a finite number".into());
        }
        let group = |b: Bound| -> Vec<&str> { RIGID_BODY_FIELDS.iter().filter(|f| f.2 == b).map(|f| f.0).collect() };
        let fails =
            |b: Bound, bad: &dyn Fn(f32) -> bool| group(b).iter().any(|n| self.values(n).iter().any(|&v| bad(v)));
        if fails(Bound::AboveZero, &|v| v.is_nan() || v <= 0.0) {
            out.push(format!("{} must be above 0", and_list(&group(Bound::AboveZero))));
        }
        if fails(Bound::NotNegative, &|v| v < 0.0) {
            out.push(format!("{} must not be negative", and_list(&group(Bound::NotNegative))));
        }
        let len = self.axis.iter().map(|v| v * v).sum::<f32>().sqrt();
        if (len - 1.0).abs() > AXIS_TOLERANCE {
            out.push(format!("{RIGID_BODY_AXIS} of length {len}, not 1"));
        }
        out
    }
}

pub const AUDIO_NAME_BYTES: RangeInclusive<usize> = 1..=64;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioName {
    #[serde(rename = "type")]
    pub type_name: String,
    pub sub_type: String,
}

impl AudioName {
    pub fn is_nameable(&self) -> bool {
        let ok =
            |s: &str| AUDIO_NAME_BYTES.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        ok(&self.type_name) && ok(&self.sub_type)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObjectDef {
    pub name: String,
    pub lod_thresholds: Vec<f32>,
    pub lods: ObjectLods,
    pub collision: ObjectCollision,
    pub controller: Option<ContentId>,
    pub rigid_body: Option<RigidBody>,
    pub audio: Option<AudioName>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawObject {
    model: Option<toml::Spanned<String>>,
    lod_thresholds: Option<toml::Spanned<Vec<f64>>>,
    material: Option<toml::Spanned<String>>,
    #[serde(default)]
    materials: BTreeMap<toml::Spanned<String>, toml::Spanned<String>>,
    collision: Option<toml::Spanned<String>>,
    controller: Option<toml::Spanned<String>>,
    audio: Option<toml::Spanned<AudioName>>,
    rigid_body: Option<toml::Spanned<RigidBody>>,
}

pub const MAX_LODS: usize = 8;

pub const MAX_LOD_THRESHOLD: f32 = 8.0;

pub const VIEW_SIZE_CULL: f32 = 0.002;

pub const MATERIAL_NAME_BYTES: RangeInclusive<usize> = 1..=256;

pub const COLLISION_NONE: &str = "none";

pub fn parse_toml(bytes: &[u8], name: &str) -> Result<ObjectDef, Vec<Problem>> {
    crate::package::parse_record_at(bytes).map_err(|p| vec![p])?;
    let text = std::str::from_utf8(bytes).map_err(|e| vec![(0, 0, format!("not UTF-8: {e}"))])?;
    let raw: RawObject = toml::from_str(text).map_err(|e| {
        let (line, column) = e.span().map_or((0, 0), |s| line_col(text, s.start));
        vec![(line, column, ssx_core::text::message(e.message()).into_string())]
    })?;
    let mut problems = Vec::new();
    let mut at = |span: std::ops::Range<usize>, m: String| {
        let (line, column) = line_col(text, span.start);
        problems.push((line, column, m));
    };
    let id_of = |s: &toml::Spanned<String>, kind: Kind, at: &mut dyn FnMut(std::ops::Range<usize>, String)| match s
        .get_ref()
        .parse::<ContentId>()
    {
        Ok(id) if id.kind() == kind => Some(id),
        Ok(id) => {
            at(s.span(), format!("{id} is not a {} id", kind.as_str()));
            None
        }
        Err(e) => {
            at(s.span(), e.to_string());
            None
        }
    };
    let model = raw.model.as_ref().and_then(|m| id_of(m, Kind::Model, &mut at));
    let no_thresholds = Vec::new();
    let t = raw.lod_thresholds.as_ref().map_or(&no_thresholds, |t| t.get_ref());
    match (&raw.model, &raw.lod_thresholds) {
        (Some(_), None) => at(0..0, "lod_thresholds: missing (one value per LOD of the model)".into()),
        (None, Some(l)) => at(l.span(), "lod_thresholds: an object without a model has no LODs".into()),
        (Some(_), Some(l)) => {
            if t.is_empty() || t.len() > MAX_LODS || t.iter().any(|x| !(0.0..=f64::from(MAX_LOD_THRESHOLD)).contains(x))
            {
                at(l.span(), format!("lod_thresholds: 1 to {MAX_LODS} numbers from 0 to {MAX_LOD_THRESHOLD}"));
            } else if let Some(k) = t.windows(2).position(|w| w[1] > w[0]) {
                let message = format!(
                    "lod_thresholds: LOD {}'s {} is above LOD {k}'s {}; each is at most the one before",
                    k + 1,
                    t[k + 1],
                    t[k]
                );
                at(l.span(), message);
            }
        }
        (None, None) => {}
    }
    if raw.model.is_none() {
        if let Some(m) = &raw.material {
            at(m.span(), "material: an object without a model has no parts".into());
        }
        if let Some((k, _)) = raw.materials.iter().next() {
            at(k.span(), "[materials]: an object without a model has no glTF materials".into());
        }
        if let Some(c) = raw.collision.as_ref().filter(|c| c.get_ref() != COLLISION_NONE) {
            at(c.span(), "collision: an object without a model has none (leave it out, or \"none\")".into());
        }
    }
    let material = raw.material.as_ref().and_then(|m| id_of(m, Kind::Material, &mut at));
    let mut materials = BTreeMap::new();
    for (k, v) in &raw.materials {
        if !MATERIAL_NAME_BYTES.contains(&k.get_ref().len()) {
            let (lo, hi) = (MATERIAL_NAME_BYTES.start(), MATERIAL_NAME_BYTES.end());
            at(k.span(), format!("a glTF material name of {lo} to {hi} bytes"));
        } else if let Some(id) = id_of(v, Kind::Material, &mut at) {
            materials.insert(k.get_ref().clone(), id);
        }
    }
    let collision = match (&raw.collision, &raw.model) {
        (Some(c), _) if c.get_ref() == COLLISION_NONE => Some(ObjectCollision::None),
        (None, None) => Some(ObjectCollision::None),
        (Some(c), _) => id_of(c, Kind::Model, &mut at).map(ObjectCollision::Model),
        (None, Some(_)) => model.clone().map(ObjectCollision::Model),
    };
    let controller = raw.controller.as_ref().and_then(|c| id_of(c, Kind::Script, &mut at));
    if let Some(a) = &raw.audio
        && !a.get_ref().is_nameable()
    {
        at(a.span(), "audio: type and sub_type are names of 1 to 64 letters, digits or _".into());
    }
    if let Some(b) = &raw.rigid_body {
        for p in b.get_ref().problems() {
            at(b.span(), format!("rigid_body: {p}"));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let lods = match model {
        Some(model) => ObjectLods::Model { model, materials, material },
        None => ObjectLods::None,
    };
    let Some(collision) = collision else {
        return Err(vec![(0, 0, "no collision".into())]);
    };
    Ok(ObjectDef {
        name: name.to_string(),
        lod_thresholds: t.iter().map(|x| *x as f32).collect(),
        lods,
        collision,
        controller,
        rigid_body: raw.rigid_body.map(|b| b.into_inner()),
        audio: raw.audio.map(|a| a.into_inner()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_toml_reads_and_every_problem_has_its_line() {
        let ok = br#"
model = "rocks:model/boulder"
lod_thresholds = [0.4, 0.2]
[materials]
"Rock" = "ssx:material/rock_basalt_mat"
[audio]
type = "GenericObject"
sub_type = "Rock"
"#;
        let o = parse_toml(ok, "o").unwrap();
        assert_eq!(o.collision, ObjectCollision::Model("rocks:model/boulder".parse().unwrap()), "its model's own");
        assert_eq!(o.lod_thresholds, [0.4, 0.2]);
        let bad = br#"model = "rocks:texture/boulder"
lod_thresholds = [-1.0]
controller = "ssx:model/x"
[materials]
"Rock" = "not an id"
[rigid_body]
offset = [0, 0, 0]
axis = [0, 0, 2]
half_height = 1
radius = 0
fat = 0
inv_mass = 1
inv_inertia = [1, 1, 1]
max_speed = 10
max_angular_speed = 10
linear_damping = 0.1
angular_damping = 0.1
material = [0.2, 0.2, 0.1]
"#;
        let p = parse_toml(bad, "o").unwrap_err();
        let lines: Vec<usize> = p.iter().map(|(l, _, _)| *l).collect();
        assert_eq!(lines, [1, 2, 5, 3, 6, 6], "{p:?}");
        assert!(
            parse_toml(b"model = \"a:model/b\"\nlod_thresholds = [1]\nlods = 3\n", "o").unwrap_err()[0]
                .2
                .contains("unknown field")
        );
    }

    #[test]
    fn an_object_without_a_model_reads_and_refuses_what_binds_to_one() {
        let ok = b"controller = \"ssx:script/scripts/active_onload_default\"\n";
        let o = parse_toml(ok, "o").unwrap();
        assert_eq!(o.lods, ObjectLods::None);
        assert_eq!(o.collision, ObjectCollision::None);
        assert!(o.lod_thresholds.is_empty());
        assert_eq!(parse_toml(b"collision = \"none\"\n", "o").unwrap().lods, ObjectLods::None);
        assert_eq!(parse_toml(b"", "o").unwrap().lods, ObjectLods::None);
        let bad = b"lod_thresholds = [0.4]\nmaterial = \"a:material/m\"\ncollision = \"a:model/c\"\n[materials]\n\"Rock\" = \"a:material/r\"\n";
        let p = parse_toml(bad, "o").unwrap_err();
        let lines: Vec<usize> = p.iter().map(|(l, _, _)| *l).collect();
        assert_eq!(lines, [1, 2, 5, 3], "{p:?}");
        assert!(p.iter().all(|(_, _, m)| m.contains("without a model")), "{p:?}");
        let p = parse_toml(b"model = \"a:model/b\"\n", "o").unwrap_err();
        assert_eq!((p[0].0, p[0].2.contains("lod_thresholds: missing")), (1, true), "{p:?}");
    }

    #[test]
    fn lod_thresholds_are_bounded_and_ordered() {
        let read = |t: &str| parse_toml(format!("model = \"a:model/b\"\nlod_thresholds = {t}\n").as_bytes(), "o");
        assert_eq!(read("[3.0, 2.0, 0.02]").unwrap().lod_thresholds, [3.0, 2.0, 0.02], "the disc's buddha_head_a");
        assert_eq!(read("[8.0, 0.5, 0.5, 0.0]").unwrap().lod_thresholds, [8.0, 0.5, 0.5, 0.0]);
        for bad in ["[]", "[8.001]", "[-0.0001]", "[1e39]", "[nan]", "[inf]", "[0, 0, 0, 0, 0, 0, 0, 0, 0]"] {
            let p = read(bad).unwrap_err();
            assert!(p[0].2.contains("numbers from 0 to 8"), "{bad}: {p:?}");
            assert_eq!(p[0].0, 2, "{bad}");
        }
        let p = read("[0.5, 0.2, 0.3]").unwrap_err();
        assert!(p[0].2.contains("LOD 2's 0.3 is above LOD 1's 0.2"), "{p:?}");
    }
}
