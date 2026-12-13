use super::*;
use ssx_assets::anim_rigops;
use ssx_assets::rigamate::{compose, rotate};
use ssx_formats::ghost;

impl RiderGraph {
    pub fn take_audio_tags(&mut self) -> Vec<ssx_assets::anim_eval::AudioTagEvent> {
        self.animator.take_audio_tags()
    }

    pub fn take_driver_events(&mut self) -> Vec<ssx_assets::anim_eval::DriverEvent> {
        self.animator.take_driver_events()
    }

    pub fn take_pin_events(&mut self) -> Vec<ssx_assets::anim_eval::PinEvent> {
        self.animator.take_pin_events()
    }

    pub fn take_queued_queries(&mut self) -> Vec<String> {
        self.animator.take_queued_queries()
    }

    pub fn take_transition_tags(&mut self) -> Vec<ssx_assets::anim_graph::GameTag> {
        self.animator.take_transition_tags()
    }

    pub fn joint_below_trajectory(&self, joint: &str) -> Option<(Quat, Vec3)> {
        let t = self.trajectory?;
        let mut i = self.rig.find(joint)?;
        let mut acc = ssx_assets::rigamate::Sqt::IDENTITY;
        for _ in 0..self.rig.nodes.len() {
            if i == t {
                return Some((Quat::from_array(acc.q), Vec3::new(acc.t[0], acc.t[1], acc.t[2])));
            }
            acc = compose(&anim_rigops::sqt(self.pose.nodes.get(i)?), &acc);
            i = self.rig.nodes.get(i)?.parent?;
        }
        None
    }

    pub fn update(
        &mut self,
        s: &RiderState,
        input: &Input,
        tricks: &TrickInput,
        start: &StepStart,
        dt: f32,
    ) -> GraphFeedback {
        self.update_controllers(s, input, tricks, start, dt, None);
        self.finish(s)
    }

    pub fn update_controllers(
        &mut self,
        s: &RiderState,
        input: &Input,
        tricks: &TrickInput,
        start: &StepStart,
        dt: f32,
        physics: Option<StepPhysics>,
    ) {
        self.animator.clear_audio_tags();
        if let Some(st) = &mut self.start {
            st.animator.clear_audio_tags();
        }
        if let Some(ls) = &s.start {
            if let Some(st) = &mut self.start {
                if !st.running {
                    st.animator.reset();
                    if let Some(i) = &mut st.intro {
                        i.reset(&st.animator.gs.random);
                    }
                    (st.running, st.elapsed, st.entry) = (true, None, None);
                    if std::mem::take(&mut self.gameplay)
                        && st.intro.as_ref().is_some_and(|i| i.entry_blend.blend_time > 0.0)
                    {
                        self.animator.exit();
                        st.entry = Some(0.0);
                    }
                }
                if let (Some(e), Some(i)) = (st.entry, &st.intro) {
                    if i.entry_blend.blend_time - e <= dt {
                        st.entry = None;
                    } else {
                        self.animator.set("deltaTicks", dt);
                        self.animator.set_physics(None);
                        self.animator.update(dt);
                        st.entry = Some(e + dt);
                    }
                }
                if let (Some(i), Some(state)) = (&mut st.intro, &ls.intro) {
                    for a in i.animators_mut() {
                        a.set("deltaTicks", dt);
                        a.set("BLN_NisActive", 1.0);
                        a.set_physics(None);
                    }
                    i.update(state, dt);
                    return;
                }
                st.animator.set("deltaTicks", dt);
                st.animator.set("BLN_NisActive", 1.0);
                st.animator.set("BLN_NisTriggerTransition", f32::from(u8::from(ls.trigger_transition)));
                st.animator.set_physics(None);
                st.animator.update(dt);
            }
            return;
        }
        if let Some(st) = &mut self.start
            && st.running
        {
            (st.running, st.elapsed) = (false, Some(0.0));
            self.animator.reset_with_random(st.current().gs.random.clone());
        }
        let hand_back = std::mem::take(&mut self.rewind.running);
        if hand_back {
            let random = self.animator.gs.random.clone();
            self.animator.reset_with_random(random);
            self.producers.carving_init = false;
        }
        self.write_signals(s, input, tricks, start, dt);
        if hand_back && let Some(a) = &self.rewind.assets {
            let actor = self.actor.as_ref().unwrap_or(&self.pose).clone();
            self.rewind.pose_start = Some(ssx_assets::anim_pose::AnimPose::full(actor));
            let weight = a.pose_layer.weight().to_string();
            self.scripts_mut().set(&weight, 1.0);
        }
        let physics = physics.map(|mut p| {
            if !p.aerial_layer.is_empty() {
                p.aerial_scripts = self.layered_scripts(&p.aerial_layer);
            }
            p
        });
        self.animator.set_physics(physics);
        self.animator.update(dt);
        self.gameplay = true;
        let path = self.animator.path();
        let in_loop = path.iter().any(|n| n.starts_with("state_trick_air") && n.ends_with("_loop"));
        if in_loop && !self.producers.in_loop {
            self.put("FLT_WobblyTimer", 1.0);
        }
        self.producers.in_loop = in_loop;
        match path.first().map(String::as_str) {
            Some("state_riding" | "state_bonk") => self.producers.in_air_tag = false,
            Some(n) if n.starts_with("state_airborne") || n.starts_with("state_wingsuit") => {
                self.producers.in_air_tag = true
            }
            _ => {}
        }
        if let Some(st) = &mut self.start
            && let Some(e) = st.elapsed
        {
            if st.blend.blend_time - e <= dt {
                st.elapsed = None;
            } else {
                match &mut st.intro {
                    Some(i) => i.advance(dt),
                    None => st.animator.update(dt),
                }
                st.elapsed = Some(e + dt);
            }
        }
    }

    pub fn root_motion(&self) -> Delta {
        match &self.start {
            Some(st) if st.running => match &st.intro {
                Some(i) => i.delta(),
                None => st.animator.delta(),
            },
            _ => self.animator.delta(),
        }
    }

    pub fn running_nodes(&self, dt: f32) -> Vec<String> {
        self.animator().running_nodes(dt)
    }

    pub fn path_nodes(&self) -> Vec<ssx_assets::anim_eval::PathNode> {
        self.animator().path_nodes()
    }

    pub fn updated_nodes(&self) -> &[u64] {
        self.animator().updated_nodes()
    }

    pub fn finish(&mut self, s: &RiderState) -> GraphFeedback {
        let path = self.animator().path_times();
        let mut pose = match &self.start {
            Some(st) if st.running => match (st.entry, &st.intro) {
                (Some(e), Some(i)) => {
                    let mut old = self.animator.anim_pose();
                    ssx_assets::anim_eval::blend_on_rig(
                        &self.animator.rig,
                        &i.entry_blend,
                        e,
                        &mut old,
                        &st.anim_pose(),
                    );
                    old
                }
                _ => st.anim_pose(),
            },
            Some(st) if st.elapsed.is_some() => {
                let mut old = st.anim_pose();
                let w = ssx_assets::anim_eval::blend_new_weight(&st.blend, st.elapsed.unwrap_or(0.0));
                old.blend(&self.animator.anim_pose(), w);
                old
            }
            _ => self.animator.anim_pose(),
        };
        let w = self.pose_weight();
        if let Some(a) = &self.rewind.assets {
            a.pose_layer.apply(&mut pose, self.rewind.pose_start.as_ref(), w);
        }
        let mut pose = pose.pose;
        let rotation = self.trajectory_joint_rotation(s);
        if let Some(t) = self.trajectory {
            for &r in &self.roots {
                pose.nodes[r] = SRT_IDENTITY;
            }
            pose.nodes[t] = Srt { rotation: rotation.to_array(), ..SRT_IDENTITY };
        }
        self.pose = pose;
        (self.actor, self.rewind.recorded) = (None, None);
        self.traj_rotation = rotation;
        self.updates += 1;
        self.feedback(&path, rotation)
    }

    pub fn pose_weight(&self) -> f32 {
        let Some(a) = &self.rewind.assets else { return 0.0 };
        let scripts = self.scripts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        scripts.get(a.pose_layer.weight()).unwrap_or(0.0)
    }

    pub fn set_actor_pose(&mut self, pose: &RigPose) {
        match &mut self.actor {
            Some(a) => a.clone_from(pose),
            None => self.actor = Some(pose.clone()),
        }
        if let Some(slot) = self.rewind.recorded.take() {
            self.pack_record(slot);
        }
    }

    pub(super) fn feedback(&self, path: &[(String, f32)], rotation: Quat) -> GraphFeedback {
        let ground = self.ground.filter(|_| self.pose.nodes.len() == self.rig.nodes.len()).map(|g| {
            let t = anim_rigops::world(&self.rig, &self.pose.nodes, g).t;
            Vec3::new(t[0], t[1], t[2])
        });
        let board = self.board.filter(|_| self.pose.nodes.len() == self.rig.nodes.len()).map(|b| {
            let w = anim_rigops::world(&self.rig, &self.pose.nodes, b);
            let axis = |a: [f32; 4]| Vec3::from_slice(&rotate(w.q, a)[..3]);
            (axis([1.0, 0.0, 0.0, 0.0]), axis([0.0, 0.0, 1.0, 0.0]), Vec3::new(w.t[0], w.t[1], w.t[2]))
        });
        let dof = self.height_dof.and_then(|i| self.pose.floats.get(i)).copied();
        let recover = path.iter().find(|n| n.0 == "state_uber_bail_recover").map(|n| n.1);
        let (board_x, board_z, board_offset) = board.unwrap_or((Vec3::X, Vec3::Z, Vec3::ZERO));
        GraphFeedback {
            driven: dof.is_some() && ground.is_some() && board.is_some(),
            traj_height_dof: dof.unwrap_or(0.0),
            ground_offset: ground.unwrap_or(Vec3::ZERO),
            board_x,
            board_z,
            board_offset,
            carving_stopped: self.signal("BLN_IsCarvingStopped") != 0.0,
            allow_airborne: self.signal("BLN_AllowAirborne") != 0.0,
            uber_bail_sliding: self.signal("BLN_uber_bail_sliding") != 0.0,
            uber_recover: recover.is_some(),
            recover_ticks: recover.unwrap_or(0.0),
            jump_start: path.first().is_some_and(|n| n.0 == "state_jump_start"),
            in_rock_bail: path.iter().any(|n| n.0 == "state_riding_rock_bail"),
            bounce_rotational_force: {
                let [x, y, z, _] = self.animator().vector("VEC_carving_bounce_rotational_force");
                Vec3::new(x, y, z)
            },
            traj_rotation: rotation,
        }
    }

    pub fn record_pose(&mut self, slot: usize, ring: usize) {
        if self.rewind.records.len() < ring {
            self.rewind.records.resize(ring, None);
        }
        self.pack_record(slot);
        self.rewind.recorded = Some(slot);
    }

    fn pack_record(&mut self, slot: usize) {
        let pose_weight = self.pose_weight();
        let nodes = &self.actor.as_ref().unwrap_or(&self.pose).nodes;
        let words: Vec<u32> = self
            .rewind
            .channels
            .iter()
            .map(|&(n, rotation)| match nodes.get(n) {
                Some(srt) if rotation => ghost::pack_quaternion(srt.rotation),
                Some(srt) => ghost::pack_vector(srt.translation, [rewind_pack::TRANSLATION_RANGE; 3]),
                None if rotation => ghost::pack_quaternion([0.0, 0.0, 0.0, 1.0]),
                None => ghost::pack_vector([0.0; 3], [rewind_pack::TRANSLATION_RANGE; 3]),
            })
            .collect();
        if let Some(r) = self.rewind.records.get_mut(slot) {
            *r = Some(SnapshotPose { words, pose_weight });
        }
    }

    pub fn rewind_update(&mut self, s: &RiderState, slots: Option<(usize, usize, f32)>, dt: f32) -> GraphFeedback {
        use ssx_assets::anim_pose::{AnimPose, VALID_Q, VALID_T};
        self.rewind.running = true;
        let restored = slots.and_then(|(cur, _, _)| self.rewind.records.get(cur)?.as_ref().map(|r| r.pose_weight));
        if let (Some(w), Some(a)) = (restored, &self.rewind.assets) {
            let name = a.pose_layer.weight().to_string();
            self.scripts_mut().set(&name, w);
        }
        let mut out = match &mut self.rewind.assets {
            Some(a) => {
                a.animator.reset();
                a.animator.set("deltaTicks", dt);
                a.animator.update(dt);
                a.animator.anim_pose()
            }
            None => AnimPose::full(self.pose.clone()),
        };
        let get = |i: usize| self.rewind.records.get(i).and_then(Option::as_ref);
        let record = slots.and_then(|(cur, nb, t)| {
            let c = get(cur)?;
            Some(match get(nb) {
                Some(n) => (self.rewind.channels.iter().zip(c.words.iter().zip(&n.words)))
                    .map(|(&(_, rotation), (&a, &b))| {
                        if rotation {
                            rewind_pack::blend_quaternion(a, b, t)
                        } else {
                            rewind_pack::blend_vector(a, b, t, rewind_pack::TRANSLATION_RANGE)
                        }
                    })
                    .collect(),
                None => c.words.clone(),
            })
        });
        if let Some(values) = &record {
            for (&(n, rotation), &word) in self.rewind.channels.iter().zip(values) {
                if let (Some(srt), Some(valid)) = (out.pose.nodes.get_mut(n), out.valid_nodes.get_mut(n)) {
                    if rotation {
                        srt.rotation = ghost::unpack_quaternion(word);
                        *valid |= VALID_Q;
                    } else {
                        srt.translation = ghost::unpack_vector(word, [rewind_pack::TRANSLATION_RANGE; 3]);
                        *valid |= VALID_T;
                    }
                }
            }
        }
        let w = self.pose_weight();
        if let Some(a) = &self.rewind.assets {
            a.pose_layer.apply(&mut out, self.rewind.pose_start.as_ref(), w);
        }
        self.pose = out.pose;
        (self.actor, self.rewind.recorded) = (None, None);
        let rotation = s.traj_orientation * Quat::from_rotation_y(-FRAC_PI_2);
        if let Some(t) = self.trajectory {
            for &r in &self.roots {
                self.pose.nodes[r] = SRT_IDENTITY;
            }
            self.pose.nodes[t] = Srt { rotation: rotation.to_array(), ..SRT_IDENTITY };
        }
        self.traj_rotation = rotation;
        self.updates += 1;
        self.feedback(&[], rotation)
    }

    pub fn path(&self) -> Vec<String> {
        if self.rewind.running {
            return vec!["state_rewind".into()];
        }
        self.animator().path()
    }
}
