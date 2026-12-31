use super::super::*;
use super::*;

/// A sample's pose at `p` turned by `angle` about y.
fn pose(p: [f32; 3], angle: f32) -> ssx_assets::ghosts::GhostPose {
    ssx_assets::ghosts::GhostPose {
        trajectory_rotation: glam::Quat::from_rotation_y(angle).to_array(),
        trajectory_position: p,
        rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
        translations: [[0.0; 3]; 12],
        flags: 0,
        classic_rig: false,
        velocity: [0.0; 3],
        snow_spray_carving: [0.0; 3],
        snow_spray_speed: 0.0,
        landing_impact: 0.0,
        snow_coverage: 0.0,
        snow_coverage_code: 0,
        depth_below_snow: 0.0,
        velocity_code: 0,
        ground_normal: [0.0; 3],
    }
}

/// A racer of `kind` whose replay runs 0…2 s down x.
fn racer(kind: u32) -> Bot {
    let header = ssx_formats::ghost::UserHeader { gamertag: "Rider".into(), gear_flags: 0, score: 0, build: 0 };
    let times = vec![0.0, 1.0, 2.0];
    let positions = vec![[0.0; 3], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0]];
    let poses = positions.iter().zip([0.0, 0.5, 1.0]).map(|(&p, a)| pose(p, a)).collect();
    let track = |samples| ssx_assets::ghosts::Track { times: times.clone(), samples };
    let replay = ssx_assets::ghosts::GhostReplay {
        id: 1,
        header,
        posi: track(positions),
        gmpy: ssx_assets::ghosts::Track { times: times.clone(), samples: poses },
        scor: ssx_assets::ghosts::Track { times: times.clone(), samples: vec![0.0; 3] },
    };
    let request = BotRequest { racer_kind: kind, ..own_ghost_request(0) };
    Bot::new(request, None, replay, None, None)
}

/// One update of racer `b`'s playback with its clock at `t` and the pose it gives taken, as the bots' step does.
fn play(b: &mut Bot, t: f32) {
    b.playback.update_at(&b.replay, t);
    if let Some(p) = b.playback.pose(&b.replay) {
        b.pose = Some(p);
    }
}

fn active(race: &BotRace) -> Vec<bool> {
    race.bots.iter().map(|b| b.entry.is_some()).collect()
}

/// A race of `bots` whose slots are made in their order (`GhostManager_CreateGhostSlot`, [`BotRace::slot_made`]).
fn race_of(bots: Vec<Bot>) -> BotRace {
    let mut race = BotRace { bots, ..BotRace::default() };
    for i in 0..race.bots.len() {
        race.slot_made(i);
    }
    race
}

/// The slot's creation (0x824B7050 → 0x82503A00): its key the next count + 0x40000000, and its racer binds there,
/// before any racers update, while the pool of four has room; a fifth waits, and the racers' updates bind none while
/// the pool is full. A racer without a slot is no candidate.
#[test]
fn each_slot_binds_its_racer_at_its_creation_while_the_pool_has_room() {
    let mut race = BotRace { bots: (0..6).map(|_| racer(1)).collect(), ..BotRace::default() };
    race.update_racers(FADE_STEP_S, &[]);
    assert_eq!(active(&race), [false; 6], "no slot: no candidate");
    for i in 0..5 {
        race.slot_made(i);
    }
    assert_eq!(race.slots_made, 5);
    let keys: Vec<u32> = race.bots.iter().map(|b| b.slot).collect();
    assert_eq!(keys, [0x4000_0001, 0x4000_0002, 0x4000_0003, 0x4000_0004, 0x4000_0005, 0]);
    assert_eq!(active(&race), [true, true, true, true, false, false]);
    assert!(race.bots[..4].iter().all(|b| b.entry == Some(RacerEntry::activated())));
    race.update_racers(FADE_STEP_S, &[]);
    assert_eq!(active(&race), [true, true, true, true, false, false], "the pool is full");
    assert_eq!(race.bots[0].entry.map(|e| e.updates), Some(1), "the first fade update in the first racers update");
}

/// The racers update's choice (0x825022D0 in `FUN_82502958`) binds at most one racer per pass: two racers whose slots
/// were made while the pool was full take the entities two removed racers left over two updates, in their keys' order.
#[test]
fn a_racers_update_binds_at_most_one_waiting_racer() {
    let mut race = race_of((0..6).map(|_| racer(0)).collect());
    assert_eq!(active(&race), [true, true, true, true, false, false]);
    for b in &mut race.bots[..2] {
        (b.removed, b.entry) = (true, None);
    }
    race.update_racers(FADE_STEP_S, &[]);
    assert_eq!(active(&race), [false, false, true, true, true, false]);
    race.update_racers(FADE_STEP_S, &[]);
    assert_eq!(active(&race), [false, false, true, true, true, true]);
}

/// `Racers_UpdateFade` 0x82501BA0: the fade waits four updates, rises 2/3 a second to 1 and stops there; a removed
/// racer then fades out at −2/3 a second and leaves once it reaches 0, and the next racer takes its entity.
#[test]
fn the_fade_rises_after_four_updates_and_a_removed_racer_fades_out_and_leaves() {
    let mut e = RacerEntry::activated();
    for _ in 0..4 {
        assert!(!e.update(FADE_STEP_S, false));
    }
    assert_eq!(e.fade, 0.0);
    e.update(FADE_STEP_S, false);
    assert!((e.fade - FADE_IN_RATE * FADE_STEP_S).abs() < 1e-7, "{}", e.fade);
    for _ in 0..95 {
        assert!(!e.update(FADE_STEP_S, false));
    }
    assert_eq!((e.fade, e.target, e.rate), (1.0, 1.0, 0.0));

    let mut race = race_of((0..5).map(|_| racer(0)).collect());
    for _ in 0..100 {
        race.update_racers(FADE_STEP_S, &[]);
    }
    assert_eq!(active(&race), [true, true, true, true, false]);
    race.bots[0].end_playback(1.5);
    assert!(race.bots[0].removed && race.bots[0].kept.is_none());
    let mut updates = 0;
    while race.bots[0].entry.is_some() {
        race.update_racers(FADE_STEP_S, &[]);
        updates += 1;
        assert!(updates < 200);
    }
    // the update that sees the flag sets the fade-out, 1.5 s of updates take the fade to 0
    let steps = (1.5 / FADE_STEP_S).round() as u32;
    assert!((steps..=steps + 2).contains(&updates), "{updates}");
    // the deactivation before the activation (0x82502274, 0x825022D0): the entity is taken in the same update, by
    // the next racer, not by the removed one
    assert_eq!(active(&race), [false, true, true, true, true]);
    race.update_racers(FADE_STEP_S, &[]);
    assert!(race.bots[0].entry.is_none(), "a removed racer is no candidate");
}

/// The end of a playback (0x8253A620): a racer of kind 1 that holds an entity is kept at the trajectory the rewind
/// playback last wrote (the clock of its last fed update), where it was spawned if it never wrote one; a kind-0 racer,
/// or one without an entity, is removed. Both hold that clock's block.
#[test]
fn a_kind_one_racer_is_kept_at_its_last_trajectory_and_any_other_removed() {
    let mut race = race_of(vec![racer(1), racer(0), racer(1), racer(1)]);
    race.update_racers(FADE_STEP_S, &[]);
    race.on_race_start();
    for b in &mut race.bots[..3] {
        play(b, 1.5);
    }
    race.bots[2].entry = None;
    for b in &mut race.bots {
        b.end_playback(1.5);
    }
    let [kept, own, waiting, unposed] = &race.bots[..] else { unreachable!() };
    assert_eq!(unposed.kept, Some(None), "never posed: kept where it was spawned");
    let pin = kept.kept.expect("kept").expect("posed");
    assert_eq!(pin.position, Vec3::new(15.0, 0.0, 0.0));
    let q = glam::Quat::from_array(pin.rotation);
    assert!(q.angle_between(glam::Quat::from_rotation_y(0.75)) < 1e-3, "{q:?}");
    assert!(!kept.removed && !kept.playing() && kept.entry.is_some());
    assert!(own.removed && own.kept.is_none(), "kind 0: removed");
    assert!(waiting.removed && waiting.kept.is_none(), "no entity: removed");
    assert!(race.bots.iter().all(|b| b.ended == Some(1.5)));
}

/// The leaderboard's presence (0x824FDE78): record flag 0x20 copied into each active racer's entity every racers
/// update; the race start's flush clears the flag, so the race start's update reads false; an inactive racer keeps what
/// it had. A restart (0x824B6BB0) clears everything, the slots' count with it, and the racers' slots are made again in
/// their order, each binding at its creation.
#[test]
fn the_presence_follows_the_feed_while_active_and_a_restart_clears_it() {
    let mut race = race_of(vec![racer(1), racer(1), racer(1)]);
    race.update_racers(FADE_STEP_S, &[]);
    race.bots[2].entry = None;
    race.on_race_start();
    for b in &mut race.bots {
        play(b, 0.5);
    }
    race.update_racers(FADE_STEP_S, &[]);
    // racer 2 was activated by the choice after the presence copy of this update
    assert_eq!(race.bots.iter().map(|b| b.present).collect::<Vec<_>>(), [true, true, false]);
    assert!(race.bots[2].entry.is_some());
    race.update_racers(FADE_STEP_S, &[]);
    assert!(race.bots[2].present);
    // both playbacks end (the flag stays), then a race start flushes them
    for b in &mut race.bots {
        play(b, 5.0);
        assert!(!b.playback.playing() && b.playback.fed());
    }
    race.on_race_start();
    race.update_racers(FADE_STEP_S, &[]);
    assert!(race.bots.iter().all(|b| !b.present), "the race start's update");
    play(&mut race.bots[0], 0.5);
    race.bots[0].end_playback(1.0);
    race.update_racers(FADE_STEP_S, &[]);
    assert!(race.bots[0].present, "a kept racer stays fed");
    race.reset();
    let cleared = |b: &Bot| !b.present && !b.playback.fed() && b.kept.is_none();
    assert!(race.bots.iter().all(cleared));
    assert!(race.bots.iter().all(|b| b.ended.is_none() && !b.removed && b.playing()));
    assert_eq!(race.slots_made, 3);
    assert_eq!(race.bots.iter().map(|b| b.slot).collect::<Vec<_>>(), [0x4000_0001, 0x4000_0002, 0x4000_0003]);
    assert!(race.bots.iter().all(|b| b.entry == Some(RacerEntry::activated())), "bound again at their slots");
}

/// The racers' view (0x824FD540): the eye 10 m behind the camera, a vertical field of 0.75 · π/3 / aspect, near 0.5
/// and far 110 m; a sphere of 1 m is on screen while it is behind none of the six planes by more than its radius.
#[test]
fn the_racers_view_sees_ahead_of_the_eye_behind_the_camera() {
    let v = RacersView::of_camera(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1280.0 / 720.0);
    assert_eq!(v.eye, Vec3::new(0.0, 0.0, 10.0));
    assert_eq!(v.aspect, 1.7777);
    assert!((v.tan_half_v - (0.375 * std::f32::consts::FRAC_PI_3 / 1.7777).tan()).abs() < 1e-6);
    let sees = |x: f32, y: f32, z: f32| v.sees(Vec3::new(x, y, z), RACER_SPHERE_RADIUS);
    assert!(sees(0.0, 0.0, 0.0), "at the camera");
    assert!(sees(0.0, 0.0, 8.0), "between the eye and the camera, beyond the near plane");
    assert!(!sees(0.0, 0.0, 11.0), "behind the eye");
    assert!(sees(0.0, 0.0, -101.0) && !sees(0.0, 0.0, -101.5), "the far plane at 110 m from the eye");
    // at 60 m from the eye the half width is 60 · tan · aspect
    let half_w = 60.0 * v.tan_half_v * v.aspect;
    let slant = (1.0 + (v.tan_half_v * v.aspect).powi(2)).sqrt();
    assert!(sees(half_w + 0.9 * slant, 0.0, -50.0));
    assert!(!sees(half_w + 1.1 * slant, 0.0, -50.0));
    let half_h = 60.0 * v.tan_half_v;
    let slant = (1.0 + v.tan_half_v.powi(2)).sqrt();
    assert!(sees(0.0, -(half_h + 0.9 * slant), -50.0));
    assert!(!sees(0.0, half_h + 1.1 * slant, -50.0));
}

/// One execution of the simulation phase runs the racers update (0x823D1A98) before the score manager (0x823D1AD0):
/// `Racers_UpdateFade` reads the racer's `IRaceInterface` +0x28 before the score manager writes it, so the race start's
/// execution, whose score manager writes the first clock, still hides an Explore racer; the next execution shows it.
#[test]
fn the_race_starts_execution_hides_an_explore_racer_and_the_next_shows_it() {
    use crate::event::{Course, EventInputs, EventManager, EventSetup, EventType, RacerInput, ResultsFlow};
    let mut event = EventManager::new(EventSetup {
        event_type: Some(EventType::RaceGhosts),
        delayed_finish: false,
        rivals: vec![59_000],
        results: Some(ResultsFlow::Explore),
        places: None,
        goal: None,
        course: Some(Course { start_y: 0.0, end_y: -900.0 }),
        start_y: 0.0,
        force_descent_in_air: false,
        objectives: None,
        message: Default::default(),
        time_up_result: false,
        free_ride: false,
        global_event: false,
        head_to_head: false,
    });
    let mut timer = crate::death::DeathTimer::default();
    let mut inputs = EventInputs { dt_s: 1.0 / 30.0, player_y: -10.0, health: 1.0, ..Default::default() };
    inputs.racers[0] =
        Some(RacerInput { y: Some(-1.0), touching_end: false, points: 0.0, trigger_wipeout: false, in_air: false });
    let mut race = race_of(vec![racer(2)]);
    (race.ready_gate, race.explore_mode) = (true, true);
    let alpha = |race: &BotRace| {
        let clock_ms = race.bots[0].entry.map_or(0, |e| e.race_clock_ms);
        let explore = RacerAlphaInputs { ready_gate: race.ready_gate, explore: true, ..RacerAlphaInputs::default() };
        racer_alpha(EXPLORE_RACER_TYPE, 1.0, explore, false, clock_ms)
    };
    for _ in 0..2 {
        race.update_racers(FADE_STEP_S, &event.racers);
        event.update(&mut timer, &inputs);
    }
    assert!(race.bots[0].entry.is_some() && event.racers[0].clock_ms == 0, "before the start: no clock");
    assert_eq!(alpha(&race), 0.0);
    // the race start's execution
    event.on_trigger_race_start(&mut timer);
    race.on_race_start();
    race.update_racers(FADE_STEP_S, &event.racers);
    event.update(&mut timer, &inputs);
    assert!(event.racers[0].clock_ms > 0, "its score manager wrote the first clock");
    assert_eq!(alpha(&race), 0.0, "drawn with the clock read before the score manager");
    // the next execution
    race.update_racers(FADE_STEP_S, &event.racers);
    assert_eq!(race.bots[0].entry.map(|e| e.race_clock_ms), Some(event.racers[0].clock_ms));
    assert_eq!(alpha(&race), 1.0);
}
