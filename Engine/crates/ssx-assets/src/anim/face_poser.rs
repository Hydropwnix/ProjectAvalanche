use anyhow::{Context, Result};
use ssx_formats::ant::Value;
use ssx_formats::crsf::SceneGraph;

use crate::anim_db::{Asset, AssetDb};
use crate::character::Srt;

pub const LIBRARY_POINTER: &str = "PTR_FacePoser";
pub const DEFAULT_WEIGHT_RANGE: f32 = 100.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FacePose {
    pub scale: Vec<(usize, [f32; 3])>,
    pub rotation: Vec<(usize, [f32; 4])>,
    pub translation: Vec<(usize, [f32; 3])>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FacePoser {
    pub library: String,
    pub weight_range: f32,
    pub slots: Vec<Option<usize>>,
    pub poses: Vec<FacePose>,
}

fn dof_names(lib: &Asset, field: &str) -> Vec<String> {
    lib.array(field)
        .iter()
        .map(|v| match v {
            Value::DataRef(Some(o)) => o.body.values.first().and_then(Value::as_str).unwrap_or_default().to_string(),
            other => other.as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

fn indices(lib: &Asset, field: &str) -> Vec<usize> {
    lib.array(field).iter().map(|v| v.as_i64().map_or(usize::MAX, |x| x as usize)).collect()
}

fn joint_nodes(rig: &SceneGraph, names: &[String]) -> Vec<Option<usize>> {
    names.iter().map(|n| n.rsplit_once('.').map_or(n.as_str(), |(j, _)| j)).map(|j| rig.find(j)).collect()
}

fn split<T: Copy>(
    values: &[T],
    dof: &[usize],
    counts: &[usize],
    nodes: &[Option<usize>],
    poses: usize,
) -> Result<Vec<Vec<(usize, T)>>> {
    anyhow::ensure!(values.len() == dof.len(), "{} values, {} DOF indices", values.len(), dof.len());
    anyhow::ensure!(counts.len() == poses, "{} pose counts for {poses} poses", counts.len());
    anyhow::ensure!(counts.iter().sum::<usize>() == values.len(), "the pose counts do not add up to the values");
    let mut out = Vec::with_capacity(poses);
    let mut at = 0;
    for &n in counts {
        let mut pose = Vec::with_capacity(n);
        for k in at..at + n {
            if let Some(node) = nodes.get(dof[k]).copied().flatten() {
                pose.push((node, values[k]));
            }
        }
        at += n;
        out.push(pose);
    }
    Ok(out)
}

impl FacePoser {
    pub fn load(db: &AssetDb, rig: &SceneGraph, floats: &[String]) -> Result<Option<Self>> {
        let Some(config) = db.character_config() else { return Ok(None) };
        let overrides = db.config_overrides(config);
        let Some(value) = overrides.get(LIBRARY_POINTER).and_then(|g| db.get(*g)) else { return Ok(None) };
        let Some(lib) = value.guid("FacePoseLibraryAsset").filter(|g| !g.is_null()).and_then(|g| db.get(g)) else {
            return Ok(None);
        };
        let weight_range = db
            .all_of_class("FacePoserRigOp")
            .find_map(|o| o.f32("WeightRange"))
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(DEFAULT_WEIGHT_RANGE);
        let poses = lib.int("FacePoseNumPoses").context("no FacePoseNumPoses")?.clamp(0, 256) as usize;
        let vec3 = |f: &str| -> Vec<[f32; 3]> {
            lib.array(f).iter().map(|v| if let Value::Vector3(x) = v { *x } else { [0.0; 3] }).collect()
        };
        let quat = |f: &str| -> Vec<[f32; 4]> {
            lib.array(f)
                .iter()
                .map(|v| match v {
                    Value::Quaternion(q) | Value::Vector4(q) => *q,
                    _ => [0.0, 0.0, 0.0, 1.0],
                })
                .collect()
        };
        let scale_nodes = joint_nodes(rig, &dof_names(&lib, "ScaleDofNameList"));
        let rotation_nodes = joint_nodes(rig, &dof_names(&lib, "QuaternionDofNameList"));
        let translation_nodes = joint_nodes(rig, &dof_names(&lib, "TranslationDofNameList"));
        let scale = split(
            &vec3("FacePoseScaleList"),
            &indices(&lib, "FacePoseScaleDofIndexList"),
            &indices(&lib, "FacePoseScalePoseOffsetList"),
            &scale_nodes,
            poses,
        )
        .context("the scale poses")?;
        let rotation = split(
            &quat("FacePoseQuaternionList"),
            &indices(&lib, "FacePoseQuaternionDofIndexList"),
            &indices(&lib, "FacePoseQuaternionPoseOffsetList"),
            &rotation_nodes,
            poses,
        )
        .context("the rotation poses")?;
        let translation = split(
            &vec3("FacePoseTranslationList"),
            &indices(&lib, "FacePoseTranslationDofIndexList"),
            &indices(&lib, "FacePoseTranslationPoseOffsetList"),
            &translation_nodes,
            poses,
        )
        .context("the translation poses")?;
        let prefix = format!("{}.", crate::rig_anim::FACE_POSER);
        let face_slots: Vec<usize> =
            floats.iter().enumerate().filter(|(_, f)| f.starts_with(&prefix)).map(|(i, _)| i).collect();
        let slots = (0..poses).map(|p| face_slots.get(p).copied()).collect();
        let poses = scale
            .into_iter()
            .zip(rotation)
            .zip(translation)
            .map(|((scale, rotation), translation)| FacePose { scale, rotation, translation })
            .collect();
        Ok(Some(Self { library: lib.name().to_string(), weight_range, slots, poses }))
    }

    pub fn joints(&self) -> usize {
        let mut nodes: Vec<usize> = self
            .poses
            .iter()
            .flat_map(|p| {
                p.scale
                    .iter()
                    .map(|e| e.0)
                    .chain(p.rotation.iter().map(|e| e.0))
                    .chain(p.translation.iter().map(|e| e.0))
            })
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        nodes.len()
    }

    // TODO(guess): each pose's weight is its FacePoser float over `WeightRange` (100), unclamped (the face clips run
    // from about −4 to 109), and the poses are added one after another in their order onto the joints' animated local pose: the translations and scales
    // as weighted offsets, the rotations as the identity nlerped towards the pose's quaternion by the weight,
    // multiplied on the right; the face poser rig op's update (the `FacePoserRigOp` class's) was not found in the
    // executable; settle: that update (its weight mapping, its rotation order, offsets against the library's bind
    // pose or the animated pose).
    pub fn apply(&self, pose: &mut [Srt], floats: &[f32]) {
        for (p, slot) in self.poses.iter().zip(&self.slots) {
            let w = slot.and_then(|i| floats.get(i)).map_or(0.0, |f| f / self.weight_range);
            if w == 0.0 || !w.is_finite() {
                continue;
            }
            for &(n, d) in &p.translation {
                if let Some(j) = pose.get_mut(n) {
                    for k in 0..3 {
                        j.translation[k] += w * d[k];
                    }
                }
            }
            for &(n, d) in &p.scale {
                if let Some(j) = pose.get_mut(n) {
                    for k in 0..3 {
                        j.scale[k] += w * d[k];
                    }
                }
            }
            for &(n, q) in &p.rotation {
                if let Some(j) = pose.get_mut(n) {
                    let step = ssx_formats::ant_anim::nlerp([0.0, 0.0, 0.0, 1.0], q, w);
                    j.rotation = ssx_formats::ant_anim::normalize(crate::rigamate::quat_mul(j.rotation, step));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joint() -> Srt {
        Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] }
    }

    fn poser() -> FacePoser {
        FacePoser {
            library: "test".into(),
            weight_range: 100.0,
            slots: vec![Some(1), Some(0)],
            poses: vec![
                FacePose {
                    scale: vec![(0, [0.5, 0.0, 0.0])],
                    rotation: Vec::new(),
                    translation: vec![(1, [0.0, 0.2, 0.0])],
                },
                FacePose {
                    scale: Vec::new(),
                    rotation: vec![(0, [0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2])],
                    translation: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn the_weights_scale_each_poses_offsets() {
        let mut pose = vec![joint(), joint()];
        poser().apply(&mut pose, &[0.0, 50.0]);
        assert_eq!(pose[0].scale, [1.25, 1.0, 1.0]);
        assert!((pose[1].translation[1] - 0.1).abs() < 1e-6);
        assert_eq!(pose[0].rotation, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_full_weight_turns_the_joint_by_the_poses_rotation_and_no_weight_leaves_it() {
        let mut pose = vec![joint(), joint()];
        poser().apply(&mut pose, &[100.0, 0.0]);
        assert!((pose[0].rotation[2] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5, "{:?}", pose[0].rotation);
        assert_eq!(pose[1], joint());
        let mut rest = vec![joint(), joint()];
        poser().apply(&mut rest, &[0.0, 0.0]);
        assert_eq!(rest, vec![joint(), joint()]);
    }

    #[test]
    fn the_pose_lists_are_cut_by_their_counts() {
        let nodes = [Some(4), None, Some(6)];
        let got = split(&[1, 2, 3], &[0, 1, 2], &[2, 0, 1], &nodes, 3).unwrap();
        assert_eq!(got, vec![vec![(4, 1)], vec![], vec![(6, 3)]]);
        assert!(split(&[1, 2], &[0, 1], &[1, 0], &nodes, 2).is_err());
    }
}
