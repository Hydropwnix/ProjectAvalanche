use std::path::Path;

use bevy::prelude::{Quat, Transform, Vec3};
use ssx_assets::content::GameContent;
use ssx_assets::content::resolve::MaterialUse;
use ssx_content::map::PropLook;
use ssx_content::{ContentId, Kind, material};

pub use super::light::{STUDIO_NAME, VIEW_LIGHTING};
use super::load::Loaded;
use super::spec::{Orbit, Subject, ViewSpec};
use ssx_bevy_render::objects::{LoadedPart, gltf_default, part_from_mesh};

pub const MAX_LOD: usize = 99;
pub const MAX_NODE_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewDraw {
    Subject(Subject),
    MapProp { map: ContentId, node: String },
}

impl std::fmt::Display for PreviewDraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PreviewDraw::Subject(s) => s.fmt(f),
            PreviewDraw::MapProp { map, node } => write!(f, "{map} prop {}", ssx_core::text::quoted(node)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewLight {
    Preset(Option<ContentId>),
    Studio,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSpec {
    pub draw: PreviewDraw,
    pub light: PreviewLight,
    pub orbit: Orbit,
    pub lod: usize,
}

impl PreviewSpec {
    pub fn checked(self) -> Result<PreviewSpec, String> {
        let lighting = match &self.light {
            PreviewLight::Preset(id) => id.clone(),
            PreviewLight::Studio => None,
        };
        let orbit = self.orbit.checked()?;
        let draw = match self.draw {
            PreviewDraw::Subject(subject) => {
                let spec = ViewSpec { subject, clip: None, lighting, orbit }.checked()?;
                PreviewDraw::Subject(spec.subject)
            }
            PreviewDraw::MapProp { map, node } => {
                if map.kind() != Kind::Map {
                    return Err(format!("{map} is not a map"));
                }
                if let Some(id) = lighting.as_ref().filter(|id| id.kind() != Kind::Lighting) {
                    return Err(format!("{id} is not a lighting preset"));
                }
                if node.is_empty() || node.len() > MAX_NODE_BYTES || node.chars().any(char::is_control) {
                    return Err(format!("a prop's node path is 1 … {MAX_NODE_BYTES} bytes without control characters"));
                }
                PreviewDraw::MapProp { map, node }
            }
        };
        if self.lod > MAX_LOD {
            return Err(format!("LOD {} asked; a model names LODs 0 … {MAX_LOD}", self.lod));
        }
        Ok(PreviewSpec { draw, light: self.light, orbit, lod: self.lod })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadReport {
    pub notes: Vec<String>,
    pub triangles: u64,
}

impl LoadReport {
    pub(super) fn of(l: &Loaded) -> LoadReport {
        LoadReport { notes: l.notes.clone(), triangles: l.cost.triangles }
    }
}

pub(super) fn map_prop(
    big_root: &Path,
    map: &ContentId,
    node: &str,
    lod: usize,
    notes: &mut Vec<String>,
) -> Result<(Vec<LoadedPart>, Transform), String> {
    let content = GameContent::of(big_root);
    let found = content.map(map).map_err(|e| e.to_string())?;
    let props = &found.value.definition.props;
    let Some(k) = props.iter().position(|p| p.node == node) else {
        return Err(format!("{map}: no prop's node is {}", ssx_core::text::quoted(node)));
    };
    let prop = &props[k];
    // PORT(choice): a map's prop is drawn with its placement's rotation and scale, not its position: the views' lights
    // are directional and hold no local light, so where the prop stands changes nothing in a picture of it alone, and
    // the camera's target stays the prop's (a map's coordinates reach thousands of metres; a camera target is within
    // 1000 m of the origin). The console had no preview.
    let [x, y, z, w] = prop.placement.rotation;
    let place = Transform {
        translation: Vec3::ZERO,
        rotation: Quat::from_xyzw(x, y, z, w),
        scale: Vec3::from_array(prop.placement.scale),
    };
    if (prop.ao - 1.0).abs() > f32::EPSILON {
        notes.push(format!(
            "{node}: its ava_ao {} is the level's per-placement value and is not drawn in a preview (drawn at 1.0)",
            prop.ao
        ));
    }
    let parts = match &prop.look {
        PropLook::Object(object) => super::load::object_parts(big_root, object, lod, notes)?,
        PropLook::Mesh { .. } => {
            if lod > 0 {
                return Err(format!("{node}: a map's own mesh has one LOD (LOD 0); LOD {lod} was asked"));
            }
            let own = props[..k].iter().filter(|p| matches!(p.look, PropLook::Mesh { .. })).count();
            own_mesh(big_root, &content, &found, own, prop.material.as_ref(), notes)?
        }
    };
    Ok((parts, place))
}

fn own_mesh(
    big_root: &Path,
    content: &GameContent,
    found: &ssx_assets::content::resolve::Found<ssx_content::map::Map>,
    own: usize,
    material: Option<&ContentId>,
    notes: &mut Vec<String>,
) -> Result<Vec<LoadedPart>, String> {
    let id = &found.id;
    let Some(p) = &found.value.props else { return Err(format!("{id}: its scene holds no prop mesh")) };
    let range = p.ranges.get(own).cloned().ok_or_else(|| format!("{id}: own mesh {own} has no parts"))?;
    let bound = material.map(|mid| (mid, content.material(mid, MaterialUse::Objects)));
    let parts = p.model.lods.first().map(|l| &l.parts[..]).unwrap_or_default();
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate().filter(|(i, _)| range.contains(i)) {
        let gltf = |notes: &mut Vec<String>| {
            let source = part.material.and_then(|s| p.model.materials.get(s)).cloned().unwrap_or_else(gltf_default);
            let (def, problems) = material::from_gltf(id, &source, part.material.unwrap_or(0));
            notes.extend(problems.into_iter().map(|n| format!("{id}: {n}")));
            def
        };
        let def = match &bound {
            Some((_, Ok(def))) => (*def.value).clone(),
            Some((mid, Err(e))) => {
                notes.push(format!("{id}: material {mid}: {e}; its glTF material is drawn"));
                gltf(notes)
            }
            None => gltf(notes),
        };
        let label = format!("{id} prop part {i}");
        out.push(part_from_mesh(big_root, (*part.mesh).clone(), &label, &def).map_err(|e| format!("{label}: {e:#}"))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> ContentId {
        s.parse().expect("a content id")
    }

    #[test]
    fn a_preview_spec_is_checked_as_a_view_is() {
        let ok = PreviewSpec {
            draw: PreviewDraw::Subject(Subject::Object { object: id("pkg:object/rock") }),
            light: PreviewLight::Studio,
            orbit: Orbit::default(),
            lod: 2,
        };
        assert!(ok.clone().checked().is_ok());
        let wrong_kind =
            PreviewSpec { draw: PreviewDraw::Subject(Subject::Object { object: id("pkg:model/rock") }), ..ok.clone() };
        assert!(wrong_kind.checked().is_err());
        assert!(PreviewSpec { lod: MAX_LOD + 1, ..ok.clone() }.checked().is_err());
        let nan = Orbit { yaw: f32::NAN, ..Orbit::default() };
        assert!(PreviewSpec { orbit: nan, ..ok.clone() }.checked().is_err());
        let light = PreviewLight::Preset(Some(id("ssx:material/x")));
        assert!(PreviewSpec { light, ..ok.clone() }.checked().is_err());
        let prop = |map: &str, node: &str| PreviewSpec {
            draw: PreviewDraw::MapProp { map: id(map), node: node.into() },
            ..ok.clone()
        };
        assert!(prop("pkg:map/course", "flare").checked().is_ok());
        assert!(prop("pkg:object/course", "flare").checked().is_err());
        assert!(prop("pkg:map/course", "").checked().is_err());
        assert!(prop("pkg:map/course", "a\nb").checked().is_err());
        assert!(prop("pkg:map/course", &"n".repeat(MAX_NODE_BYTES + 1)).checked().is_err());
    }
}
