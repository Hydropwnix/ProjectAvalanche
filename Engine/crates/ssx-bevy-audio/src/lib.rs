//! The game's audio: the shared output and the music, the sound effects, the rider's audio inputs.

pub mod foot_sounds;
pub mod music;
pub mod sfx;
pub mod sfx_input;

use std::sync::Arc;

use ssx_assets::anim_eval::AudioTagEvent;
use ssx_physics::helicopter::Helicopter;
use ssx_physics::nis::IntroAssets;
use ssx_physics::rider::{RiderState, World as PhysicsWorld};
use ssx_physics::session::{Execution, Session};

/// What the audio reads of the ride each frame: the world's ride (`ssx_bevy_world::ride::Ride::audio_view`; its crate
/// is above this one) lends it to the shell's systems, which run the SFX's and the music's frames with it (pull
/// request #185).
pub struct RideAudioView<'a> {
    /// The ride's executions so far.
    pub steps: u64,
    pub state: &'a RiderState,
    pub session: &'a Session,
    pub world: &'a PhysicsWorld,
    pub heli: Option<&'a Helicopter>,
    /// The newest execution.
    pub last_exec: Option<&'a Execution>,
    pub intro: Option<&'a Arc<IntroAssets>>,
    /// The recent executions' `AudioEventTag`s ([`AudioTagLog`]).
    pub audio_tags: &'a AudioTagLog,
    /// The game shell holds the ride until its level is on screen.
    pub hold: bool,
    /// The game's pause holds the ride.
    pub paused: bool,
    pub rewinding: bool,
    pub rewind_backwards: bool,
}

impl RideAudioView<'_> {
    /// The `AudioEventTag`s of the executions after `step` (see [`AudioTagLog`]).
    pub fn audio_tags_after(&self, step: u64) -> impl Iterator<Item = &AudioTagEvent> {
        self.audio_tags.after(step)
    }
}

/// Where the audio finds the ride in a world (the world's ride as a resource, lent as a [`RideAudioView`]): the shell's
/// lookup, for the level's start, which runs on the world itself.
pub type RideLookup = for<'w> fn(&'w bevy::prelude::World) -> Option<RideAudioView<'w>>;

/// The executions' `AudioEventTag`s until the audio frames have taken them. The game relays each execution's tags to
/// the boarder audio in that execution (0x831213E8 → 0x830E9560); the port's audio frame runs on its own clock, so
/// it takes every execution's tags it has not taken yet. Bounded: an execution's tags older than
/// [`AudioTagLog::KEPT_STEPS`] executions are dropped (the audio did not run meanwhile: a load or a held window), so
/// no stale foley is played after it.
#[derive(Clone, Debug, Default)]
pub struct AudioTagLog {
    entries: std::collections::VecDeque<(u64, ssx_assets::anim_eval::AudioTagEvent)>,
}

impl AudioTagLog {
    /// Executions kept: one second at 30 Hz.
    pub const KEPT_STEPS: u64 = 30;

    /// The tags of execution `step`.
    pub fn record(&mut self, step: u64, tags: &[ssx_assets::anim_eval::AudioTagEvent]) {
        self.entries.extend(tags.iter().map(|t| (step, t.clone())));
        while self.entries.front().is_some_and(|(s, _)| s + Self::KEPT_STEPS < step) {
            self.entries.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The tags of the executions after `step`, in order.
    pub fn after(&self, step: u64) -> impl Iterator<Item = &ssx_assets::anim_eval::AudioTagEvent> {
        self.entries.iter().filter(move |(s, _)| *s > step).map(|(_, t)| t)
    }
}

#[cfg(test)]
mod audio_tag_tests {
    use super::AudioTagLog;
    use ssx_assets::anim_eval::AudioTagEvent;

    fn tag(name: &str) -> AudioTagEvent {
        AudioTagEvent { name: name.into(), system: 4139, event: 0 }
    }

    fn names<'a>(it: impl Iterator<Item = &'a AudioTagEvent>) -> Vec<&'a str> {
        it.map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn every_executions_tags_are_taken_once_in_order() {
        let mut log = AudioTagLog::default();
        log.record(1, &[tag("F_Board_Grab")]);
        // two executions before the next audio frame: both reach it
        log.record(2, &[tag("BootBinding_In")]);
        log.record(3, &[tag("F_Board_Release"), tag("Spin_Swish")]);
        assert_eq!(names(log.after(1)), ["BootBinding_In", "F_Board_Release", "Spin_Swish"]);
        // a frame that already took execution 3 gets nothing more
        assert!(log.after(3).next().is_none());
    }

    #[test]
    fn old_executions_are_dropped() {
        let mut log = AudioTagLog::default();
        log.record(1, &[tag("old")]);
        log.record(1 + AudioTagLog::KEPT_STEPS, &[tag("kept")]);
        assert_eq!(names(log.after(0)), ["old", "kept"]);
        log.record(2 + AudioTagLog::KEPT_STEPS, &[]);
        assert_eq!(names(log.after(0)), ["kept"]);
        log.clear();
        assert!(log.after(0).next().is_none());
    }
}
