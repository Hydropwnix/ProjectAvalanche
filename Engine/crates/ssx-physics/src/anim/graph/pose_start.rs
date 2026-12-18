use anyhow::{Context, Result, ensure};
use ssx_assets::anim_leaf::LAYER_WEIGHT_EPS;
use ssx_assets::anim_pose::{AnimPose, PoseMask, PoseRig, blend_masked};
use ssx_formats::ant::Value;

pub const RIDER_ROOT: &str = "layer_pose_stateflow";

pub struct PoseStartLayer {
    mask: PoseMask,
    weight: String,
}

impl PoseStartLayer {
    pub fn load(db: &ssx_assets::anim_db::AssetDb, rig: &PoseRig) -> Result<Self> {
        let root = db.by_name(RIDER_ROOT).with_context(|| format!("no {RIDER_ROOT}"))?;
        ensure!(root.is("LayersControllerAsset"), "{RIDER_ROOT} is a {}", root.class());
        let at = |field: &str| root.array(field).get(1).and_then(Value::as_guid).filter(|g| !g.is_null());
        let pose = at("ControllerAssets").and_then(|g| db.get(g)).context("the rider's root has no layer 1")?;
        ensure!(pose.is("GameStatePoseControllerAsset"), "the rider's root's layer 1 is a {}", pose.class());
        ensure!(pose.guid("PosePointerAsset").is_some(), "{} has no pose pointer", pose.name());
        let weight = at("SignalAssets").and_then(|g| db.get(g)).context("the pose layer has no signal")?;
        let mask = at("BlendMaskControllers")
            .and_then(|g| ssx_assets::anim_graph::Mask::load(db, g))
            .context("the pose layer has no mask list")?;
        let mode =
            root.array("BlendModes").get(1).and_then(Value::as_i64).context("the pose layer has no blend mode")?;
        ensure!(mode == 0, "the pose layer's blend mode is {mode}");
        Ok(Self { mask: rig.mask(&mask), weight: weight.name().to_string() })
    }

    pub fn new(mask: PoseMask, weight: &str) -> Self {
        Self { mask, weight: weight.to_string() }
    }

    pub fn weight(&self) -> &str {
        &self.weight
    }

    pub fn apply(&self, out: &mut AnimPose, pose: Option<&AnimPose>, w: f32) {
        if let Some(p) = pose
            && w.abs() > LAYER_WEIGHT_EPS
        {
            blend_masked(out, p, w, Some(&self.mask));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_assets::character::Srt;
    use ssx_assets::rig_anim::RigPose;

    fn pose(x: f32) -> AnimPose {
        let srt = |x: f32| Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [x, 0.0, 0.0] };
        AnimPose::full(RigPose { nodes: vec![srt(x), srt(x)], floats: vec![x] })
    }

    fn layer() -> PoseStartLayer {
        PoseStartLayer::new(PoseMask { nodes: vec![[0.0; 3], [1.0; 3]], floats: vec![1.0] }, "FLT_PoseWeight")
    }

    #[test]
    fn the_layer_poses_nothing_before_the_first_hand_back() {
        let mut out = pose(0.0);
        layer().apply(&mut out, None, 1.0);
        assert_eq!(out, pose(0.0));
    }

    #[test]
    fn the_hand_back_shows_the_held_pose_and_the_mask_keeps_the_trajectory() {
        let mut out = pose(0.0);
        layer().apply(&mut out, Some(&pose(1.0)), 1.0);
        assert_eq!(out.pose.nodes[0].translation[0], 0.0);
        assert_eq!(out.pose.nodes[1].translation[0], 1.0);
        assert_eq!(out.pose.floats[0], 1.0);
    }

    #[test]
    fn the_layer_blends_by_its_weight_above_two_to_the_minus_16() {
        let held = pose(1.0);
        let mut out = pose(0.0);
        layer().apply(&mut out, Some(&held), 0.6);
        assert!((out.pose.nodes[1].translation[0] - 0.6).abs() < 1e-6);
        for w in [0.0, LAYER_WEIGHT_EPS, -LAYER_WEIGHT_EPS] {
            let mut out = pose(0.0);
            layer().apply(&mut out, Some(&held), w);
            assert_eq!(out, pose(0.0), "weight {w}");
        }
        let mut out = pose(0.0);
        layer().apply(&mut out, Some(&held), 2.0 * LAYER_WEIGHT_EPS);
        assert!(out.pose.nodes[1].translation[0] > 0.0);
        assert_eq!(LAYER_WEIGHT_EPS, 2f32.powi(-16));
    }
}
