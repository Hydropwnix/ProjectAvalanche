use ssx_formats::ghost::{POSE_BLOCK_SIZE, PoseBlock};
use ssx_net_proto::scene::{SceneField, SceneValue};
use ssx_net_proto::{
    Appearance, ClientControl, GhostStyle, InstanceSpec, InstanceState, Mode, NetPose, PoseFlags, Rewinds,
};

use crate::instance::{Instance, Placed, Progress};
use crate::round::{CycleRules, MIN_COUNTDOWN_TICKS};

const RULES: CycleRules =
    CycleRules { min_players: 2, lobby_wait: 30, load_timeout: 300, countdown: 90, round_limit: 3_000, results: 60 };

fn ready(round: u16) -> ClientControl {
    let mut b = [0u8; POSE_BLOCK_SIZE];
    b[12..16].copy_from_slice(&1.0f32.to_be_bytes());
    b[0x48..0x4C].copy_from_slice(&1.0f32.to_be_bytes());
    let block = PoseBlock::parse(&b).expect("240 bytes parse");
    let sample = NetPose::new(0, PoseFlags::default(), block).expect("a sample");
    let second = Box::new(sample.clone().with_execution(2).expect("an execution"));
    ClientControl::Ready { round, sample: Box::new(sample), second }
}

fn race() -> Instance {
    let spec = InstanceSpec::new("exp_alps_vorassay_drop_3", Mode::Race, Rewinds::On, false, GhostStyle::Character)
        .expect("spec");
    let rotation = ["exp_alps_vorassay_drop_3", "exp_rockies_x_drop_1"]
        .iter()
        .map(|d| ssx_net_proto::instance::Level::drop(d).expect("a drop"))
        .collect();
    Instance::rounds(5, spec, 8, RULES, rotation, 0)
}

fn look() -> Appearance {
    Appearance::new(0x405D_C1D5, 0).unwrap()
}

fn loaded(i: &mut Instance, riders: &[u16]) {
    for &r in riders {
        i.admit(r).unwrap();
        i.control(r, &ClientControl::Appearance(look()), 0).unwrap();
        i.control(r, &ClientControl::Loaded { round: 0 }, 0).unwrap();
    }
}

fn until(i: &mut Instance, from: u32, limit: u32, want: InstanceState) -> u32 {
    (from..from + limit)
        .find(|&now| {
            i.tick(now);
            i.state() == want
        })
        .unwrap_or_else(|| panic!("{want:?} not reached: {:?}", i.state()))
}

#[test]
fn start_countdown_forms_the_round_now() {
    let mut i = race();
    assert_eq!(i.start_countdown(0, 1).unwrap_err().0, "no player is present");
    loaded(&mut i, &[1]);
    assert!(i.start_countdown(1, 1).unwrap_err().0.contains("round 1 is not the instance's"));
    i.start_countdown(0, 1).unwrap();
    i.tick(2);
    assert_eq!(i.state(), InstanceState::Loading, "the lobby's wait and fewest players aside");
    let c = i.tick(3);
    assert_eq!(i.state(), InstanceState::Countdown);
    assert_eq!(c.start.map(|s| s.2), Some(vec![1]));
    assert!(i.start_countdown(0, 4).unwrap_err().0.contains("past its lobby and loading"));
    let spec = InstanceSpec::new("exp_alps_vorassay_drop_3", Mode::Freeride, Rewinds::On, false, GhostStyle::Character)
        .expect("spec");
    let mut f = Instance::freeride(2, spec, 8);
    assert_eq!(f.start_countdown(0, 1).unwrap_err().0, "a freeride has no rounds");
}

#[test]
fn start_countdown_waits_for_the_levels_of_the_round_it_formed() {
    let mut i = race();
    for r in [1, 2] {
        i.admit(r).unwrap();
        i.control(r, &ClientControl::Appearance(look()), 0).unwrap();
    }
    i.start_countdown(0, 1).unwrap();
    i.tick(2);
    assert_eq!(i.state(), InstanceState::Loading);
    for now in 3..40 {
        i.tick(now);
    }
    assert_eq!(i.state(), InstanceState::Loading, "no level up: the loading waits (its timeout is 300 ticks)");
    i.control(1, &ClientControl::Loaded { round: 0 }, 40).unwrap();
    i.tick(41);
    assert_eq!(i.state(), InstanceState::Loading, "rider 2's level is not up yet");
    i.start_countdown(0, 42).unwrap();
    let c = i.tick(43);
    assert_eq!(i.state(), InstanceState::Countdown);
    assert_eq!(c.start.map(|s| s.2), Some(vec![1]), "rider 2 watches");
}

#[test]
fn placements_restart_a_run_under_way_at_its_start() {
    let mut i = race();
    loaded(&mut i, &[1, 2]);
    i.admit(3).unwrap();
    assert!(i.place(3, true).unwrap_err().0.contains("level is not up"));
    assert!(i.leave(3), "the round's loading would wait for its level");
    assert_eq!(i.place(1, false), Ok(Placed::Free), "a lobby's rider anywhere");
    let at = until(&mut i, 1, 100, InstanceState::Countdown);
    assert!(i.place(1, true).unwrap_err().0.contains("countdown"), "a countdown's rider waits at its start");
    let t = until(&mut i, at + 1, 200, InstanceState::Running);
    for r in [1, 2] {
        i.control(r, &ready(0), t + 40).unwrap();
    }
    let now = t + 300;
    assert_eq!(i.place(1, true), Ok(Placed::Rerun { round: 0 }));
    assert!(matches!(i.progress(1), Some(Progress::Loaded(_))));
    assert_eq!(i.run_start(1), None, "its start waits for its Loaded at its start");
    assert_eq!(i.run_start(2), Some(t), "the others' runs start at the round's start");
    assert!(i.control(1, &ready(0), now + 10).is_err(), "no start yet");
    let at_start = now + 180;
    let a = i.control(1, &ClientControl::Loaded { round: 0 }, at_start).unwrap();
    let start = at_start + RULES.countdown.max(MIN_COUNTDOWN_TICKS);
    assert_eq!(a.rerun_start, Some((0, start)), "the round's countdown after its Loaded");
    assert_eq!(i.run_start(1), Some(start));
    assert!(i.control(1, &ready(0), start - 1).is_err(), "before its own start");
    i.control(1, &ready(0), start + 40).unwrap();
    assert!(i.control(2, &ClientControl::Loaded { round: 0 }, start).is_err(), "rider 2 re-runs nothing");
    assert!(i.place(2, false).unwrap_err().0.contains("is under way"));
}

#[test]
fn freezes_hold_until_the_level_is_left() {
    let mut i = race();
    loaded(&mut i, &[1, 2]);
    assert_eq!(i.freeze(1, true), Ok(true));
    assert_eq!(i.freeze(1, true), Ok(false));
    assert!(i.frozen(1));
    i.control(1, &ClientControl::LevelLeft, 1).unwrap();
    assert!(!i.frozen(1), "a level left ends it");
    assert!(i.freeze(1, true).unwrap_err().0.contains("rides no level"));
    assert!(i.may_change_character(2).is_ok(), "a lobby's rider");
    i.control(1, &ClientControl::Appearance(look()), 2).unwrap();
    i.control(1, &ClientControl::Loaded { round: 0 }, 2).unwrap();
    let at = until(&mut i, 3, 100, InstanceState::Countdown);
    let t = until(&mut i, at + 1, 200, InstanceState::Running);
    i.control(2, &ready(0), t + 40).unwrap();
    assert!(i.may_change_character(2).unwrap_err().0.contains("is under way"));
}

#[test]
fn the_scene_is_taken_back_by_the_next_level() {
    let mut i = race();
    loaded(&mut i, &[1, 2]);
    let night = SceneValue::Lighting { id: "ssx:lighting/alps_night".into(), blend: 2.0 };
    i.set_scene("gm", night.clone()).unwrap();
    i.set_scene("tag", SceneValue::Sky { id: "ava:sky/storm".into() }).unwrap();
    assert!(i.set_scene("gm", SceneValue::Lighting { id: "ava:lighting/x".into(), blend: 0.0 }).is_err());
    assert_eq!(i.scene().top(SceneField::Lighting).map(|e| &e.value), Some(&night));
    assert!(i.clear_scene("gm", SceneField::Lighting, 1.0));
    assert!(!i.clear_scene("gm", SceneField::Lighting, 1.0));
    assert!(i.withdraw_scene("tag"));
    assert!(i.scene().is_empty());
    i.set_scene("gm", night).unwrap();
    let at = until(&mut i, 1, 100, InstanceState::Countdown);
    let t = until(&mut i, at + 1, 200, InstanceState::Running);
    for r in [1, 2] {
        i.control(r, &ready(0), t + 40).unwrap();
        i.control(r, &ClientControl::LevelLeft, t + 50).unwrap();
    }
    let results = until(&mut i, t + 51, 10, InstanceState::Results);
    assert!(!i.scene().is_empty(), "the results still show the level's scene");
    let mut changed = false;
    for now in results + 1..results + 1 + RULES.results + 2 {
        changed |= i.tick(now).scene;
    }
    assert_eq!(i.state(), InstanceState::Lobby);
    assert!(changed && i.scene().is_empty(), "the next level's scene is its own");
}

#[test]
fn the_answers_follow_the_orders() {
    use super::{MAX_UNANSWERED, MAX_UNANSWERED_FORCED, Unanswered};
    use ssx_net_proto::{Answer, Ordered};
    let mut q = Unanswered::default();
    assert!(q.answer(&Answer::done(Ordered::Place)).is_err(), "nothing waits");
    q.push(Ordered::Place, 1).unwrap();
    q.push(Ordered::Move, 2).unwrap();
    assert!(q.answer(&Answer::done(Ordered::Move)).unwrap_err().0.contains("its placement waits"));
    assert_eq!(q.len(), 2, "a refused answer takes nothing");
    assert_eq!(q.answer(&Answer::refused(Ordered::Place, "no ground")), Ok(1));
    assert_eq!(q.answer(&Answer::done(Ordered::Move)), Ok(2));
    assert!(q.is_empty());
    for k in 0..MAX_UNANSWERED {
        q.has_room().unwrap();
        q.push(Ordered::Character, k).unwrap();
    }
    assert!(q.has_room().unwrap_err().0.contains("has not answered"));
    for k in MAX_UNANSWERED..MAX_UNANSWERED_FORCED {
        q.has_forced_room().unwrap();
        q.push(Ordered::Move, k).unwrap();
    }
    assert!(q.has_forced_room().is_err());
    assert_eq!(q.push(Ordered::Move, 100), Err(100));
    let all: Vec<_> = q.take_all().map(|(_, k)| k).collect();
    assert_eq!(all, (0..MAX_UNANSWERED_FORCED).collect::<Vec<_>>());
    assert!(q.is_empty());
}
