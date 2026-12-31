//! The snow spray of the rider a spectator watches: the player's own effects, driven by that rider's pose block and the
//! ground under it.
// Docs/research/particles.md §6.8

// PORT(choice): the rider a spectator watches throws the player's full snow spray (the `ge_snowspray` of the rider the
// console plays), in place of the bots' `lod_snowspray`: that one has a carve, a landing and a jump effect made for
// riders far away, and no trail in deep snow. The spectator's own rider waits, so its effects are free. The console has
// no spectator.

use bevy::prelude::*;
use ssx_assets::ghosts::GhostPose;
use ssx_formats::ghost::{CARVING_RANGE, FLAG_GROUND_RAY, FLAG_IN_AIR};
use ssx_physics::controllers::GroundAo;
use ssx_physics::probe::ProbeInputs;
use ssx_physics::rider::World as PhysicsWorld;
use ssx_physics::surface::{self, ICE, POWDER, ROCK, Weights};

use super::spray::SprayInputs;
use crate::camera::spectator::Spectator;

/// A drawn rider with a spray, by the pool that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rider {
    Bot(usize),
    Live(u16),
    Streamed(usize),
}

/// The rider whose spray is drawn in full, and the ambient occlusion of the ground it rode over.
#[derive(Default)]
pub(super) struct Watched {
    pub rider: Option<Rider>,
    ao: GroundAo,
}

// PORT(choice): in the free camera the full spray goes to the nearest rider, and to another one only where that one is
// less than 0.7 times as far: two riders side by side would swap it every step. The console has no spectator.
const NEARER: f32 = 0.7;
// PORT(choice): a pose block has the spray's part on snow alone (`VEC_SnowSprayCarving`, the spray times the snow
// coverage, 0x82CCB230…0x82CCB2BC; the part on ice is the same spray times the ice): the ice's part is worked out from
// it, and none below this coverage, where the block's 10 bits hold too little of the spray. The console's own rider has
// both (`VEC_IceSprayCarving`); its replayed ones only the first.
const LEAST_COVERAGE: f32 = 0.05;

impl Watched {
    /// Another rider (or none): its ground from now on.
    pub fn take(&mut self, rider: Option<Rider>) {
        *self = Self { rider, ao: GroundAo::default() };
    }

    /// What the player's spray goes by in this step, from the rider's pose block, its board and the ground under it.
    pub fn inputs(&mut self, pose: &GhostPose, board: Vec3, world: &PhysicsWorld) -> SprayInputs {
        let ground = under(pose, board, world);
        self.ao.sample(ground.as_ref());
        SprayInputs { ao: self.ao.mean(), ..of(pose, &ground.unwrap_or_else(surface::no_contact_weights)) }
    }
}

/// A pose's carving spray without what its packing adds.
// PORT(choice): the block's spray is packed to 10 bits a side of ±1.5, cut down to the step below (0x82CB6E88), so a
// board that only runs straight reads as spraying by a step (0.003, above the driver's 0.001) wherever a side is just
// below 0: the two steps about 0 are none, any other its middle. The console's bots spray by the block as it is.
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

/// The surface under the rider: what the console's own ground probe finds for it (`World::ground_query`, 0x82CDF590 and
/// its selection); none without ground.
fn under(pose: &GhostPose, board: Vec3, world: &PhysicsWorld) -> Option<Weights> {
    let probe = probe(pose, board)?;
    let ballistic = world.ballistic_probe(probe.traj, probe.velocity, probe.wind, probe.in_air, ssx_physics::DT_TICKS);
    world.ground_query(&probe, &ballistic).raw.map(|c| c.weights)
}

/// What the probe reads, from the block's trajectory, ground normal and velocity; none without the block's ground ray, or
/// for a hostile sender's block with a value that is not finite.
// PORT(choice): a pose block has no surface weights, so the spectator's level gives them. The drawn board stands in for
// the `Ground` joint, which the block does not have either; the wind, which only drops a hit the rider flies past, is
// left out. The console asks its probe for its own rider alone.
fn probe(pose: &GhostPose, board: Vec3) -> Option<ProbeInputs> {
    let (traj, velocity) = (Vec3::from_array(pose.trajectory_position), Vec3::from_array(pose.velocity));
    let finite = traj.is_finite() && velocity.is_finite() && board.is_finite();
    (pose.flags & FLAG_GROUND_RAY != 0 && finite).then(|| ProbeInputs {
        traj,
        joint: board,
        prev_normal: Vec3::from_array(pose.ground_normal).try_normalize().unwrap_or(Vec3::Y),
        velocity,
        in_air: pose.flags & FLAG_IN_AIR != 0,
        short: false,
        grinding: pose.grinding(),
        uber_in_air: false,
        wind: Vec3::ZERO,
        query_enabled: true,
    })
}

fn of(pose: &GhostPose, w: &Weights) -> SprayInputs {
    let bot = SprayInputs { snow_spray: carving(pose), ..super::update::bot_spray_inputs(pose) };
    let ice = if pose.snow_coverage > LEAST_COVERAGE { w[ICE].clamp(0.0, 1.0) / pose.snow_coverage } else { 0.0 };
    SprayInputs {
        ice_spray: bot.snow_spray * ice,
        depth_below_snow: pose.depth_below_snow,
        grinding: pose.grinding(),
        powder: w[POWDER],
        packed: [w[0], w[1], w[2], w[3], w[4]],
        ice: w[ICE],
        rock: w[ROCK],
        ground_normal: Vec3::from_array(pose.ground_normal),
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
        (w[POWDER], w[0], w[ICE]) = (0.1, 0.9, 0.0);
        let mut pose = crate::testutil::pose(0.0);
        pose.flags = FLAG_GROUND_RAY;
        (pose.snow_spray_carving, pose.snow_spray_speed) = ([0.1, 0.0, 0.0], 0.4);
        (pose.snow_coverage, pose.depth_below_snow) = (1.0, 0.3);
        let i = of(&pose, &w);
        assert_eq!((i.packed[0], i.powder, i.depth_below_snow, i.grinding), (0.9, 0.1, 0.3, false));
        let mut driver = super::super::spray::SnowSprayDriver::new(false);
        let on = driver.update(&i, &[[true; 6]; 3]);
        assert!(on.iter().all(|s| s.0 == 1 && s.2), "the packed row alone: {on:?}");
        assert!(driver.is_on(1, 0) && driver.is_on(1, ssx_assets::particles::SprayKind::Trail as usize));
        pose.snow_spray_carving = [-CARVING_RANGE / 512.0, 0.0, 0.0];
        assert_eq!(of(&pose, &w).snow_spray, Vec3::ZERO, "a straight run");
        pose.velocity_code = 0x4000_0000;
        assert!(of(&pose, &w).grinding);
    }

    #[test]
    fn the_probe_goes_by_the_block_and_a_broken_one_has_none() {
        let mut pose = crate::testutil::pose(5.0);
        assert!(probe(&pose, Vec3::X).is_none(), "no ground ray");
        (pose.flags, pose.ground_normal) = (FLAG_GROUND_RAY | FLAG_IN_AIR, [0.0, 0.0, 2.0]);
        let p = probe(&pose, Vec3::X).expect("a ground ray");
        assert_eq!((p.traj, p.joint, p.prev_normal, p.in_air), (Vec3::X * 5.0, Vec3::X, Vec3::Z, true));
        assert!(probe(&pose, Vec3::NAN).is_none());
        pose.velocity[0] = f32::INFINITY;
        assert!(probe(&pose, Vec3::X).is_none());
    }
}
