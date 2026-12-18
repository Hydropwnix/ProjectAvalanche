use bevy::prelude::*;
use ssx_assets::anim_eval::blend_new_weight;
use ssx_assets::anim_graph::Blend;

use super::collision::post_update_near;
use super::noise::blend_eye;
use super::{CameraNoise, Chase, NisRig, Snapshot, StepContext};
use crate::camera::graph::{Channels, Inputs};

pub(super) struct EntryBlend {
    slave: Box<Chase>,
    blend: Blend,
    elapsed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Weights {
    trajectory: (f32, f32),
    eye: (f32, f32),
    interest: f32,
    fov: f32,
    near: f32,
}

impl Weights {
    fn at(blend: &Blend, t: f32) -> Self {
        let w = |layout: &str, dof: usize| {
            let set = blend.dof_curves.as_ref().and_then(|c| c.sets.iter().find(|s| s.layout == layout));
            set.map_or(t, |s| s.weight(dof, t))
        };
        Self {
            trajectory: (w("Trajectory", 0), w("Trajectory", 1)),
            eye: (w("CameraEye", 0), w("CameraEye", 1)),
            interest: w("Interest", 0),
            fov: w("Lens", 0),
            near: w("ClipPlanes", 0),
        }
    }
}

fn nlerp(a: Quat, b: Quat, w: f32) -> Quat {
    blend_eye((a, Vec3::ZERO), (b, Vec3::ZERO), w).0
}

fn blend_channels(
    old: &Channels,
    old_eye: (Quat, Vec3),
    old_near: f32,
    new: &NisRig,
    w: Weights,
) -> (Channels, (Quat, Vec3), f32) {
    let (q, t) = new.trajectory;
    let rig = Channels {
        position: old.position.lerp(t, w.trajectory.1),
        rotation: nlerp(old.rotation, q, w.trajectory.0),
        interest: old.interest.lerp(new.interest, w.interest),
        fov_deg: old.fov_deg + (new.fov_deg - old.fov_deg) * w.fov,
    };
    let eye = (nlerp(old_eye.0, new.eye.0, w.eye.0), old_eye.1.lerp(new.eye.1, w.eye.1));
    let near = new.near.map_or(old_near, |n| old_near + (n - old_near) * w.near);
    (rig, eye, near)
}

impl EntryBlend {
    pub(super) fn new(mut slave: Chase, blend: Blend) -> Self {
        slave.exit();
        Self { slave: Box::new(slave), blend, elapsed: 0.0 }
    }
}

fn done(blend: &Blend, elapsed: f32, dt: f32) -> bool {
    blend.blend_time - elapsed <= dt || blend_new_weight(blend, elapsed) >= 0.99
}

impl Chase {
    pub(super) fn exit(&mut self) {
        self.exited = true;
        self.graph.flow.exit(&mut self.shared);
    }

    pub(super) fn entry_update(
        &mut self,
        ctx: StepContext,
        i: &Inputs,
        dt: f32,
        clip: Option<&CameraNoise>,
        nis: &NisRig,
    ) -> Option<Snapshot> {
        let e = self.entry.as_mut()?;
        if done(&e.blend, e.elapsed, dt) {
            info!("chase camera: the entry blend into the NIS ends at step {} ({} ticks)", ctx.steps, e.elapsed);
            if let Some(mut e) = self.entry.take() {
                self.take_tags_of(&mut e.slave);
            }
            return None;
        }
        let dt = dt.max(0.0);
        if e.elapsed > 0.0 {
            e.slave.start.nis_active = true;
        }
        let slave = &mut e.slave;
        (slave.shared, slave.meta, slave.ticks_since_collision) = (self.shared, self.meta, self.ticks_since_collision);
        slave.update(ctx, i, dt, clip);
        (self.shared, self.meta, self.ticks_since_collision) = (slave.shared, slave.meta, slave.ticks_since_collision);
        e.elapsed += dt;
        let w = Weights::at(&e.blend, blend_new_weight(&e.blend, e.elapsed));
        let s = &mut e.slave;
        let (rig, eye, near) = blend_channels(&s.rig, s.eye, i.presets.near_plane, nis, w);
        let near = post_update_near(ctx.collision, rig.position, rig.rotation, rig.fov_deg, near);
        (s.rig, s.eye, s.near, s.previous) = (rig, eye, near, Some(rig.position));
        Some(s.view())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CamNode, MetaState};
    use super::*;
    use crate::camera::graph::{CameraPresets, Shared};
    use ssx_assets::anim_graph::{DofCurves, DofSetCurve};

    fn camera_gameplay_to_nis() -> Blend {
        let set = |layout: &str, curve: [u8; 4]| DofSetCurve {
            layout: layout.into(),
            for_each: false,
            curves: vec![curve],
            inherited: vec![0],
        };
        let smooth = [0x00, 0xFF, 0x6A, 0x95];
        Blend {
            class: "TimeScaleBlendAsset".into(),
            blend_time: 40.0,
            dof_curves: Some(DofCurves {
                sets: vec![
                    set("Trajectory", smooth),
                    set("CameraArm", [0x00, 0x00, 0x6A, 0x95]),
                    set("CameraEye", smooth),
                    set("Interest", smooth),
                    set("Lens", smooth),
                    set("ClipPlanes", smooth),
                ],
            }),
            ..Blend::cut()
        }
    }

    fn nis_rig() -> NisRig {
        NisRig {
            trajectory: (Quat::from_rotation_y(1.2), Vec3::new(10.0, 5.0, -3.0)),
            eye: (Quat::from_rotation_z(0.05), Vec3::new(0.02, -0.01, 0.0)),
            fov_deg: 40.0,
            interest: Vec3::new(1.0, 2.0, 3.0),
            near: Some(0.6),
            nis_orientation: Quat::IDENTITY,
            start_position: Vec3::ZERO,
        }
    }

    fn riding_at(x: f32) -> Inputs {
        Inputs {
            target_pos: Vec3::new(x, 0.0, 0.0),
            target_up: Vec3::Y,
            velocity: Vec3::new(0.5, 0.0, 0.0),
            speed: 15.0,
            ground_normal: Vec3::Y,
            lean: 0.0,
            airborne: false,
            wipeout: false,
            boosting: false,
            grinding: false,
            dead: false,
            track_finished: false,
            aggregate_mass: 0.0,
            bailed_by_avalanche: false,
            alive: true,
            heli_position: Vec3::ZERO,
            heli_interact: false,
            heli_time: 0.0,
            back_press: false,
            tutorial: crate::camera::graph::TutorialInputs::defaults(Quat::IDENTITY, &CameraPresets::DISC),
            presets: CameraPresets::DISC,
            qol: Default::default(),
        }
    }

    #[test]
    fn the_camera_blend_runs_nineteen_executions_then_the_nis_alone() {
        let b = camera_gameplay_to_nis();
        let mut e = 0.0;
        let mut weights = Vec::new();
        while !done(&b, e, 2.0) {
            e += 2.0;
            weights.push(blend_new_weight(&b, e));
        }
        assert_eq!(weights.len(), 19);
        assert!((weights[0] - 0.05).abs() < 1e-6 && (weights[18] - 0.95).abs() < 1e-6, "{weights:?}");
        assert!(done(&Blend::cut(), 0.0, 2.0));
        let w = Weights::at(&b, 0.5);
        assert!((w.trajectory.0 - 0.5).abs() < 0.01 && w.trajectory == (w.eye.0, w.eye.1), "{w:?}");
        assert!(w.fov == w.near && w.interest == w.fov);
        assert_eq!(Weights::at(&b, 0.0).trajectory, (0.0, 0.0));
        assert!((Weights::at(&b, 1.0).fov - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_blend_goes_from_the_gameplay_camera_to_the_nis_rig() {
        let old = Channels {
            position: Vec3::ZERO,
            rotation: -Quat::from_rotation_y(0.2),
            interest: Vec3::new(0.0, 0.0, 9.0),
            fov_deg: 60.0,
        };
        let eye = (Quat::IDENTITY, Vec3::new(0.0, 0.03, 0.0));
        let r = nis_rig();
        let all = |x: f32| Weights { trajectory: (x, x), eye: (x, x), interest: x, fov: x, near: x };
        let (c, e, n) = blend_channels(&old, eye, 0.5, &r, all(0.0));
        assert!(c.position == old.position && c.rotation.angle_between(old.rotation) < 1e-5 && n == 0.5);
        assert!(e.1 == eye.1 && c.interest == old.interest && c.fov_deg == 60.0);
        let (c, e, n) = blend_channels(&old, eye, 0.5, &r, all(1.0));
        assert!(c.position == r.trajectory.1 && c.rotation.angle_between(r.trajectory.0) < 1e-5);
        assert!(e.0.angle_between(r.eye.0) < 1e-5 && (n - 0.6).abs() < 1e-6 && c.fov_deg == 40.0);
        let (c, _, _) = blend_channels(&old, eye, 0.5, &r, all(0.5));
        assert!(c.rotation.angle_between(Quat::from_rotation_y(0.7)) < 1e-4);
        let (_, _, n) = blend_channels(&old, eye, 0.5, &NisRig { near: None, ..r }, all(0.5));
        assert_eq!(n, 0.5);
    }

    #[test]
    fn the_gameplay_camera_runs_on_as_the_blends_slave() {
        let rig = Channels {
            position: Vec3::new(-4.0, 2.0, 0.0),
            rotation: Quat::IDENTITY,
            interest: Vec3::ZERO,
            fov_deg: 60.0,
        };
        let meta = MetaState { camera_type: super::super::CAMERA_TYPE_NORMAL, ..MetaState::default() };
        let mut gameplay = Chase::base(
            0,
            Shared::new(Vec3::ZERO, &CameraPresets::DISC),
            meta,
            CamNode::Normal,
            rig,
            (Quat::IDENTITY, Vec3::ZERO),
        );
        gameplay.start.in_procedural = true;
        let mut nis = Chase::base(
            0,
            Shared::new(Vec3::ZERO, &CameraPresets::DISC),
            meta,
            CamNode::Normal,
            rig,
            (Quat::IDENTITY, Vec3::ZERO),
        );
        nis.entry = Some(EntryBlend::new(gameplay, camera_gameplay_to_nis()));
        let w = ssx_physics::collision::CollisionWorld::default();
        let r = nis_rig();
        let mut views = Vec::new();
        for k in 0..20 {
            let ctx = StepContext { collision: &w, steps: k + 1, exec: None, playback: None };
            let Some(v) = nis.entry_update(ctx, &riding_at(k as f32), 2.0, None, &r) else { break };
            let s = &nis.entry.as_ref().expect("the blend runs").slave;
            assert!(s.exited && !s.start.in_procedural && s.previous == Some(s.rig.position));
            assert_eq!(format!("{:?}", s.graph.flow.current.node), "Conduit", "no transition out of the conduit");
            views.push(v);
        }
        assert_eq!(views.len(), 19);
        assert!(nis.entry.is_none(), "dropped at the 20th execution");
        let to_nis = |v: &Snapshot| v.position.distance(r.trajectory.1 + r.trajectory.0 * r.eye.1);
        assert!(to_nis(&views[18]) < to_nis(&views[0]), "{:?} → {:?}", views[0], views[18]);
        assert!((views[18].fov_deg - 40.0).abs() < (views[0].fov_deg - 40.0).abs(), "{:?}", views[18]);
    }
}
