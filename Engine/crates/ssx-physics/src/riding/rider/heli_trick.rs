use glam::{Quat, Vec3};

use super::wingsuit_flow::RestContext;
use super::{AERIAL, AERIAL_NODES, Input, RideState, RiderState, World, air};

pub const END_WINDOW_TICKS: f32 = 45.0;

pub fn window_due(window: f32, clock: f32) -> f32 {
    window - clock
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeliTrick {
    pub ticks: f32,
}

pub fn rate(s: &RiderState) -> f32 {
    s.heli.anim_time_scale.clamp(0.25, 3.0)
}

pub(super) fn enter(s: &mut RiderState, graph: bool) -> bool {
    if !s.heli.helicopter_interaction {
        return false;
    }
    // PORT(choice): without the rider's graph (unit tests, `ride_sim --no-graph`) the node is not entered: its motion is
    // the clip's root motion, which only the graph plays; the game always runs the graph.
    if !graph {
        return false;
    }
    s.tricks.leave_air_node();
    s.heli_trick = Some(HeliTrick::default());
    s.state = RideState::Airborne;
    true
}

pub(super) fn motion(
    s: &mut RiderState,
    w: &World,
    input: &Input,
    rc: &RestContext,
    dt: f32,
) -> (Vec3, Option<Quat>, &'static [&'static str]) {
    let Some(h) = s.heli_trick else { return (Vec3::ZERO, None, &[]) };
    let due = window_due(END_WINDOW_TICKS, h.ticks).max(0.0);
    if due < dt {
        s.heli_trick = None;
        (s.state, s.first_air_tick) = (RideState::Airborne, true);
        s.tricks.enter_air_node(false);
        return super::rest_motion(s, w, input, rc, dt - due);
    }
    s.heli_trick = Some(HeliTrick { ticks: h.ticks + dt * rate(s) });
    if rc.running.is_some_and(|r| r.iter().any(|n| AERIAL_NODES.contains(&n.as_str()))) {
        return (air(s, w, input, dt), None, AERIAL);
    }
    (Vec3::ZERO, Some(s.traj_orientation), &[])
}
