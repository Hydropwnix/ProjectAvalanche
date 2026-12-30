use bevy::math::Vec3;
use ssx_assets::ghosts::{Feed, GhostPlayback, GhostReplay};
use ssx_physics::event::{Course, racer_course_inputs};

use super::{BotClock, CatchUpCurve, catch_up_factor};

#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub(super) running: bool,
    pub(super) clock: BotClock,
    pub(super) advance: f32,
    pub(super) factor: f32,
    feed: GhostPlayback,
    kept: bool,
    position: Option<Vec3>,
    pub(super) lead: f32,
    pub(super) height_left: f32,
    pub(super) finished: bool,
    touching_end: bool,
}

impl Slot {
    pub(super) fn new(replay: &GhostReplay) -> Self {
        let mut feed = GhostPlayback::new();
        feed.activate(replay);
        Self {
            running: false,
            clock: BotClock::default(),
            advance: 0.0,
            factor: 1.0,
            feed,
            kept: false,
            position: None,
            lead: 0.0,
            height_left: f32::MAX,
            finished: false,
            touching_end: false,
        }
    }

    pub(super) fn place(&self, idle: Option<Vec3>) -> Option<Vec3> {
        self.position.or(idle)
    }

    pub(super) fn touch(&mut self, touching: bool) {
        self.touching_end = touching;
    }

    pub(super) fn feed(&mut self, replay: &GhostReplay, curve: Option<&CatchUpCurve>, race_start: bool, dt: f32) {
        self.advance = 0.0;
        if race_start {
            if !self.feed.playing() {
                self.feed.start();
                self.kept = false;
            }
            (self.running, self.clock) = (true, BotClock::default());
        }
        if !self.running || self.kept {
            return;
        }
        self.factor = catch_up_factor(curve, self.lead, self.height_left, self.finished);
        let before = self.clock.seconds;
        self.clock.advance(self.factor, dt);
        self.advance = self.clock.seconds - before;
        if self.feed.update_at(replay, self.clock.seconds) == Feed::Ended {
            self.kept = true;
            return;
        }
        if let Some(p) = self.feed.pose(replay) {
            self.position = Some(Vec3::from_array(p.trajectory_position));
        }
    }

    pub(super) fn score(&mut self, course: Option<Course>, y: Option<f32>, player_y: f32) {
        if self.finished {
            return;
        }
        if let (Some(c), Some(y)) = (course, y) {
            (_, self.lead, self.height_left) = racer_course_inputs(&c, y, player_y);
        }
        if self.touching_end {
            self.finished = true;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Execution {
    pub(super) steps: u64,
    pub(super) now: f32,
    pub(super) race_start: bool,
    pub(super) running: bool,
    pub(super) waiting: bool,
    pub(super) rewinding: bool,
    pub(super) idle: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Take {
    Nothing,
    Reset,
    Step { dt: f32, race_start: bool, score: bool },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FeedState {
    steps: u64,
    now: f32,
    race_start: bool,
    running: bool,
    dirty: bool,
}

impl FeedState {
    pub(super) fn take(&mut self, x: &Execution) -> Take {
        let last = *self;
        if x.steps < last.steps || (x.idle && last.dirty) {
            *self = Self { steps: x.steps, now: x.now, race_start: x.race_start, running: x.running, dirty: false };
            return Take::Reset;
        }
        if x.steps == last.steps {
            return Take::Nothing;
        }
        let score = (last.running || x.race_start) && !x.waiting && !x.rewinding;
        let race_start = last.race_start;
        let dirty = last.dirty || race_start || score;
        *self = Self { steps: x.steps, now: x.now, race_start: x.race_start, running: x.running, dirty };
        Take::Step { dt: x.now - last.now, race_start, score }
    }
}

#[cfg(test)]
mod tests;
