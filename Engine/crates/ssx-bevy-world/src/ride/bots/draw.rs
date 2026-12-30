use bevy::prelude::{Assets, Mat4, Query, ResMut, Transform, Vec3, Visibility, debug, info};
use bevy::render::storage::ShaderBuffer;
use ssx_assets::character::model_matrix;
use ssx_assets::ghosts::GhostRig;

use super::{BotVisual, record_transform};
use crate::rider::anim::JointRecord;

pub(in crate::ride::bots) fn board_transform(rig: &GhostRig, board: usize, w: &JointRecord) -> Transform {
    let m = Mat4::from_scale_rotation_translation(w.s, w.q, w.p);
    let b0 = Mat4::from_cols_array_2d(&model_matrix(&rig.rig, &rig.bind, board));
    Transform::from_matrix(m * b0.inverse())
}

#[derive(bevy::ecs::system::SystemParam)]
pub(in crate::ride::bots) struct RacerDraw<'w, 's> {
    lights: ResMut<'w, ssx_bevy_render::lighting::local::DynamicLocalLights>,
    transforms: Query<'w, 's, &'static mut Transform>,
    visibility: Query<'w, 's, &'static mut Visibility>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
}

#[derive(Clone, Copy)]
pub(in crate::ride::bots) struct FrameFacts {
    pub(in crate::ride::bots) view: Option<(Vec3, f32)>,
    pub(in crate::ride::bots) night: bool,
    pub(in crate::ride::bots) steps: u64,
}

impl RacerDraw<'_, '_> {
    pub(in crate::ride::bots) fn hide(&mut self, v: &BotVisual) {
        if let Ok(mut vis) = self.visibility.get_mut(v.root) {
            *vis = Visibility::Hidden;
        }
    }

    pub(in crate::ride::bots) fn holo(&mut self, v: &mut BotVisual) {
        if let Some(f) = v.frame.as_mut() {
            f.set_holo(v.holo, &mut self.buffers);
        }
        if let Some(g) = v.ghost.as_mut() {
            g.set_hologlitch(v.holo, &mut self.buffers);
        }
    }

    pub(in crate::ride::bots) fn tint(&mut self, v: &mut BotVisual) {
        let Some(g) = v.ghost.as_mut() else { return };
        g.set_tint(ssx_physics::session::bots::ribbon::tint_colour(v.tint, v.alpha), &mut self.buffers);
    }

    pub(in crate::ride::bots) fn place(
        &mut self,
        who: &str,
        v: &mut BotVisual,
        records: &[JointRecord],
        facts: FrameFacts,
        lamp_on: bool,
        shown: bool,
    ) -> (Option<JointRecord>, Option<JointRecord>) {
        if let Ok(mut vis) = self.visibility.get_mut(v.root) {
            *vis = if shown { Visibility::Inherited } else { Visibility::Hidden };
        }
        let traj = v.rig.rig.find("AITrajectory").and_then(|i| records.get(i)).copied();
        let metric = facts.view.map(|view| {
            let joints = v.bound_joints.iter().filter_map(|&j| records.get(j)).map(|r| r.p);
            let (centre, radius) = ssx_bevy_render::objects::game_object_bounds(joints, v.model_box.0, v.model_box.1);
            ssx_bevy_render::objects::size_metric(centre, radius, view)
        });
        let lod = match metric {
            Some(m) => ssx_bevy_render::objects::select_lod(&v.thresholds, m),
            None => Some(0),
        };
        let lod = lod.filter(|&k| k < v.lods.len());
        if lod != v.lod {
            debug!("{who} ({}): LOD {lod:?} (size metric {metric:.3?}) at {:.1?}", v.name, traj.map(|t| t.p));
            v.lod = lod;
        }
        for (i, &e) in v.lods.iter().enumerate() {
            if let Ok(mut vis) = self.visibility.get_mut(e) {
                *vis = if Some(i) == lod { Visibility::Inherited } else { Visibility::Hidden };
            }
        }
        for (&entity, r) in v.nodes.iter().zip(records) {
            if let Ok(mut tr) = self.transforms.get_mut(entity) {
                *tr = record_transform(r);
            }
        }
        if let (Some(e), Some(board)) = (v.board, v.rig.board)
            && let Some(w) = records.get(board)
            && let Ok(mut tr) = self.transforms.get_mut(e)
        {
            *tr = board_transform(&v.rig, board, w);
        }
        let board = v.rig.board.and_then(|i| records.get(i)).copied();
        if lamp_on != v.lamp_on {
            info!("{who} ({}): head lamp {}", v.name, if lamp_on { "on (BotHeadlampOn)" } else { "off" });
            v.lamp_on = lamp_on;
        }
        if lamp_on && !ssx_bevy_render::post::env_is("SSX_BOT_LAMP", "off") {
            for lamp in lod.and_then(|i| v.lamps.get(i)).into_iter().flatten() {
                let Some(joint) = records.get(lamp.joint).filter(|_| lamp.light.enable) else { continue };
                let r = crate::rider::skin::compose(joint, &lamp.local);
                if facts.steps.is_multiple_of(30) {
                    debug!("{who} ({}): lamp at {:.1} towards {:.2}", v.name, r.p, r.q * Vec3::NEG_Z);
                }
                self.lights.lights.push(ssx_bevy_render::lighting::local::DynamicLight {
                    world: bevy::math::Affine3A::from_scale_rotation_translation(r.s, r.q, r.p),
                    light: lamp.light.clone(),
                    factor: 1.0,
                });
            }
        }
        (board, traj)
    }
}
