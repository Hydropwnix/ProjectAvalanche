// PORT(choice): the rider a spectator watches throws the player's full snow spray (the `ge_snowspray` of the rider the
// console plays), in place of the bots' `lod_snowspray`: that one has a carve, a landing and a jump effect made for
// riders far away, and no trail in deep snow. The spectator's own rider waits, so its effects are free. The console has
// no spectator.

use bevy::prelude::*;
use ssx_assets::ghosts::GhostPose;
use ssx_formats::ghost::{CARVING_RANGE, FLAG_GROUND_RAY};
use ssx_physics::collision::CollisionWorld;
use ssx_physics::surface::{self, AMBIENT_OCCLUSION, ICE, POWDER, ROCK, SNOW_COVERAGE, Weights};

use super::spray::SprayInputs;
use crate::camera::spectator::Spectator;

/// A drawn rider with a spray, by the pool that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rider {
    Bot(usize),
    Live(u16),
    Streamed(usize),
}

/// Another rider has to be this much nearer than the one whose spray is drawn in full.
const NEARER: f32 = 0.7;
const RAY_UP: f32 = 1.0;
const RAY_LENGTH: f32 = 4.0;
/// `INT_GroundContact`'s bit of a pose's packed velocity.
const GRINDING: u32 = 0x4000_0000;
/// The least snow under the board that its spray on ice is worked out from.
const LEAST_COVERAGE: f32 = 0.05;

/// A pose's spray without what its packing adds: 10 bits a side of ±1.5, cut down to the step below, made a board that
/// only runs straight throw snow all the time.
fn carving(pose: &GhostPose) -> Vec3 {
    let step = CARVING_RANGE / 512.0;
    Vec3::from_array(pose.snow_spray_carving.map(|v| {
        let code = (v / step).round();
        if code == 0.0 || code == -1.0 { 0.0 } else { (code + 0.5) * step }
    }))
}

/// The rider watched, by its place; in the free camera the nearest one.
pub(super) fn choose(
    now: Option<Rider>,
    spectator: &Spectator,
    camera: Vec3,
    riders: impl Iterator<Item = (Rider, Vec3)>,
) -> Option<Rider> {
    if !spectator.active() {
        return None;
    }
    let at = spectator.watched.unwrap_or(camera);
    let mut nearest: Option<(Rider, f32)> = None;
    let mut kept = None;
    for (rider, place) in riders {
        let d = place.distance(at);
        if !d.is_finite() {
            continue;
        }
        if now == Some(rider) {
            kept = Some((rider, d));
        }
        if nearest.is_none_or(|n| d < n.1) {
            nearest = Some((rider, d));
        }
    }
    match (kept, nearest) {
        (Some(k), Some(n)) if n.1 >= k.1 * NEARER => Some(k.0),
        (_, n) => n.map(|n| n.0),
    }
}

/// The snow, ice or rock under `pose`, as the rider's own probe reads it; the console's air values off the ground.
fn under(pose: &GhostPose, collision: &CollisionWorld) -> Weights {
    let from = Vec3::from_array(pose.trajectory_position) + Vec3::Y * RAY_UP;
    let hit = Some(from)
        .filter(|f| f.is_finite() && pose.flags & FLAG_GROUND_RAY != 0)
        .and_then(|f| collision.ray_cast(f, -Vec3::Y, RAY_LENGTH));
    hit.map_or_else(surface::no_contact_weights, |h| collision.surface_weights(h.cluster, h.tri, h.bary, h.normal.y))
}

/// What the player's spray goes by, from a sent pose and the ground under it.
pub(super) fn inputs(pose: &GhostPose, collision: &CollisionWorld) -> SprayInputs {
    of(pose, &under(pose, collision))
}

fn of(pose: &GhostPose, w: &Weights) -> SprayInputs {
    let bot = SprayInputs { snow_spray: carving(pose), ..super::update::bot_spray_inputs(pose) };
    let ice = if pose.snow_coverage > LEAST_COVERAGE { w[ICE].clamp(0.0, 1.0) / pose.snow_coverage } else { 0.0 };
    SprayInputs {
        // (a pose holds the spray's part on snow alone)
        ice_spray: bot.snow_spray * ice,
        depth_below_snow: pose.depth_below_snow,
        grinding: pose.velocity_code & GRINDING != 0,
        powder: w[POWDER],
        packed: [w[0], w[1], w[2], w[3], w[4]],
        ice: w[ICE],
        rock: w[ROCK],
        ground_normal: Vec3::from_array(pose.ground_normal),
        ao: if bot.ground_contact && w[SNOW_COVERAGE] > 0.0 { w[AMBIENT_OCCLUSION] } else { 0.5 },
        ..bot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::spectator::Source;

    #[test]
    fn the_watched_rider_has_the_full_spray_and_the_nearest_one_in_the_free_camera() {
        let mut s = Spectator::default();
        let (a, b) = ((Rider::Live(1), Vec3::X * 10.0), (Rider::Live(2), Vec3::X * 50.0));
        assert_eq!(choose(None, &s, Vec3::ZERO, [a, b].into_iter()), None, "a player rides");
        s.set(Source::LiveEvent, true);
        s.watched = Some(b.1);
        assert_eq!(choose(Some(a.0), &s, Vec3::ZERO, [a, b].into_iter()), Some(b.0), "the watched one");
        s.watched = None;
        assert_eq!(choose(None, &s, Vec3::ZERO, [a, b].into_iter()), Some(a.0), "the nearest to the camera");
        let between = Vec3::X * 31.0;
        assert_eq!(choose(Some(a.0), &s, between, [a, b].into_iter()), Some(a.0), "no change for a little nearer");
        assert_eq!(choose(Some(a.0), &s, between, [b].into_iter()), Some(b.0), "the first one left");
        assert_eq!(choose(Some(a.0), &s, between, [].into_iter()), None);
    }

    #[test]
    fn a_pose_on_packed_snow_drives_the_players_packed_spray_and_its_trail_by_the_depth() {
        let mut w = surface::no_contact_weights();
        (w[POWDER], w[0], w[ICE], w[AMBIENT_OCCLUSION]) = (0.1, 0.9, 0.0, 0.8);
        let mut pose = crate::particles::update::tests::pose(0.0);
        pose.flags = FLAG_GROUND_RAY;
        (pose.snow_spray_carving, pose.snow_spray_speed) = ([0.1, 0.0, 0.0], 0.4);
        (pose.snow_coverage, pose.depth_below_snow) = (1.0, 0.3);
        let i = of(&pose, &w);
        assert_eq!((i.packed[0], i.powder, i.depth_below_snow, i.ao, i.grinding), (0.9, 0.1, 0.3, 0.8, false));
        let mut driver = super::super::spray::SnowSprayDriver::new(false);
        let on = driver.update(&i, &[[true; 6]; 3]);
        assert!(on.iter().all(|s| s.0 == 1 && s.2), "the packed row alone: {on:?}");
        assert!(driver.is_on(1, 0) && driver.is_on(1, ssx_assets::particles::SprayKind::Trail as usize));
        pose.snow_spray_carving = [-CARVING_RANGE / 512.0, 0.0, 0.0];
        assert_eq!(of(&pose, &w).snow_spray, Vec3::ZERO, "a straight run");
        pose.velocity_code = GRINDING;
        assert!(of(&pose, &w).grinding);
    }
}
