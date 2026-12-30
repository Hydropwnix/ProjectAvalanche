use bevy::math::Vec3;
use ssx_assets::character::Srt;
use ssx_assets::rig_anim::{RigClip, RigPose};
use ssx_assets::rigamate::RigamateRig;
use ssx_formats::crsf::SceneGraph;
use ssx_physics::SIM_HZ;

use super::spec::ClipMode;
use crate::rider::anim::{JointRecord, interpolate_records, world_records};

// PORT(choice): a view that falls more than one second (30 updates) behind its clock — a stalled frame, a window
// moved — starts its histories over at the current update instead of running every update it missed; the console had
// no model view.
const MAX_CATCH_UP: u64 = SIM_HZ as u64;

pub(super) struct RigPass {
    rigamate: RigamateRig,
    slots: Vec<Option<usize>>,
    floats: usize,
    step: Option<u64>,
    records: [Vec<JointRecord>; 2],
}

impl RigPass {
    pub fn load(
        big_root: &std::path::Path,
        rig: &SceneGraph,
        bind: &[Srt],
        stand_in: &str,
        notes: &mut Vec<String>,
    ) -> Result<RigPass, String> {
        let floats = ssx_assets::rig_anim::float_dofs(big_root).map_err(|e| format!("the rig's floats: {e:#}"))?;
        let (rigamate, problems) = RigamateRig::load(big_root, rig, bind, stand_in)
            .map_err(|e| format!("{stand_in}: its Rigamate programs: {e:#}"))?;
        notes.extend(problems);
        let slots = rigamate.float_names.iter().map(|n| floats.iter().position(|f| f == n)).collect();
        Ok(RigPass { rigamate, slots, floats: floats.len(), step: None, records: [Vec::new(), Vec::new()] })
    }

    fn run(&mut self, (graph, bind): (&SceneGraph, &[Srt]), clip: Option<(&RigClip, ClipMode)>, k: u64) {
        let mut pose = RigPose { nodes: bind.to_vec(), floats: vec![0.0; self.floats] };
        if let Some((clip, mode)) = clip {
            let frame = match mode {
                ClipMode::Hold { seconds } => clip.frame_at(seconds, false),
                ClipMode::Loop => clip.frame_at(k as f32 / SIM_HZ, true),
            };
            clip.sample_pose_into(frame, &mut pose);
        }
        let floats: Vec<f32> = self.slots.iter().map(|s| s.map_or(0.0, |i| pose.floats[i])).collect();
        self.rigamate.apply(&mut pose.nodes, &floats);
        let newest = world_records(graph, &pose.nodes, Vec3::ZERO);
        self.records.swap(0, 1);
        self.records[1] = newest;
    }

    pub fn records(
        &mut self,
        rig: (&SceneGraph, &[Srt]),
        clip: Option<(&RigClip, ClipMode)>,
        seconds: f32,
        out: &mut Vec<JointRecord>,
    ) {
        let now = seconds.max(0.0) * SIM_HZ;
        let target = now.floor() as u64;
        let still = !matches!(clip, Some((_, ClipMode::Loop)));
        match self.step {
            Some(_) if still => {}
            Some(s) if target >= s && target - s <= MAX_CATCH_UP => {
                for k in s + 1..=target {
                    self.run(rig, clip, k);
                }
            }
            _ => {
                self.rigamate.reset_history();
                let first = target.saturating_sub(1);
                self.run(rig, clip, first);
                self.run(rig, clip, target);
            }
        }
        self.step = Some(target);
        let frac = if still { 1.0 } else { now - target as f32 };
        interpolate_records(&self.records[0], &self.records[1], frac, out);
    }
}
