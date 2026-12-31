//! One execution of the scene-op list around the step: the frame's head, the execution in the game's order and the
//! score manager.

use super::*;

impl Session {
    /// A frame's first modules (0x823D2DF0 up to its simulation phase) with the last execution's ticks and
    /// `race_start`: the HUD message, the trigger system, the objectives / controllers / geotags (a heli-jump drop's
    /// finish after them), the survive loop, the ghost feed; on the loop's step ([`Self::loop_step_s`]).
    fn frame_head(&mut self, s: &mut RiderState, w: &World, race_start: bool, dt: f32) -> FrameHead {
        let sim_s = dt / TICKS_PER_SECOND;
        let dt_s = self.loop_step_s;
        let mut head = FrameHead::default();
        // 0x823D3080 → 0x82393D00: the geotag manager's A press; then 0x823D3090 → `FMMetaManager_Update` 0x82399330:
        // the geotag manager's placing (0x82449250, a connected ride's: `geotags::GeotagRun::manager_update`), its job
        // pass (0x8241B960: the results object), then `HudMessage_Update` 0x82585A90.
        if let Some(g) = self.geotags.as_mut() {
            g.manager_update(dt_s, s.traj);
        }
        self.job_pass();
        if let Some(t) = self.tutorial.as_mut() {
            t.update(dt_s);
        }
        // 0x823D3110 → `FMGameEntity_Update` 0x823FC838 → `TriggerSystem_Update` 0x82978938 (0x8296D3A0).
        self.tracker.update(&w.triggers, s.traj);
        self.racer_end = [false; crate::event::MAX_RACERS];
        if let Some(b) = self.bots.as_ref() {
            for (t, r) in self.racer_end.iter_mut().zip(b.racers(w)) {
                *t = r.is_some_and(|r| r.touching_end);
            }
        }
        // 0x823D312C → `FMGameScripting` 0x82379D40: the objective sets and the entity manager (0x82D3DB98), on the
        // contact the last execution's query left ([`Self::heli_contact_query`]).
        let intercept_before = self.heli_jump.as_ref().map(|h| h.intercept);
        let nis_active = self.flow.nis_active || s.start.is_some();
        self.update_objectives(s, w, nis_active, dt_s);
        // A heli-jump drop's finish on these objectives: their `DO_PlayNis` of the grab binds at once, so this frame's
        // step plays the outro's first update (`NisObjective_Start` 0x824E7DF8, `NisSceneOp` 0x82CDE8B0).
        if let Some(before) = intercept_before {
            let effects = self.objectives.as_ref().map_or(&[][..], |o| o.effects.as_slice());
            let this_dt = DT_TICKS * self.dilation;
            if let Some(h) = self.heli_jump.as_mut() {
                match h.apply_objectives(s, w, &self.event, effects, before, this_dt) {
                    Ok(u) => head.heli_jump = u,
                    Err(e) => head.heli_jump_error = Some(format!("{e:#}")),
                }
            }
        }
        // After the objectives: the survive-to-death loop's heli pickup and the loop to the top.
        let effects = self.new_effects().to_vec();
        if let Some(l) = self.survive.as_mut() {
            head.survive = l.update(s, w, &mut self.event, &effects, dt_s);
        }
        // 0x823D314C → 0x824BBAE8 → `GhostManager_Update` 0x824B61B0 on the score manager's ghost clock (0x824CEB08):
        // the racers, then the latches and the racers manager's +0xB8
        // (the feed's clock first: the wrapper's +0x50 from UI 0xFC, the ghost recorder's; its change +0x54 the feed's dt)
        let feed_dt_s = self.recorder.feed(self.ui_ghost_clock_ms);
        let ready_loop = s.start.as_ref().and_then(|l| l.intro.as_ref()).is_some_and(|i| i.in_ready_loop());
        let gate = self.ghost_manager.update(race_start, ready_loop);
        if let Some(b) = self.bots.as_mut() {
            // (this execution's ticks: the dilation its `GameLoopSceneOp` set at the last one's end, `Self::simulate_with`)
            b.step(s, race_start, sim_s, feed_dt_s, DT_TICKS * self.dilation);
            if let Some(g) = gate {
                b.ready_gate = g;
            }
        }
        head
    }

    /// The frame's first modules, before its simulation phase ([`Self::simulate_with`]): what an execution's readers
    /// between them see (`FSGameSimulationBE_Step` 0x823D2DF0 runs 0x823D3090 … 0x823D3168 before 0x823D31C8). The
    /// caller binds what the objectives bound (the NIS a `DO_PlayNis` plays from this frame's step: the rider's
    /// graph, the helicopter) and hands the helicopter its orders ([`Self::drive_helicopter`]) before the step. The
    /// level's first frame (and a restart's) runs the activation's dt-0 step first.
    pub fn begin_frame(&mut self, s: &mut RiderState, w: &World) -> FrameHead {
        self.load_objectives(w);
        self.effects_fresh = true;
        // this execution's posts and scripting update
        self.audio_posts.clear();
        self.scripting_updates = 0;
        let first = std::mem::take(&mut self.first_frame);
        let (race_start, dt) = if first {
            // The activation's dt-0 step runs every actor's ops (0x823D3258 → 0x8354CA40 → 0x831B5030, no dt test):
            // the player's `CharacterPropertiesSceneOp_Resolve` 0x82D00D10 (op 0) and the rewind count's first init
            // (op 12, 0x82CF40EC) before the first objectives update.
            // Docs/research/wingsuit.md §2.1
            crate::rider::resolve_item_flags(s, w);
            self.manager.init_count(w, s.props_resolved);
            (false, DT_TICKS * self.dilation)
        } else {
            (self.last_race_start, self.last_dt)
        };
        let head = self.frame_head(s, w, race_start, dt);
        self.frame = Some(head.clone());
        head
    }

    /// One execution: the frame's first modules ([`Self::begin_frame`]), then its simulation phase
    /// ([`Self::simulate_with`]) with no other actor.
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        s: &mut RiderState,
        w: &World,
        input: &Input,
        tricks: &TrickInput,
        r2: f32,
        pad: &RewindPad,
        graph: Option<&mut RiderGraph>,
    ) -> Execution {
        self.execute_with(s, w, input, tricks, r2, pad, graph, &mut |_, _, _| {})
    }

    /// [`Self::execute`] with the other actors' part of the scene ([`Self::simulate_with`]); `input`, `tricks`, `r2`
    /// and `pad` are the step's [`Pads`].
    #[allow(clippy::too_many_arguments)]
    pub fn execute_with(
        &mut self,
        s: &mut RiderState,
        w: &World,
        input: &Input,
        tricks: &TrickInput,
        r2: f32,
        pad: &RewindPad,
        graph: Option<&mut RiderGraph>,
        actors: &mut dyn FnMut(&mut Session, &mut RiderState, f32),
    ) -> Execution {
        self.begin_frame(s, w);
        let pads = Pads { input: *input, tricks: *tricks, r2, rewind: *pad };
        self.simulate_with(s, w, pads, graph, actors)
    }

    /// [`Self::simulate_with`] with no other actor.
    pub fn simulate(&mut self, s: &mut RiderState, w: &World, pads: Pads, graph: Option<&mut RiderGraph>) -> Execution {
        self.simulate_with(s, w, pads, graph, &mut |_, _, _| {})
    }

    /// The frame's simulation phase (0x823D31C8 → 0x823D18B8) after its first modules: the rewind manager and
    /// playback, the step (or the puppeted rider's graph), the other actors (`actors(session, rider, ticks)` after the
    /// player's step, before the recorder: the helicopter's ops 13 / 19 / 26 and the driver op 31, `nis.md` §8.6), the
    /// recorder, the score manager. Without a [`Self::begin_frame`] since the last execution it runs that first.
    pub fn simulate_with(
        &mut self,
        s: &mut RiderState,
        w: &World,
        pads: Pads,
        mut graph: Option<&mut RiderGraph>,
        actors: &mut dyn FnMut(&mut Session, &mut RiderState, f32),
    ) -> Execution {
        if self.frame.is_none() {
            self.begin_frame(s, w);
        }
        let head = self.frame.take().unwrap_or_default();
        let dt = DT_TICKS * self.dilation;
        // The physics manager's step (0x82AB0DA0) zeroes the pads once its latch holds ([`Self::pads_released`]); 3.02's
        // heat flags hand it records of its own ([`Self::stepped_pads`]).
        let replaced = self.pads_replaced();
        let pads = self.stepped_pads(pads);
        let (input, tricks, r2, pad) = (&pads.input, &pads.tricks, pads.r2, &pads.rewind);
        if replaced {
            s.grind.release_l2();
            s.wingsuit.pad_r1 = false;
            s.survival.oxygen_pad = crate::survival::OxygenPad::default();
        }
        let was_alive = s.death.is_alive();
        let in_gameplay = s.gameplay.is_some();
        // The scoring of a puppeted rider reads the state before the restore (`RewindManager::step`).
        let mut ctx = scoring_context(s, w, (s.traj_velocity, s.traj_cached, s.traj_cached_prev));
        ctx.track_finished = self.flow.track_finished;
        // `UpdateHealth` (op 10) of a puppeted execution runs before the restore (op 14): only its message stays.
        let mut before: DeathState = s.death;
        let flow = GameFlowFlags { nis_active: self.flow.nis_active || s.start.is_some(), ..self.flow };
        let puppet_message = before.update_health(s.track_started, &flow, dt);
        let puppet_message = puppet_message.or(before.update_vitals(&crate::rider::vitals(s, w), dt));
        // `RewindManagementSceneOp` (op 12) writes `BLN_IsRaceProperStarted` from the last record (0x82CF346C).
        self.flow.race_proper_started = self.buffer.race_proper_started();
        self.flow.force_descent_in_air = self.event.setup.force_descent_in_air;
        // `SurfaceAnalysisDispatchSceneOp` (op 3, `Execute` 0x82D02038 → `SurfaceAnalysisFeature_Dispatch` 0x82C725E8)
        // runs in every execution, a playback's too: its one test is the entity's (0x82C708D8), it binds no rewind
        // value, and it reads the blackboard the last execution left, before this one's restore (op 15). A step
        // dispatches it itself (`step_with_trigger`); a playback's is below.
        let sa_inputs = crate::rider::surface_analysis_inputs(s, w, dt);
        let r = self.manager.step(&mut self.buffer, s, w, pad, &ctx, dt);
        // the rewind interface's flags as this execution leaves them, for the geotag manager's next placing
        if let Some(g) = self.geotags.as_mut() {
            g.rewind_seen(r.active, r.speed);
        }
        // The terminating playback restores the camera actor's block of the same snapshot (before its query, op 30).
        if let Some(slot) = self.buffer.terminated_slot() {
            self.camera.restore(slot);
        }
        // The playback (op 15, after this execution's op 6) restores the shown snapshot's time dilation game states
        // (`dilation::DilationGameState`): the execution leaves them to the frame's audio and the record, and the next
        // execution's op 6 starts from them.
        self.executed_dilation = match self.buffer.restored_time_dilation() {
            Some(g) => {
                self.time_dilation = g.op;
                g
            }
            None => dilation::DilationGameState { op: self.time_dilation, factor: self.dilation },
        };
        // The next execution's `GameLoopSceneOp` (op 6) on this one's `BLN_HelicopterInteraction` and the buffer's
        // dilation.
        let (k, rewind) = (&self.manager.tuning.time_dilation, self.buffer.time_dilation());
        self.dilation = self.time_dilation.update(k, s.heli.helicopter_interaction, rewind, DT_TICKS);
        self.rewind_backwards = r.active && r.speed <= 1.525_878_9e-5;
        let (rider_dead, race_start, rider_land) = if r.physics {
            let x = StepContext {
                graph: graph.as_deref_mut(),
                rewind: Some(r),
                flow: self.flow,
                avalanche: Some(&mut self.avalanche),
                workers: self.workers.as_deref(),
            };
            let ev = step_with_trigger(s, w, input, tricks, r2, dt, x);
            // `MsgTriggerRaceStart` 0x2E3AFE29, delivered at once, clears 3.02's +0x130 (TU2 0x82A80D34)
            if ev.race_start {
                self.heat_go = false;
            }
            (ev.rider_dead, ev.race_start, ev.rider_land)
        } else {
            // `SF_GameLoop`'s `state_rewind` drops `SF_Ride` at once (`BlendTime` 0): the sequence's driver tags leave.
            (s.attachment, s.pin) = (None, None);
            // The surface analysis' region and look-ahead from the rider the last execution left (the restore keeps
            // the feature's own state, `rewind::restore`).
            let sa_job = s.grind.feature.prepare(&sa_inputs);
            // The particle feature's ops run on the puppeted rider; a restore is no warp. They and the controllers
            // read the restored snapshot's `deltaTicks` (`RewindStep::delta_ticks`).
            let dt = r.delta_ticks;
            // `SnowboarderPhysicsQueriesSceneOp` (op 24) runs on the puppeted rider too: neither its `Execute`
            // 0x82CE46A0 nor its asset binds a rewind value. Its landing rumble plays the restored landing on (the
            // restored `PrevInAir` equals `InAir`, so no landing starts) and can set motor 0 over the restored motors.
            let ground_valid = s.contact.is_some();
            s.rumble.landing(&w.tuning.queries.landing_rumble, s.bln_in_air(), ground_valid, s.ground_normal, dt);
            // … and its last call, `FLT_PlayerSpeedIntoTerrain` (0x82CDF168), on the puppeted rider's restored ray and
            // velocity.
            s.player_speed_into_terrain =
                crate::rider::spq_player_speed_into_terrain(ground_valid, s.ground_normal, s.traj_velocity);
            let prev_vel = self.avalanche.inputs.vel;
            let i = crate::rider::avalanche_inputs(s, &s.spray, prev_vel, false, dt);
            self.avalanche.dispatch(&w.tuning.avalanche, i, &w.collision);
            s.board_particle.dispatch(&w.collision, s.traj, dt);
            if let Some(g) = graph.as_deref_mut() {
                s.graph = g.rewind_update(s, self.buffer.playback_slots(), dt);
            }
            crate::rider::particle_gather(s, w, Some(&mut self.avalanche));
            // `SurfaceAnalysisGatherSceneOp` (the last op): the data dispatched at this execution's start, which the
            // next execution reads — the hand-back's step finds the region of the rider shown last, not the one the
            // rewind left.
            s.grind.sa = Some(std::sync::Arc::new(sa_job.run(&w.collision)));
            (puppet_message, false, None)
        };
        // `PhysicsUpdateSceneOp_StepWorld` (0x831F1208): the physics world (`crate::rigid`) by the `deltaTicks` of the
        // node's first actor, the rider: the node is shared by every actor with the op (its policy 0x821BD2F8's
        // +4 = 0x831B0B38), its actor vector (+0x58, handed to `Execute` 0x831F1CD0 by the node's run 0x831AD560)
        // starts with the rider (Xenia: one node, the scoring node's actor first among 1 to 7), so a playback steps
        // the bodies by the restored snapshot's ticks (`RewindStep::delta_ticks`; the step's +0xD0 · 60 read 1.0697 …
        // 2.0 through the enter phase, the live ticks elsewhere).
        if let Some(c) = self.controllers.as_mut() {
            c.step_bodies(r.delta_ticks / crate::TICKS_PER_SECOND, &w.collision);
        }
        // The scoring's messages to the score manager, in order: the stats' writers (`crate::stats`).
        if let Some(r) = s.score.trick_update {
            self.stats_record = r;
        }
        for m in s.score.flushed.iter().flatten() {
            self.stats.banks_flushed(m, &self.stats_record);
            // tricks (M10b): an added trick's record by its id
            if let crate::tricks::TrickType::Added(a) = self.stats_record.trick_id
                && let Some(Some(id)) = w.tuning.added_trick_ids.get(usize::from(a.slot))
            {
                self.stats.added_trick_flushed(&self.stats_record, id);
            }
        }
        // (`MsgScoreBasePointsAwarded` before a combo end's `MsgScoreComboEnded`; `MsgScoreTrackEnded` after it.)
        let event_type = self.event.setup.event_type.map(|t| t as i32);
        if let Some(p) = s.score.base_points {
            self.stats.base_points_awarded(p, event_type);
        }
        if let Some(m) = s.score.combo_ended {
            self.stats.combo_ended(&m, event_type);
        }
        if let Some(m) = s.score.track_ended {
            self.stats.track_ended(&m);
        }
        // The NIS scenes' tag monitors: their writes and `MsgPostObjectiveEvent`s (0x823D64D0).
        let intro = s.start.as_ref().and_then(|l| l.intro.as_ref());
        self.nis_events.update(intro);
        if let Some(o) = self.objectives.as_mut() {
            for e in &self.nis_events.posted {
                o.runner.events.post(crate::objectives::Name::new(e), None);
            }
        }
        // `MsgTriggerRaceStart` → 0x824CA220 before the score manager's update (posted at 0x82CF7F10, delivered at once
        // via 0x82AB7F10 / 0x8263B930 inside the physics step 0x823D1A14). `MsgEnteredGameplay` clears the score
        // manager's +0x1DC (0x824C18A8).
        if !in_gameplay && s.gameplay.is_some() {
            self.event.on_entered_gameplay();
            // The event service's handler (0x823D7BD0 → 0x823D6478): `RaceStarted` set, `CrossedFinishLine` cleared.
            if let Some(o) = self.objectives.as_mut() {
                o.runner.events.on_race_started();
            }
        }
        if race_start {
            // the ghost recorder's handler (0x824BB7A0) on the frame head's clock, then the ghost manager's start of the
            // playback (0x824B62C0 → `GhostManager_StartPlayback` 0x824B5D98: every record flushed)
            self.recorder.on_race_start();
            if let Some(b) = self.bots.as_mut() {
                b.on_race_start();
            }
            self.score_manager_race_start();
            self.flow.track_finished = false;
            // The FE meta manager's handler (0x82399DA8): the tombstones placed once per latch.
            if let Some(t) = self.tombstones.as_mut() {
                t.on_race_start();
            }
        }
        // The other actors' ops of this scene execution. The simulation step 0x823D18B8 runs the scene at 0x823D1A14
        // (the physics manager [0x838FA41C], made by 0x82AB5BF0 with the vtable 0x821320F8: slot +0x10 0x82AB0DA0 →
        // 0x8354CA40, `SOM_Game` op-major over the actors) and the score manager after it at 0x823D1AD0 (→
        // 0x824CE910): the helicopter's update, rig ops and physics queries (ops 13 / 19 / 26) and the drivers (op 31)
        // come before `RewindRecord` (op 40), and the helicopter reads the progress and the finish flag the score
        // manager wrote in the execution before.
        actors(self, s, dt);
        if let Some(b) = self.bots.as_mut() {
            b.after_scene(s);
        }
        // (`BLN_NisActive` while the level start runs, `crate::levelstart`: no valid snapshot.)
        let f = &self.flow;
        let flags = RecordFlags {
            track_started: s.track_started,
            track_finished: f.track_finished,
            nis_active: f.nis_active || s.start.is_some(),
            delta_ticks: r.delta_ticks,
            time_dilation: self.executed_dilation,
            ..RecordFlags::default()
        };
        let recorded = self.buffer.record_with(s, &flags);
        let (played, snapshots) = (self.buffer.played_slot(), self.buffer.snapshots());
        // (`RewindEntity_RecordSnapshot` 0x82C7A308: the camera actor's game state in the same snapshot)
        if let Some(slot) = recorded {
            self.camera.record(slot, snapshots);
        }
        if let (Some(slot), Some(g)) = (recorded, graph) {
            g.record_pose(slot, snapshots);
        }
        // The simulation phase's ghost recorder after the scene, before the score manager (0x823D1A98 → 0x824BB788 →
        // `FUN_82538300`): the player entity's position (the trajectory point) and `FLT_Points`; the caller hands the
        // execution's block over after it ([`recorder::GhostRecorder::after_execution`]).
        self.recorder.sample(s.traj, s.score.score);
        // then the racers manager's update (0x824B52B0 → `FUN_82502958`): the fades, the presence, the activation
        if let Some(b) = self.bots.as_mut() {
            // the spawner's distances from the player's entity (0x824B5380 → GC+0x1D8 vt+0x14)
            if let Some(sp) = b.spawner.as_mut() {
                sp.set_reference(s.traj);
            }
            b.update_racers(bots::FADE_STEP_S, &self.event.racers);
        }
        // `MsgRiderDead` → `ScoreManager_OnMsgRiderDead` 0x824C2A40 (rewinds enabled and left: the hint).
        if let Some(m) = &rider_dead {
            let c = &self.manager.count;
            self.event.on_rider_dead(&mut self.timer, m, c.enabled, c.rewinds_left, self.ui_rewind_count > 0);
        }
        // The score manager (0x823D1AD0 → 0x824CE910); `FLT_SimDeltaTime` = the dilated ticks / 60.
        self.last_sim_dt_s = dt / TICKS_PER_SECOND;
        let rewinding = (r.active && r.speed <= 1.525_878_9e-5, self.manager.held_steps());
        let event = self.score_manager(s, w, self.last_sim_dt_s, rewinding, false);
        let timer = event.timer.unwrap_or(DeathTimerEvent::None);
        // the next frame's ghost feed takes this execution's race start and ticks
        (self.last_race_start, self.last_dt) = (race_start, dt);
        Execution {
            rewind: r,
            dt,
            was_alive,
            rider_dead,
            rider_land,
            timer,
            recorded,
            played,
            snapshots,
            race_start,
            event,
            survive: head.survive,
        }
    }

    /// The score manager's update (0x823D1AD0 → `ScoreManager_Update` 0x824CE910) on `dt_s` and its messages'
    /// listeners (the stats, the event service, the pad latch, the survive loop); `rewinding`: the rewind watch's
    /// test and a held speed's steps ([`EventInputs::rewinding`], [`EventInputs::rewind_held`]); `paused`: a paused
    /// frame's.
    pub(super) fn score_manager(
        &mut self,
        s: &mut RiderState,
        w: &World,
        dt_s: f32,
        (rewinding, rewind_held): (bool, Option<f32>),
        paused: bool,
    ) -> EventUpdate {
        // The pool's entities as the execution left them, and in state 0 `ScoreManager_CollectRivals` (TU2 0x82498180
        // at TU2 0x82498DEC; the disc's 0x824CDFC0) for the notified players' entities: the rivals' vector rebuilt from
        // the group "ghost", each collected rival's race interface reset (vt+8 0x82ACD998: +0x50 = 0, +0x24 = −1,
        // +0x2C…+0x4F zeroed), the vector as long as the rivals (`bots::rivals`).
        if let Some(b) = self.bots.as_mut() {
            b.track_pooled_entities();
            if self.event.state == crate::event::EventState::Idle && b.spawner.is_some() {
                b.collect_streamed_rivals(self.event.setup.head_to_head);
                let slots: Vec<usize> = b.streamed_rival_slots().map(|(k, _)| k).collect();
                self.event.racers.truncate(slots.last().map_or_else(|| b.first_free_racer_slot(), |&k| k + 1));
                for k in slots {
                    if let Some(r) = self.event.racers.get_mut(k) {
                        *r = crate::event::RacerProgress::default();
                    }
                }
            }
        }
        // The racers as the ghost feed left them (`racer_end`: their `end` touches).
        let mut racers = self.bots.as_ref().map(|b| b.racers(w)).unwrap_or_default();
        for (r, &t) in racers.iter_mut().zip(&self.racer_end) {
            if let Some(r) = r {
                r.touching_end = t;
            }
        }
        // The score manager: the event clock, the death timer, the splits, the finish line (`crate::event`).
        let inputs = EventInputs {
            dt_s,
            rewinding,
            rewind_held,
            player_y: s.traj.y,
            touching_end: self.tracker.touching_name(&w.triggers, "end"),
            health: s.survival.health, // `FLT_Health`
            allow_race_end: s.allow_race_end,
            points: s.score.score,
            descent: s.score.descent,
            nis_outro_active: s.start.as_ref().and_then(|l| l.intro.as_ref()).is_some_and(|i| i.outro_active()),
            racers,
            geotag_credits: self.geotags.as_ref().map_or(0, geotags::GeotagRun::credits),
            geotag_count: self.geotags.as_ref().map_or(0, |g| g.result_list.len() as u32),
            last_safe_ground: s.last_safe_ground.to_array(),
            rewind_enabled: self.manager.count.enabled,
            janked: s.janked.janked,
        };
        // The named flag `CrossedFinishLine` (a script's finish request), cleared at the finish (0x824CC69C).
        let finish_flag = crate::objectives::Name::new("CrossedFinishLine");
        let requested = self.objectives.as_ref().is_some_and(|o| o.runner.flags.check(&finish_flag));
        self.event.crossed_finish_line = requested;
        // The stats part runs while the event runs (state 1, not waiting; 0x824CE910).
        let running = self.event.state == crate::event::EventState::Running && !self.event.waiting;
        let event = if paused {
            self.event.update_paused(&mut self.timer, &inputs)
        } else {
            self.event.update(&mut self.timer, &inputs)
        };
        // the score manager's writes of `BLN_RewindEnabled` (a delayed finish: 0x824CC75C, 0x824CBE04)
        if let Some(enabled) = event.rewind_enabled {
            self.manager.count.enabled = enabled;
        }
        if running {
            let p = crate::stats::PlayerStats {
                awesome: s.score.is_awesome,
                super_awesome: s.score.is_super_awesome,
                wingsuit: s.wingsuit.signal,
                boosting: s.boost.is_boosting,
                speed: s.player_speed,
                avalanche_mass: s.avalanche.published.aggregate.mass,
                racers: inputs.racers.map(|r| {
                    r.map(|r| crate::stats::RacerStats { trigger_wipeout: r.trigger_wipeout, in_air: r.in_air })
                }),
            };
            let event_type = self.event.setup.event_type.map(|t| t as i32);
            self.stats.update(inputs.dt_s, self.event.clock.ms(), inputs.rewinding, event_type, &p);
        }
        if event.results
            && let Some(r) = self.event.result.as_ref()
        {
            let event_type = self.event.setup.event_type.map(|t| t as i32);
            self.stats.results(r.descent_mm, event_type, self.survive.is_some());
        }
        if requested
            && !self.event.crossed_finish_line
            && let Some(o) = self.objectives.as_mut()
        {
            o.runner.flags.set(&finish_flag, false, true);
        }
        // TU2 at the finish line, right after that clear (0x82496714 / 0x82496724 → the store's `set` +0xC with r6 = 1):
        // the named flag `FreerideFinish` = the Freeride flag (`lbzx` flow+0x10774 == 1 at 0x82496704), which the TU's
        // `outro_standard_celebration.lua` reads to play the heli pickup instead of the celebration
        if event.crossed
            && let Some(o) = self.objectives.as_mut()
        {
            o.runner.flags.set(&crate::objectives::Name::new("FreerideFinish"), self.event.setup.free_ride, true);
        }
        // The catch-up factor's inputs as this update left them, which the next frame's feed reads (0x82ACDB28): a
        // finished racer's place (`IRaceInterface` +0x20) sets the factor to 1; its lead (+0x10) and height left (+0x14).
        if let Some(b) = self.bots.as_mut() {
            for (bot, r) in b.bots.iter_mut().zip(&self.event.racers) {
                (bot.finish_ms, bot.lead, bot.height_left) = (r.finish_ms, r.descent_lead, r.height_left);
            }
        }
        self.flow.track_finished = self.event.track_finished;
        // The event service's race flags (table 0x823D7BD0): `CrossedFinishLine` on 0x1CC8ED4D, `RaceEnded` on
        // 0xD157D318 alone (not the failed 0x8E48348C; `riding-logic.md` §18.4), delivered at once (0x8263B930).
        if let Some(o) = self.objectives.as_mut() {
            if event.finished {
                o.runner.events.on_crossed_finish_line();
            }
            if event.results && !self.event.result.as_ref().is_some_and(|r| r.failed) {
                o.runner.events.on_race_ended();
            }
        }
        // The ghost recorder's handler of the results 0xD157D318 (0x824BB7E8 → 0x824B5300): the HUD list's latches and
        // the recording's stop; of the failed results 0x8E48348C (0x824BB868): the recording halted.
        if event.results {
            if self.event.result.as_ref().is_some_and(|r| r.failed) {
                self.recorder.on_failed();
            } else {
                self.ghost_manager.on_results();
                self.recorder.on_results();
            }
        }
        // UI 0xFC (0x824CEB24)
        if let Some(ms) = event.ghost_clock_ms {
            self.ui_ghost_clock_ms = ms;
        }
        if event.timer == Some(DeathTimerEvent::RewoundOutOfDeath) {
            self.stats.rewound_out_of_death();
        }
        self.event_ended |= event.results;
        // The results' handlers (0xD157D318 → 0x82399C80 → the game mode's vt+0x18 → 0x82482058; 0x8E48348C →
        // 0x82396070 → vt+0x20 0x82481B78) make the results object and append it to the job list (`FUN_8247D860` →
        // 0x8241BAE8): the next frame's pass sends its request ([`results_job`]). Game mode 3's handlers make none
        // ([`Session::results_object`]).
        if event.results && self.results_object {
            self.results_job.queue();
        }
        // The results (0xD157D318 → 0x82399C80) and the failed results (0x8E48348C → 0x82396070) clear the race latch
        // +0xF53; their geotag manager's slot +0x1C / +0x20 leaves a connected ride's mark (0x82449788).
        if event.results
            && let Some(t) = self.tombstones.as_mut()
        {
            t.on_run_ended();
            let failed = self.event.result.as_ref().is_some_and(|r| r.failed);
            t.leave_mark(inputs.descent, inputs.last_safe_ground, self.event.setup.course, !failed);
        }
        // The score manager's messages to the physics manager (0x82AB5B00): finish and results latch, the loop clears.
        if event.finished || event.results {
            self.pads_released = true;
        }
        if event.looped {
            self.pads_released = false;
            // The loop message 0x78669743 (0x824CBF74, delivered at once) restarts every objective sequence
            // (`FUN_82377380` → `FUN_824DA170`) before the next frame's objectives.
            self.stats.survive_lap();
            // The FE meta manager's handler of the loop message (0x823864E0): the geotag manager's slot 6.
            if let Some(t) = self.tombstones.as_mut() {
                t.on_loop();
            }
            // The score manager's instant fade-out with the message (the loop's fader, `SurviveLoop::loop_message`).
            if let Some(l) = self.survive.as_mut() {
                l.loop_message();
            }
            let nis_active = self.flow.nis_active || s.start.is_some();
            self.restart_objectives(s, w, nis_active);
            // Then the same handler walks the entity manager's list (0x82D3D758): every entity reset in place.
            self.reset_entities_in_place(s, w);
            if let Some(h) = self.heli_jump.as_mut() {
                h.restart();
            }
        }
        self.ui_rewind_count = self.manager.count.rewinds_left; // 0x824C8DB0
        event
    }
}

impl Session {
    /// `MsgTriggerRaceStart`'s score manager handler 0x824CA220 ([`crate::event::EventManager::on_trigger_race_start`]).
    /// From state 5 (its `+0x1D4 == 5` test at 0x824CA22C…0x824CA238) it is the loop restart 0x824C9F78 (its one caller,
    /// 0x824CA23C, with the score manager), which ends with the player's race interface (+0x80) vt+0x54 with the loop
    /// count +0x1D8 (0x824CA048…0x824CA05C): [`Session::racer_loops`].
    pub(super) fn score_manager_race_start(&mut self) {
        let loop_restart = self.event.state == crate::event::EventState::LoopRestart && self.event.round_over.is_none();
        self.event.on_trigger_race_start(&mut self.timer);
        if loop_restart {
            self.racer_loops = self.event.loops;
        }
    }
}
