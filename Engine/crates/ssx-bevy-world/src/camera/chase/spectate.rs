//! A spectator's camera (multiplayer phase 3, `multiplayer.md` §6.1): the game's gameplay camera — the 3P camera graph
//! `SF_Cam3P_Normal` under its meta graphs (the profile's type, the Back button's cycle), as the player's own ride runs
//! it — on another rider: one of a round or a freeride, one of a Global Event or its recorded run, a racer a client
//! script names. Its target is that rider's view instead of the ride's (`QueryTask_Cam_GetTarget` relays what the
//! target's game state has; a pose block carries part of it). Whoever watches sets the target before every camera step;
//! without one the camera is the player's own again.
// Docs/research/camera.md §10

use bevy::prelude::*;
use ssx_assets::ghosts::GhostPose;
use ssx_formats::ghost::FLAG_IN_AIR;

use crate::camera::graph::{CameraPresets, Inputs, TutorialInputs};

/// Whom a spectator's camera follows; it starts over on another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Followed {
    /// A network session's rider, by its number.
    Rider(u16),
    /// A Global Event's rider, by its record's key.
    Record(u32),
    /// A Global Event's recorded run, by its ghost's id.
    Run(i32),
    /// A race bot or a rival ghost a client script named (M7b), by its slot.
    ScriptBot(usize),
    ScriptGhost(usize),
}

/// The rider the spectator's camera follows, and its inputs for the coming camera step; none: the player's own rider
/// (single player, a rider of the round). The inputs' presets and skydive values are the disc's: the camera takes its
/// own ride's before the step (`follow::catch_up`), as they are the spectator's camera's, not the rider's.
#[derive(Resource, Default, Clone, Debug)]
pub struct SpectateTarget {
    pub rider: Option<Followed>,
    pub inputs: Option<Inputs>,
}

/// The camera's inputs for a rider that is not the player's own: a session's or a Global Event's, a recorded run, a race
/// bot. `position` and `rotation` are its trajectory's as drawn; `block` is its pose block at that moment with its own
/// velocity word (`GhostPose`; a replay's: `ssx_assets::ghosts::GhostPlayback::recorded_pose`), none for a racer that
/// idles without one: at rest on the ground. `back_press` switches the camera type, for a camera a package's script set
/// on a rider; a spectator's Back opens its list.
pub fn spectate_inputs(
    position: Vec3,
    rotation: Quat,
    block: Option<&GhostPose>,
    finished: bool,
    back_press: bool,
) -> Inputs {
    let velocity = block.map_or(Vec3::ZERO, |b| Vec3::from_array(b.velocity));
    let normal = block.and_then(|b| Vec3::from_array(b.ground_normal).try_normalize());
    Inputs {
        target_pos: position,
        target_up: rotation * Vec3::Y,
        // `VEC_Velocity`; the camera's update filters it as the rider's own rig op does (`Chase::follow_filtered`)
        velocity,
        // TODO(guess): `FLT_TargetSpeed` is the target's `FLT_PlayerSpeed` (m/s, `update_player_speed`), which a pose
        // block does not carry: the block's `VEC_Velocity` (m per 1/60-s tick) × 60 stands in; the lean and the wipeout
        // are the camera's defaults (0, false); settle: the fields the 3P graph reads (what `QueryTask_Cam_GetTarget`
        // 0x82EB4E58 relays) carried beside the block by a later protocol.
        speed: velocity.length() * 60.0,
        ground_normal: normal.unwrap_or(Vec3::Y),
        lean: 0.0,
        airborne: block.is_some_and(|b| b.flags & FLAG_IN_AIR != 0),
        wipeout: false,
        boosting: block.is_some_and(GhostPose::boosting),
        grinding: block.is_some_and(GhostPose::grinding),
        dead: false,
        track_finished: finished,
        aggregate_mass: 0.0,
        bailed_by_avalanche: false,
        alive: true,
        heli_position: Vec3::ZERO,
        heli_interact: false,
        heli_time: 0.0,
        back_press,
        tutorial: TutorialInputs::defaults(rotation, &CameraPresets::DISC),
        presets: CameraPresets::DISC,
        // (the spectating camera takes the player's own switches: `follow::catch_up`)
        qol: Default::default(),
    }
}

/// A trajectory rotation (`x, y, z, w`) as a unit quaternion; a zero or broken one as the identity.
pub fn upright(q: [f32; 4]) -> Quat {
    let q = Quat::from_array(q);
    if q.is_finite() && q.length_squared() > 1e-6 { q.normalize() } else { Quat::IDENTITY }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_followed_riders_inputs_are_its_blocks_and_a_racer_without_one_rests() {
        let block = GhostPose {
            flags: FLAG_IN_AIR,
            velocity: [0.0, 0.0, 0.5],
            velocity_code: 0x4000_0000,
            ground_normal: [0.0, 0.5, 0.5],
            ..crate::testutil::pose(3.0)
        };
        let q = Quat::from_rotation_x(0.3);
        let i = spectate_inputs(Vec3::X, q, Some(&block), true, false);
        assert_eq!((i.target_pos, i.velocity, i.speed), (Vec3::X, Vec3::Z * 0.5, 30.0));
        assert!(i.target_up.distance(q * Vec3::Y) < 1e-6);
        assert!(i.ground_normal.distance(Vec3::new(0.0, 0.5, 0.5).normalize()) < 1e-6);
        assert!(i.airborne && i.grinding && !i.boosting && i.track_finished);
        let still = spectate_inputs(Vec3::X, Quat::IDENTITY, None, false, true);
        assert_eq!((still.velocity, still.speed, still.ground_normal), (Vec3::ZERO, 0.0, Vec3::Y));
        assert!(!still.airborne && !still.grinding && still.back_press);
        assert_eq!(upright([0.0; 4]), Quat::IDENTITY);
        assert_eq!(upright([f32::NAN; 4]), Quat::IDENTITY);
    }
}
