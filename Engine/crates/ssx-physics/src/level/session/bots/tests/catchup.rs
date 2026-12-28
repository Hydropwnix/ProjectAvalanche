use glam::Vec3;

use super::super::*;
use super::hostile::{end_volume, flow, replay};
use crate::event::{Course, EventManager, EventSetup, EventType};
use crate::rider::{Input, RiderState, TrickInput};
use crate::session::Session;
use crate::testutil::{plane, world};

fn race(updates: usize) -> Vec<(f32, f32, f32, f32, f32, f32)> {
    let mut w = world(plane(500.0, 0.0));
    let mut s = RiderState::spawn(&w, Vec3::new(0.0, 50.0, 0.0), Vec3::Z).expect("ground");
    let course = Course { start_y: s.traj.y + 10.0, end_y: s.traj.y - 5000.0 };
    let r = replay(s.traj, |_, poses| {
        for (k, p) in poses.iter_mut().enumerate() {
            p.trajectory_position[0] += 100.0;
            p.trajectory_position[1] -= 10.0 + 3.0 * k as f32;
        }
    });
    let mut race = BotRace { wipeout: Some(flow()), course: Some(course), ..BotRace::default() };
    race.add_friend_ghost(friend_ghost_request(9, "Racer".into()), r).expect("a race without idles");
    race.bots[0].curve = Some(super::e54aeb82());
    let setup = EventSetup { event_type: Some(EventType::RaceBots), ..EventSetup::new(None, Some(course)) };
    let mut x = Session { bots: Some(race), event: EventManager::new(setup), ..Session::default() };
    let pad = crate::rewind::RewindPad::default();
    let mut out = Vec::new();
    for k in 0..updates {
        if k == 1 {
            x.last_race_start = true;
            if let Some(b) = x.bots.as_mut() {
                b.on_race_start();
            }
            x.event.on_trigger_race_start(&mut x.timer);
        }
        if k == 100 {
            w.triggers.volumes.push(end_volume(s.traj));
        }
        x.execute(&mut s, &w, &Input::default(), &TrickInput::default(), 0.0, &pad, None);
        let b = &x.bots.as_ref().expect("the race").bots[0];
        let p = x.event.racers.first().copied().unwrap_or_default();
        out.push((b.factor, b.lead, b.height_left, b.position.y, p.descent_lead, p.height_left));
    }
    out
}

#[test]
fn the_factor_reads_the_score_managers_last_inputs() {
    let out = race(140);
    let curve = super::e54aeb82();
    let first = out.iter().position(|o| o.0 != 1.0).expect("the race fed the racer");
    assert_eq!(out[first].0.to_bits(), curve.eval(0.0).to_bits(), "the reset's lead 0: {:?}", out[first]);
    for k in first + 1..out.len() {
        let (factor, ..) = out[k];
        let (_, lead, height_left, ..) = out[k - 1];
        assert_eq!(
            factor.to_bits(),
            catch_up_factor(Some(&curve), lead, height_left, false).to_bits(),
            "execution {k}"
        );
        assert_eq!((out[k].1, out[k].2), (out[k].4, out[k].5), "execution {k}: the copy of the score manager's");
    }
    assert!(out[60].1 > 10.0 && out[60].2 > 500.0, "the racer ahead, far from the end: {:?}", out[60]);
}

#[test]
fn the_inputs_stand_after_the_players_crossing() {
    let out = race(140);
    let (lead, height_left) = (out[110].1, out[110].2);
    for (k, o) in out.iter().enumerate().skip(110) {
        assert_eq!((o.1, o.2), (lead, height_left), "execution {k}");
    }
    assert!(out[139].3 < out[110].3 - 1.0, "the racer kept sinking: {} → {}", out[110].3, out[139].3);
    assert!(out[99].1 < lead, "the lead grew until the crossing: {} → {lead}", out[99].1);
}
