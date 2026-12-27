//! The ride's steps on the game simulation's clock and the frame's `gameTime` they give ([`GameTime`], with the
//! clock's own description: `ssx_bevy_core::ride_shared`, `Docs/research/post-fog-sky.md` §6.4).

use bevy::prelude::*;
use ssx_physics::SIM_HZ;

use ssx_bevy_core::ride_shared::GameTime;

use super::Ride;

/// Registers the clock ([`GameTime`]: `ssx_bevy_core::ride_shared::register_time`).
pub(super) fn register(app: &mut App) {
    ssx_bevy_core::ride_shared::register_time(app);
}

/// The asset viewer's: the clock without a ride (its fly camera).
pub fn register_viewer(app: &mut App) {
    app.add_systems(FixedUpdate, step_without_ride.run_if(not(resource_exists::<Ride>)))
        .add_systems(Update, draw_without_ride.run_if(not(resource_exists::<Ride>)));
}

// PORT(choice): in the asset viewer without a ride (its fly camera: no simulation runs) the clock steps 1/30 s at every
// tick of Bevy's fixed clock (`Time<Fixed>` at SIM_HZ = 30) and is drawn at that clock's overstep, so the waves move as
// in a ride at 30 steps a second; the console has no view without its simulation.
fn step_without_ride(mut clock: ResMut<GameTime>) {
    clock.step(1.0 / SIM_HZ);
}

fn draw_without_ride(mut clock: ResMut<GameTime>, fixed: Res<Time<Fixed>>) {
    clock.draw_at(fixed.overstep_fraction());
}

/// The frame's `gameTime` at the ride's render fraction (after `place_rider`, which sets it).
pub(super) fn draw_with_ride(mut clock: ResMut<GameTime>, ride: Res<Ride>) {
    clock.draw_at(ride.render_frac());
}
