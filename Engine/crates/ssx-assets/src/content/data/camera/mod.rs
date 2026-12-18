mod table;

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use glam::Vec3;
use ssx_content::data::Class;
use ssx_content::data::schema::{FieldType, RecordSchema, Scalar};
use ssx_formats::ant::{Stream, Value};

pub use table::CameraPresets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    View,
    Presentation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub class: &'static str,
    pub bound: Bound,
    pub reaches: Use,
}

impl Preset {
    pub fn of(class: &str, name: &str) -> Option<&'static Preset> {
        CameraPresets::TABLE.iter().find(|p| p.name == name && p.class == class)
    }

    pub fn record_class(&self) -> Class {
        match self.reaches {
            Use::View => Class::View,
            Use::Presentation => Class::Presentation,
        }
    }

    pub fn schema(&self, mut schema: RecordSchema) -> RecordSchema {
        let (lo, hi) = self.bound.range();
        let float = FieldType::Scalar(Scalar::Float { min: f64::from(lo), max: f64::from(hi), f32: true });
        if let Some(f) = schema.fields.get_mut("Default") {
            match &mut f.ty {
                FieldType::Scalar(Scalar::Float { .. }) => f.ty = float,
                FieldType::Tuple(items) => items.iter_mut().for_each(|x| *x = float.clone()),
                _ => {}
            }
            if self.bound != Bound::Any {
                f.source = format!("the camera presets' reader: {}", self.bound.text());
            }
        }
        schema
    }
}

// PORT(choice): each preset is bounded by the domain of the kernels that read it — FOV (0°, 180°); distances and
// look-aheads (0, 8000 m), the disc's far plane; offsets ±8000 m; rates, weights and screen fractions [0, 1] (a
// filter's `1 − (1 − k)^dt`); pitch offsets [−1, 1] (a fraction of the tilt span); pitch clamps (0, π); angles [−π, π];
// the hinge (0, 99999] (the graphs' own `ClampFloat` maximum); the far plane (0, 8000 m] (no farther than the disc's:
// the game never draws beyond it); delays [0, 10⁶] ticks — plus the cross checks of `CameraPresets::cross_check`; the
// console reads the asset defaults unchecked (no package can change them there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Fov,
    Positive,
    Length,
    Offset,
    Unit,
    Pitch,
    Clamp,
    Angle,
    Hinge,
    Far,
    Ticks,
    Any,
}

pub const FAR: f32 = 8000.0;

impl Bound {
    fn interval(self) -> Option<(f32, bool, f32, bool)> {
        use std::f32::consts::PI;
        Some(match self {
            Bound::Fov => (0.0, false, 180.0, false),
            Bound::Positive => (0.0, false, FAR, false),
            Bound::Length => (0.0, true, FAR, false),
            Bound::Offset => (-FAR, false, FAR, false),
            Bound::Unit => (0.0, true, 1.0, true),
            Bound::Pitch => (-1.0, true, 1.0, true),
            Bound::Clamp => (0.0, false, PI, false),
            Bound::Angle => (-PI, true, PI, true),
            Bound::Hinge => (0.0, false, 99_999.0, true),
            Bound::Far => (0.0, false, FAR, true),
            Bound::Ticks => (0.0, true, 1_000_000.0, true),
            Bound::Any => return None,
        })
    }

    pub fn range(self) -> (f32, f32) {
        match self.interval() {
            Some((lo, lo_in, hi, hi_in)) => {
                (if lo_in { lo } else { lo.next_up() }, if hi_in { hi } else { hi.next_down() })
            }
            None => (-f32::MAX, f32::MAX),
        }
    }

    pub fn text(self) -> String {
        match self.interval() {
            Some((lo, lo_in, hi, hi_in)) => {
                let (l, r) = (if lo_in { '[' } else { '(' }, if hi_in { ']' } else { ')' });
                format!("{l}{lo}, {hi}{r}")
            }
            None => "any finite number".into(),
        }
    }

    pub fn check(self, v: f32) -> Result<(), String> {
        if !v.is_finite() {
            return Err("not a finite number".into());
        }
        let (lo, hi) = self.range();
        if lo <= v && v <= hi { Ok(()) } else { Err(format!("outside {}", self.text())) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Float(f32),
    Bool(bool),
    Vector3(Vec3),
}

pub trait PresetValue: Copy + PartialEq + std::fmt::Debug {
    const CLASS: &'static str;
    fn from_ant(v: &Value) -> Option<Self>;
    fn check(&self, bound: Bound) -> Result<(), String>;
    fn entry(&self) -> Entry;
}

impl PresetValue for f32 {
    const CLASS: &'static str = "FloatAsset";
    fn from_ant(v: &Value) -> Option<Self> {
        if let Value::Float(x) = v { Some(*x) } else { None }
    }
    fn check(&self, bound: Bound) -> Result<(), String> {
        bound.check(*self)
    }
    fn entry(&self) -> Entry {
        Entry::Float(*self)
    }
}

impl PresetValue for bool {
    const CLASS: &'static str = "BoolAsset";
    fn from_ant(v: &Value) -> Option<Self> {
        if let Value::Bool(b) = v { Some(*b) } else { None }
    }
    fn check(&self, _: Bound) -> Result<(), String> {
        Ok(())
    }
    fn entry(&self) -> Entry {
        Entry::Bool(*self)
    }
}

impl PresetValue for Vec3 {
    const CLASS: &'static str = "Vector3Asset";
    fn from_ant(v: &Value) -> Option<Self> {
        if let Value::Vector3(c) = v { Some(Vec3::from_array(*c)) } else { None }
    }
    fn check(&self, bound: Bound) -> Result<(), String> {
        self.to_array().iter().try_for_each(|&c| bound.check(c))
    }
    fn entry(&self) -> Entry {
        Entry::Vector3(*self)
    }
}

struct Names<'a>(HashMap<&'a str, Vec<usize>>);

impl<'a> Names<'a> {
    fn of(s: &'a Stream) -> Self {
        let wanted: std::collections::HashSet<&str> = CameraPresets::TABLE.iter().map(|p| p.name).collect();
        let mut m: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, a) in s.assets.iter().enumerate() {
            if let Some(n) = a.object.name(&s.schema).filter(|n| wanted.contains(n)) {
                m.entry(n).or_default().push(i);
            }
        }
        Self(m)
    }

    fn read<T: PresetValue>(&self, s: &Stream, name: &str, bound: Bound, out: &mut T, problems: &mut Vec<String>) {
        let found = self.0.get(name).map_or(&[][..], Vec::as_slice);
        let [i] = found else {
            return problems.push(format!("{name}: {} assets of that name (one expected)", found.len()));
        };
        let obj = &s.assets[*i].object;
        let class = &obj.type_desc(&s.schema).name;
        if class != T::CLASS {
            return problems.push(format!("{name}: a {class}, not a {}", T::CLASS));
        }
        match obj.get(&s.schema, "Default").and_then(T::from_ant) {
            Some(v) => match v.check(bound) {
                Ok(()) => *out = v,
                Err(why) => problems.push(format!("{name} = {v:?}: {why}")),
            },
            None => problems.push(format!("{name}: no Default of its type")),
        }
    }
}

impl CameraPresets {
    pub fn load(big_root: &Path) -> Result<(CameraPresets, Vec<String>)> {
        Ok(Self::from_stream(&super::tuning::anim_all(big_root)?))
    }

    pub fn from_stream(s: &Stream) -> (CameraPresets, Vec<String>) {
        let names = Names::of(s);
        let mut p = Self::DISC;
        let mut problems = Vec::new();
        p.read_fields(&names, s, &mut problems);
        p.cross_check(&mut problems);
        (p, problems)
    }

    pub fn check(s: &Stream) -> std::result::Result<(), String> {
        let (_, problems) = Self::from_stream(s);
        if problems.is_empty() { Ok(()) } else { Err(format!("camera presets: {}", problems.join("; "))) }
    }

    fn cross_check(&mut self, problems: &mut Vec<String>) {
        let d = Self::DISC;
        let size = 1.2 * (self.distance - self.distance_preset);
        if !(self.fov_min <= self.fov_max && self.fov_min + size > 0.0 && self.fov_max + size + 60.0 < 180.0) {
            problems.push(format!(
                "FLT_CameraFOVMinPreset {} / FLT_CameraFOVMaxPreset {} with FLT_CameraDistance {} − \
                 FLT_CameraDistancePreset {}: the FOV range is not ordered or leaves (0°, 180°)",
                self.fov_min, self.fov_max, self.distance, self.distance_preset
            ));
            (self.fov_min, self.fov_max, self.distance, self.distance_preset) =
                (d.fov_min, d.fov_max, d.distance, d.distance_preset);
        }
        let ratio = self.distance_preset / self.distance_master;
        let reach = [self.distance, self.distance_air, self.distance_grind, self.distance_far, self.distance_air_far]
            .into_iter()
            .chain([self.reverse_distance])
            .fold(0.0_f32, f32::max)
            + 3.0 * self.avalanche_max_distance_offset;
        let height = [self.player_offset_y, self.player_offset_grind_y, self.player_offset_y_far]
            .into_iter()
            .fold(0.0_f32, |m, y| m.max(y.abs()));
        if !(ratio * reach < FAR && ratio * height < FAR) {
            problems.push(format!(
                "FLT_CameraDistancePreset {} / FLT_CameraDistanceMaster {}: the 3P distances ({reach} m) or heights \
                 ({height} m) scaled by it reach the far plane",
                self.distance_preset, self.distance_master
            ));
            (self.distance_preset, self.distance_master) = (d.distance_preset, d.distance_master);
        }
        for k in 0..5 {
            let (lo_name, lo, hi_name, hi) = match k {
                0 => ("FLT_CameraNearPlaneGroundPreset", self.near_plane, "FLT_CameraFarPlanePreset", self.far_plane),
                1 => (
                    "FLT_CameraNearPlaneReverseAvalanchePreset",
                    self.near_plane_reverse,
                    "…FarPlanePreset",
                    self.far_plane,
                ),
                2 => (
                    "FLT_CameraLayerCarvingMinSpeedPreset",
                    self.layer_carving_min_speed,
                    "…Max…",
                    self.layer_carving_max_speed,
                ),
                3 => (
                    "FLT_CameraLayerLandMinSpeedIntoTerrainPreset",
                    self.layer_land_min_speed,
                    "…Max…",
                    self.layer_land_max_speed,
                ),
                _ => (
                    "FLT_CameraAvalancheMinAggregateMassPreset",
                    self.avalanche_mass_min,
                    "…Max…",
                    self.avalanche_mass_max,
                ),
            };
            if lo < hi {
                continue;
            }
            problems.push(format!("{lo_name} {lo} not below {hi_name} {hi}"));
            match k {
                0 => (self.near_plane, self.far_plane) = (d.near_plane, d.far_plane),
                1 => (self.near_plane_reverse, self.far_plane) = (d.near_plane_reverse, d.far_plane),
                2 => {
                    (self.layer_carving_min_speed, self.layer_carving_max_speed) =
                        (d.layer_carving_min_speed, d.layer_carving_max_speed)
                }
                3 => {
                    (self.layer_land_min_speed, self.layer_land_max_speed) =
                        (d.layer_land_min_speed, d.layer_land_max_speed)
                }
                _ => (self.avalanche_mass_min, self.avalanche_mass_max) = (d.avalanche_mass_min, d.avalanche_mass_max),
            }
        }
    }
}

#[cfg(test)]
mod tests;
