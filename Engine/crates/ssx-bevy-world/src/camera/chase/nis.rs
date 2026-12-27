use bevy::prelude::*;
use ssx_assets::anim_graph::Blend;

use super::entry::EntryBlend;
use super::{CamNode, CameraNoise, Chase, ChaseCamera, MetaState, NisRig, Snapshot, StepContext};
use crate::camera::graph::{Channels, Inputs, Shared};

#[derive(Clone, Copy, Debug)]
pub(super) struct ActorState {
    pub(super) shared: Shared,
    pub(super) meta: MetaState,
    pub(super) ticks_since_collision: f32,
    pub(super) camera_type_writes: u64,
}

pub(super) struct NisStart {
    pub(super) steps: u64,
    pub(super) run: u32,
    pub(super) view: Snapshot,
    pub(super) rig: Option<NisRig>,
    pub(super) warped: bool,
    pub(super) blend: Option<Blend>,
}

impl ChaseCamera {
    pub(super) fn begin_run(&mut self, run: u32) {
        if self.0.as_ref().is_some_and(|c| c.run != run) {
            self.0 = None;
        }
    }
}

impl Chase {
    pub(super) fn actor_state(&self) -> ActorState {
        ActorState {
            shared: self.shared,
            meta: self.meta,
            ticks_since_collision: self.ticks_since_collision,
            camera_type_writes: self.camera_type_writes,
        }
    }

    pub(super) fn enter_nis(mut old: Option<Chase>, built: ActorState, nis: NisStart) -> Self {
        if let Some(c) = old.as_mut() {
            c.exit();
        }
        let state = old.as_ref().map_or(built, Chase::actor_state);
        let eye = (Quat::IDENTITY, Vec3::ZERO);
        let mut c = Self::base(nis.steps, state.shared, state.meta, CamNode::Start, channels(&nis.view), eye);
        (c.run, c.camera_type_writes) = (nis.run, state.camera_type_writes);
        c.ticks_since_collision = state.ticks_since_collision;
        (c.prev, c.curr, c.nis, c.nis_rig) = (nis.view, nis.view, true, nis.rig);
        let Some(mut old) = old else { return c };
        let follows = old.steps + 1 == nis.steps;
        if follows {
            c.prev = old.curr;
            c.view_warps = (old.view_warps.1, old.view_warps.1.wrapping_add(u32::from(nis.warped)));
        }
        match nis.blend.filter(|_| follows && nis.rig.is_some()) {
            Some(blend) => {
                info!(
                    "chase camera: the entry blend into the NIS from step {} ({}, {} ticks)",
                    nis.steps, blend.class, blend.blend_time
                );
                c.entry = Some(EntryBlend::new(old, blend));
            }
            None => c.take_tags_of(&mut old),
        }
        c
    }

    pub(super) fn take_tags_of(&mut self, left: &mut Chase) {
        self.node_tags = std::mem::take(&mut left.node_tags);
        self.node_tags.take(&[], &mut left.graph.flow);
    }

    pub(super) fn nis_update(
        &mut self,
        ctx: StepContext,
        i: &Inputs,
        dt: f32,
        clip: Option<&CameraNoise>,
        (nis, view): (Option<&NisRig>, Snapshot),
    ) -> Snapshot {
        if let Some(v) = nis.and_then(|r| self.entry_update(ctx, i, dt, clip, r)) {
            return v;
        }
        self.camera_update_scene_op(i, dt);
        self.rig = nis.map_or_else(
            || channels(&view),
            |r| {
                let (rotation, position) = r.trajectory;
                Channels { position, rotation, interest: r.interest, fov_deg: r.fov_deg }
            },
        );
        self.node_tags.monitor(&mut self.graph.flow, &mut self.shared, &i.presets);
        view
    }
}

fn channels(v: &Snapshot) -> Channels {
    Channels { position: v.position, rotation: v.rotation, interest: v.position, fov_deg: v.fov_deg }
}

#[cfg(test)]
mod tests {
    use super::super::{
        CAMERA_TYPE_15P, CAMERA_TYPE_FAR, CAMERA_TYPE_NORMAL, CAMERA_TYPE_REVERSE, CAMERA_TYPE_TUTORIAL,
        TICKS_SINCE_COLLISION,
    };
    use super::*;
    use crate::camera::graph::{CameraPresets, TutorialInputs};
    use ssx_physics::collision::CollisionWorld;
    use ssx_physics::session::camera::CameraActor;

    const DT: f32 = 2.0;

    fn rider(step: u64, back: bool) -> Inputs {
        Inputs {
            target_pos: Vec3::new(step as f32, 0.0, 0.0),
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
            back_press: back,
            tutorial: TutorialInputs::defaults(Quat::IDENTITY, &CameraPresets::DISC),
            presets: CameraPresets::DISC,
            qol: Default::default(),
        }
    }

    fn built(ty: i32) -> ActorState {
        ActorState {
            shared: Shared::new(Vec3::ZERO, &CameraPresets::DISC),
            meta: MetaState::typed(ty),
            ticks_since_collision: TICKS_SINCE_COLLISION,
            camera_type_writes: 0,
        }
    }

    fn nis_rig() -> NisRig {
        NisRig {
            trajectory: (Quat::from_rotation_y(0.4), Vec3::new(-6.0, 3.0, 2.0)),
            eye: (Quat::IDENTITY, Vec3::ZERO),
            fov_deg: 50.0,
            interest: Vec3::ZERO,
            near: None,
            nis_orientation: Quat::IDENTITY,
            start_position: Vec3::ZERO,
        }
    }

    fn nis_view() -> Snapshot {
        let (rotation, position) = nis_rig().trajectory;
        Snapshot { position, rotation, fov_deg: 50.0, near: 0.5 }
    }

    struct Run {
        world: CollisionWorld,
        camera: Option<Chase>,
        step: u64,
        ty: i32,
        types: Vec<i32>,
    }

    impl Run {
        fn new(ty: i32) -> Self {
            Self { world: CollisionWorld::default(), camera: None, step: 0, ty, types: Vec::new() }
        }

        fn ctx(world: &CollisionWorld, steps: u64) -> StepContext<'_> {
            StepContext { collision: world, steps, exec: None, playback: None }
        }

        fn nis(&mut self, back: bool, blend: Option<Blend>) {
            self.step += 1;
            let (ctx, i, rig) = (Self::ctx(&self.world, self.step), rider(self.step, back), nis_rig());
            let mut c = match self.camera.take() {
                Some(c) if c.nis => c,
                old => {
                    let start =
                        NisStart { steps: self.step, run: 0, view: nis_view(), rig: Some(rig), warped: false, blend };
                    Chase::enter_nis(old, built(self.ty), start)
                }
            };
            c.curr = c.nis_update(ctx, &i, DT, None, (Some(&rig), nis_view()));
            c.steps = self.step;
            self.types.push(c.meta.camera_type);
            self.camera = Some(c);
        }

        fn gameplay(&mut self, back: bool) {
            self.step += 1;
            let (ctx, i) = (Self::ctx(&self.world, self.step), rider(self.step, back));
            let mut c = self.camera.take().expect("a run starts in its NIS");
            match c.nis_rig.filter(|_| c.nis) {
                Some(r) => c = Chase::after_nis(ctx, &i, (&c, r), i.target_pos, DT, None),
                None => c.curr = c.update(ctx, &i, DT, None),
            }
            c.steps = self.step;
            self.types.push(c.meta.camera_type);
            self.camera = Some(c);
        }

        fn camera(&mut self) -> &mut Chase {
            self.camera.as_mut().expect("the run's camera")
        }

        fn far() -> Self {
            let mut r = Self::new(CAMERA_TYPE_NORMAL);
            (0..5).for_each(|_| r.nis(false, None));
            (0..20).for_each(|_| r.gameplay(false));
            for _ in 0..2 {
                r.gameplay(true);
                (0..10).for_each(|_| r.gameplay(false));
            }
            assert_eq!(r.camera().meta.camera_type, CAMERA_TYPE_FAR);
            r.types.clear();
            r
        }
    }

    fn entry_blend() -> Blend {
        Blend { class: "TimeScaleBlendAsset".into(), blend_time: 40.0, ..Blend::cut() }
    }

    #[test]
    fn a_runs_first_gameplay_steps_are_the_15p_intro() {
        let mut r = Run::new(CAMERA_TYPE_NORMAL);
        (0..5).for_each(|_| r.nis(false, None));
        (0..6).for_each(|_| r.gameplay(false));
        assert_eq!(r.types[..5], [CAMERA_TYPE_NORMAL; 5], "the NIS writes no type");
        assert_eq!(r.types[5..], [4, 4, 4, 0, 0, 0]);
        let mut r = Run::new(CAMERA_TYPE_REVERSE);
        (0..5).for_each(|_| r.nis(false, None));
        (0..6).for_each(|_| r.gameplay(false));
        assert!(r.types.iter().all(|&t| t == CAMERA_TYPE_REVERSE), "{:?}", r.types);
    }

    #[test]
    fn a_nis_keeps_the_picked_camera_type() {
        let mut r = Run::far();
        (0..100).for_each(|k| r.nis(k == 50, None));
        assert!(r.types.iter().all(|&t| t == CAMERA_TYPE_FAR), "in the NIS: {:?}", r.types);
        (0..30).for_each(|_| r.gameplay(false));
        assert!(r.types.iter().all(|&t| t == CAMERA_TYPE_FAR), "after it: {:?}", r.types);
        let c = r.camera();
        assert!(c.graph.node == CamNode::Far && c.meta.fallback_type == CAMERA_TYPE_FAR, "{:?}", c.graph.node);
        r.gameplay(true);
        assert_eq!(r.camera().meta.camera_type, CAMERA_TYPE_NORMAL);
    }

    #[test]
    fn the_next_loops_race_start_brings_the_profiles_type() {
        let mut r = Run::far();
        (0..20).for_each(|_| r.nis(false, None));
        r.gameplay(false);
        r.camera().restore_fallback(CAMERA_TYPE_15P);
        (0..3).for_each(|_| r.gameplay(false));
        assert_eq!(r.types[19..], [CAMERA_TYPE_FAR, CAMERA_TYPE_FAR, 4, 4, 4]);
        let mut r = Run::far();
        (0..20).for_each(|_| r.nis(false, None));
        (0..8).for_each(|_| r.gameplay(false));
        assert_eq!(r.types[19..], [CAMERA_TYPE_FAR; 9], "no stored type: the race start writes none");
    }

    #[test]
    fn the_entry_blend_writes_the_actors_one_camera_type() {
        let mut r = Run::far();
        r.nis(false, Some(entry_blend()));
        assert!(r.camera().entry.is_some());
        (0..60).for_each(|_| r.nis(false, None));
        assert!(r.camera().entry.is_none(), "the blend is over");
        assert!(r.types.iter().all(|&t| t == CAMERA_TYPE_FAR), "{:?}", r.types);
        let mut r = Run::far();
        r.nis(false, Some(entry_blend()));
        r.nis(true, None);
        (0..60).for_each(|_| r.nis(false, None));
        assert_eq!((r.types[0], r.types[1]), (CAMERA_TYPE_FAR, CAMERA_TYPE_NORMAL));
        assert!(r.types[1..].iter().all(|&t| t == CAMERA_TYPE_NORMAL), "{:?}", r.types);
    }

    #[test]
    fn a_script_write_in_a_nis_is_the_type_after_it() {
        use ssx_lua::game::objectives::GsValue;
        let mut actor = CameraActor::with_seed(1);
        let mut r = Run::new(CAMERA_TYPE_NORMAL);
        (0..3).for_each(|_| r.nis(false, None));
        assert!(actor.write("INT_CameraType", GsValue::Int(CAMERA_TYPE_TUTORIAL)));
        r.camera().take_camera_type(&actor);
        (0..3).for_each(|_| r.nis(false, None));
        (0..5).for_each(|_| r.gameplay(false));
        assert!(r.types[3..].iter().all(|&t| t == CAMERA_TYPE_TUTORIAL), "{:?}", r.types);
        assert_eq!(r.camera().graph.node, CamNode::Tutorial);
        r.camera().meta.camera_type = CAMERA_TYPE_NORMAL;
        r.camera().take_camera_type(&actor);
        assert_eq!(r.camera().meta.camera_type, CAMERA_TYPE_NORMAL);
    }

    #[test]
    fn a_restart_builds_the_camera_actor_again() {
        let r = Run::far();
        let mut res = ChaseCamera(r.camera);
        res.begin_run(0);
        assert!(res.0.is_some(), "the same run");
        res.begin_run(1);
        assert!(res.0.is_none());
        let mut r = Run { camera: res.0, ..Run::new(CAMERA_TYPE_NORMAL) };
        (0..5).for_each(|_| r.nis(false, None));
        (0..2).for_each(|_| r.gameplay(false));
        r.camera().restore_fallback(CAMERA_TYPE_FAR);
        (0..3).for_each(|_| r.gameplay(false));
        assert_eq!(r.types, [0, 0, 0, 0, 0, 4, 4, 4, 5, 5]);
    }

    #[test]
    fn the_left_gameplay_cameras_tags_leave_in_the_nis() {
        let mut r = Run::far();
        (0..20).for_each(|_| r.gameplay(false));
        assert!(!r.camera().shared.handycam, "the far camera's ground node is on");
        r.nis(false, None);
        r.nis(false, None);
        let s = r.camera().shared;
        assert!(s.handycam && s.player_offset_y == CameraPresets::DISC.player_offset_y, "{}", s.player_offset_y);
        let mut r = Run::far();
        (0..20).for_each(|_| r.gameplay(false));
        r.nis(false, Some(entry_blend()));
        assert!(!r.camera().shared.handycam);
        (0..25).for_each(|_| r.nis(false, None));
        assert!(r.camera().shared.handycam);
    }
}
