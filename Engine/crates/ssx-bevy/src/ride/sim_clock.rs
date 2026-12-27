use bevy::prelude::*;
use ssx_physics::SIM_HZ;

use super::Ride;

pub use ssx_bevy_core::GameTime;
#[cfg(test)]
use ssx_bevy_core::{WRAP_NS, interpolate, step_ns, view_seconds};

pub(super) fn register(app: &mut App) {
    ssx_bevy_core::register_time(app);
}

pub(crate) fn register_viewer(app: &mut App) {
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

pub(super) fn draw_with_ride(mut clock: ResMut<GameTime>, ride: Res<Ride>) {
    clock.draw_at(ride.render_frac());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_the_delta_in_nanoseconds_toward_zero() {
        assert_eq!(step_ns(1.0 / 30.0), 33_333_336);
        assert_eq!(step_ns(0.0), 0);
        assert_eq!(step_ns(1.0 / 60.0), 16_666_668);
    }

    #[test]
    fn the_view_seconds_wrap_at_8388_s() {
        assert_eq!(view_seconds(0), 0.0);
        assert_eq!(view_seconds(WRAP_NS), 0.0);
        assert_eq!(view_seconds(WRAP_NS + 1_500_000_000), 1.5);
        assert_eq!(WRAP_NS, 8_388_000_000_000);
        assert_eq!(view_seconds(WRAP_NS - 1), 8388.0);
    }

    #[test]
    fn the_frame_blends_the_last_two_steps() {
        let mut c = GameTime::default();
        c.step(1.0);
        c.step(1.0);
        c.draw_at(0.25);
        assert_eq!(c.seconds(), 1.25);
        c.step(0.0);
        c.draw_at(0.5);
        assert_eq!(c.seconds(), 2.0);
        assert_eq!(interpolate(1.0, 3.0, 0.5), 2.0);
    }

    #[test]
    fn a_held_time_is_drawn_as_is() {
        let mut c = GameTime { held: Some(42.5), ..default() };
        c.step(1.0 / 30.0);
        c.draw_at(0.3);
        assert_eq!(c.seconds(), 42.5);
    }
}
