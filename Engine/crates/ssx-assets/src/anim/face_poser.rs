use std::path::Path;

use anyhow::{Context, Result, ensure};
use ssx_formats::ant::Value;
use ssx_formats::ant_anim::nlerp;
use ssx_formats::crsf::SceneGraph;

use crate::anim_db::{Asset, AssetDb};
use crate::character::Srt;
use crate::rig_anim::{FACE_POSER, RIG_BUNDLE, has_bundle};
use crate::rigamate::quat_mul;

pub const LIBRARY_POINTER: &str = "PTR_FacePoser";
const WEIGHT_RANGE: f32 = 100.0;
const MAX_POSES: usize = 1024;

type Dofs<T> = Vec<(usize, T)>;

#[derive(Clone, Debug, Default, PartialEq)]
struct FacePose {
    scale: Dofs<[f32; 3]>,
    rotation: Dofs<[f32; 4]>,
    translation: Dofs<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FacePoser {
    pub library: String,
    bind: FacePose,
    poses: Vec<FacePose>,
    weights: Vec<usize>,
    per_weight: f32,
}

impl FacePoser {
    pub fn of_character(
        big_root: &Path,
        db: &AssetDb,
        [name, face_set]: [&str; 2],
        rig: &SceneGraph,
        floats: &[String],
    ) -> Result<Option<(Self, Vec<String>)>> {
        // PORT(choice): a package's character whose look binds to another rider's face offsets takes that rider's
        // face pose library: its bind pose holds that rider's `Offset_<joint>` translations (within 6 mm on all 19
        // riders), so the look keeps its shape; the console's riders each have their own library and face offsets
        let own = format!("{face_set}.cba");
        if face_set != name && has_bundle(big_root, &own) {
            return Self::load(&AssetDb::load(big_root, &[RIG_BUNDLE, &own])?, rig, floats);
        }
        Self::load(db, rig, floats)
    }

    pub fn load(db: &AssetDb, rig: &SceneGraph, floats: &[String]) -> Result<Option<(Self, Vec<String>)>> {
        let Some(config) = db.character_config() else { return Ok(None) };
        let Some(value) = db.config_overrides(config).get(LIBRARY_POINTER).and_then(|g| db.get(*g)) else {
            return Ok(None);
        };
        let Some(library) = value.guid("FacePoseLibraryAsset") else { return Ok(None) };
        let library = db.get(library).with_context(|| format!("{}: its library is not loaded", value.name()))?;
        let range = db.all_of_class("FacePoserRigOp").find_map(|o| o.f32("WeightRange")).unwrap_or(WEIGHT_RANGE);
        ensure!(range.is_finite() && range > 0.0, "FacePoserRigOp: a weight range of {range}");
        let (poser, missing) =
            Self::of_library(&library, rig, floats, range).with_context(|| library.name().to_string())?;
        Ok(Some((poser, missing)))
    }

    fn of_library(library: &Asset, rig: &SceneGraph, floats: &[String], range: f32) -> Result<(Self, Vec<String>)> {
        let count = library.int("FacePoseNumPoses").and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        ensure!((1..=MAX_POSES).contains(&count), "{count} poses");
        let prefix = format!("{FACE_POSER}.");
        let weights: Vec<usize> =
            floats.iter().enumerate().filter(|f| f.1.starts_with(&prefix)).map(|f| f.0).take(count).collect();
        ensure!(weights.len() == count, "{count} poses, {} weights in the rig", weights.len());
        let mut missing = Vec::new();
        let mut kind = |names: &str| -> Result<Vec<Option<usize>>> {
            let names =
                library.array(names).iter().map(dof_name).collect::<Option<Vec<_>>>().context(names.to_string())?;
            Ok(names
                .iter()
                .map(|n| {
                    let node = n.rsplit_once('.').and_then(|(joint, _)| rig.find(joint));
                    if node.is_none() {
                        missing.push(n.to_string());
                    }
                    node
                })
                .collect())
        };
        let (scale, rotation, translation) =
            (kind("ScaleDofNameList")?, kind("QuaternionDofNameList")?, kind("TranslationDofNameList")?);
        let bind = FacePose {
            scale: bind_pose(library, "Scale", &scale, vec3)?,
            rotation: bind_pose(library, "Quaternion", &rotation, quaternion)?,
            translation: bind_pose(library, "Translation", &translation, vec3)?,
        };
        let poses = poses(library, "Scale", &scale, count, vec3)?
            .into_iter()
            .zip(poses(library, "Quaternion", &rotation, count, quaternion)?)
            .zip(poses(library, "Translation", &translation, count, vec3)?)
            .map(|((scale, rotation), translation)| FacePose { scale, rotation, translation })
            .collect();
        let library = library.name().to_string();
        Ok((Self { library, bind, poses, weights, per_weight: 1.0 / range }, missing))
    }

    pub fn len(&self) -> usize {
        self.poses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    pub fn joints(&self) -> Vec<usize> {
        let b = &self.bind;
        let mut nodes: Vec<usize> = b
            .scale
            .iter()
            .map(|d| d.0)
            .chain(b.rotation.iter().map(|d| d.0))
            .chain(b.translation.iter().map(|d| d.0))
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        nodes
    }

    pub fn apply(&self, nodes: &mut [Srt], floats: &[f32]) {
        for &(n, v) in &self.bind.scale {
            nodes[n].scale = v;
        }
        for &(n, v) in &self.bind.rotation {
            nodes[n].rotation = v;
        }
        for &(n, v) in &self.bind.translation {
            nodes[n].translation = v;
        }
        for (pose, &slot) in self.poses.iter().zip(&self.weights) {
            let w = (floats.get(slot).copied().unwrap_or(0.0) * self.per_weight).clamp(0.0, 1.0);
            if w == 0.0 || w.is_nan() {
                continue;
            }
            for &(n, d) in &pose.scale {
                add(&mut nodes[n].scale, d, w);
            }
            for &(n, q) in &pose.rotation {
                nodes[n].rotation = quat_mul(nlerp([0.0, 0.0, 0.0, 1.0], q, w), nodes[n].rotation);
            }
            for &(n, d) in &pose.translation {
                add(&mut nodes[n].translation, d, w);
            }
        }
    }
}

fn add(v: &mut [f32; 3], d: [f32; 3], w: f32) {
    for (v, d) in v.iter_mut().zip(d) {
        *v += d * w;
    }
}

fn dof_name(v: &Value) -> Option<&str> {
    match v {
        Value::DataRef(Some(o)) => o.body.values.first().and_then(Value::as_str),
        v => v.as_str(),
    }
}

fn vec3(v: &Value) -> Option<[f32; 3]> {
    match v {
        Value::Vector3(v) => Some(*v),
        Value::Vector4(v) => Some([v[0], v[1], v[2]]),
        _ => None,
    }
    .filter(|v| v.iter().all(|x| x.is_finite()))
}

fn quaternion(v: &Value) -> Option<[f32; 4]> {
    match v {
        Value::Quaternion(q) | Value::Vector4(q) => Some(*q),
        _ => None,
    }
    .filter(|q| q.iter().all(|x| x.is_finite()) && q.iter().any(|x| *x != 0.0))
}

fn values<T>(library: &Asset, field: &str, read: fn(&Value) -> Option<T>) -> Result<Vec<T>> {
    library
        .array(field)
        .iter()
        .map(read)
        .collect::<Option<_>>()
        .with_context(|| format!("{field}: a value is unusable"))
}

fn bind_pose<T>(
    library: &Asset,
    kind: &str,
    nodes: &[Option<usize>],
    read: fn(&Value) -> Option<T>,
) -> Result<Dofs<T>> {
    let values = values(library, &format!("BindPose{kind}List"), read)?;
    ensure!(values.len() == nodes.len(), "{} {kind} DOFs, a bind pose of {}", nodes.len(), values.len());
    Ok(nodes.iter().zip(values).filter_map(|(n, v)| Some(((*n)?, v))).collect())
}

fn poses<T: Copy>(
    library: &Asset,
    kind: &str,
    nodes: &[Option<usize>],
    count: usize,
    read: fn(&Value) -> Option<T>,
) -> Result<Vec<Dofs<T>>> {
    let field = |suffix: &str| format!("FacePose{kind}{suffix}");
    let index = |v: &Value| v.as_i64().and_then(|i| usize::try_from(i).ok());
    let values = values(library, &field("List"), read)?;
    let dofs = self::values(library, &field("DofIndexList"), index)?;
    let sizes = self::values(library, &field("PoseOffsetList"), index)?;
    cut(&values, &dofs, &sizes, nodes, count).with_context(|| field("List"))
}

fn cut<T: Copy>(
    values: &[T],
    dofs: &[usize],
    sizes: &[usize],
    nodes: &[Option<usize>],
    count: usize,
) -> Result<Vec<Dofs<T>>> {
    ensure!(values.len() == dofs.len(), "{} values for {} DOFs", values.len(), dofs.len());
    ensure!(sizes.len() == count, "{} poses of {count}", sizes.len());
    let total = sizes.iter().try_fold(0usize, |a, n| a.checked_add(*n));
    ensure!(total == Some(values.len()), "the poses hold {total:?} values of {}", values.len());
    let mut all = values.iter().zip(dofs);
    sizes
        .iter()
        .map(|&n| {
            all.by_ref()
                .take(n)
                .map(|(v, &d)| nodes.get(d).map(|node| node.map(|n| (n, *v))).with_context(|| format!("DOF {d}")))
                .filter_map(Result::transpose)
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests;
