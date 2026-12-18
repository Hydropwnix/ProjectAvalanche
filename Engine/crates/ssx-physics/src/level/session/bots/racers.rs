use glam::Vec3;

use super::{Bot, BotRace};

pub const RACER_POOL: usize = 4;

pub const FADE_WAIT_UPDATES: u32 = 4;
pub const FADE_IN_RATE: f32 = 2.0 / 3.0;
pub const FADE_OUT_RATE: f32 = f32::from_bits(0xBF2A_AAAB);
pub const FADE_AT_TARGET: f32 = f32::from_bits(0x3780_0000);
pub const FADE_TARGET_ZERO: f32 = f32::from_bits(0x3400_0000);

// PORT(choice): one simulation step, 1/SIM_HZ s, per update; the console fades by the time its racers manager's
// stopwatch measured since the previous update (`FUN_82FEE260`, read at 0x82501BC8 and restarted from the time base at
// 0x82501BD8…0x82501BE8; `fmadds` with +0x4C at 0x82501D8C), one update per simulation step, so the step's period while
// the console keeps its rate. The port's fixed steps run in catch-up batches inside one rendered frame, where a
// measured interval would not be the simulated one.
pub const FADE_STEP_S: f32 = 1.0 / crate::SIM_HZ;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacersView {
    pub eye: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub tan_half_v: f32,
    pub aspect: f32,
}

pub const RACERS_VIEW_PULL_BACK: f32 = 10.0;
pub const RACERS_VIEW_FAR: f32 = 110.0;
pub const RACERS_VIEW_NEAR: f32 = 0.5;
pub const RACER_SPHERE_RADIUS: f32 = 1.0;

impl RacersView {
    pub fn of_camera(position: Vec3, forward: Vec3, up: Vec3, aspect: f32) -> Self {
        let forward = forward.normalize_or_zero();
        let right = forward.cross(up).normalize_or_zero();
        let up = right.cross(forward);
        let aspect = ((aspect * 10_000.0).trunc() / 10_000.0).max(f32::MIN_POSITIVE);
        let vfov = 0.75 * std::f32::consts::FRAC_PI_3 / aspect;
        Self {
            eye: position - RACERS_VIEW_PULL_BACK * forward,
            forward,
            right,
            up,
            tan_half_v: (0.5 * vfov).tan(),
            aspect,
        }
    }

    pub fn sees(&self, centre: Vec3, radius: f32) -> bool {
        let d = centre - self.eye;
        let (x, y, z) = (d.dot(self.right), d.dot(self.up), d.dot(self.forward));
        let side = |offset: f32, tan_half: f32| (z * tan_half - offset.abs()) / tan_half.mul_add(tan_half, 1.0).sqrt();
        z - RACERS_VIEW_NEAR >= -radius
            && RACERS_VIEW_FAR - z >= -radius
            && side(x, self.tan_half_v * self.aspect) >= -radius
            && side(y, self.tan_half_v) >= -radius
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacerEntry {
    pub updates: u32,
    pub fade: f32,
    pub target: f32,
    pub rate: f32,
    pub race_clock_ms: u32,
}

impl RacerEntry {
    pub fn activated() -> Self {
        Self { updates: 0, fade: 0.0, target: 1.0, rate: FADE_IN_RATE, race_clock_ms: 0 }
    }

    pub fn update(&mut self, dt_s: f32, removed: bool) -> bool {
        self.updates = self.updates.saturating_add(1);
        if self.updates > FADE_WAIT_UPDATES {
            self.fade = (self.fade + self.rate * dt_s).clamp(0.0, 1.0);
        }
        let mut leaves = false;
        if (self.target - self.fade).abs() < FADE_AT_TARGET {
            (self.rate, self.fade) = (0.0, self.target);
            leaves = (-FADE_TARGET_ZERO..=FADE_TARGET_ZERO).contains(&self.target);
        }
        if removed {
            (self.target, self.rate) = (0.0, FADE_OUT_RATE);
        }
        leaves
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeptPin {
    pub position: Vec3,
    pub rotation: [f32; 4],
}

impl Bot {
    pub fn playing(&self) -> bool {
        !self.removed && self.kept.is_none()
    }

    pub(super) fn end_playback(&mut self, before: f32) {
        self.ended = Some(before);
        if self.request.racer_kind == 1 && self.entry.is_some() {
            let p = self.replay.pose(before);
            let position = Vec3::from_array(p.trajectory_position);
            self.kept = Some(KeptPin { position, rotation: p.trajectory_rotation });
        } else {
            self.removed = true;
        }
    }
}

impl BotRace {
    pub fn on_race_start(&mut self) {
        for b in &mut self.bots {
            (b.fed, b.removed) = (false, false);
        }
    }

    pub fn update_racers(&mut self, dt_s: f32, clocks: &[crate::event::RacerProgress]) {
        let mut leaving = Vec::new();
        for (i, b) in self.bots.iter_mut().enumerate() {
            let removed = b.removed;
            if let Some(e) = b.entry.as_mut() {
                if e.update(dt_s, removed) {
                    leaving.push(i);
                }
                e.race_clock_ms = clocks.get(i).map_or(0, |r| r.clock_ms);
            }
        }
        for i in leaving {
            if let Some(b) = self.bots.get_mut(i) {
                b.entry = None;
            }
        }
        for b in self.bots.iter_mut().filter(|b| b.entry.is_some()) {
            b.present = b.fed;
        }
        let active = self.bots.iter().filter(|b| b.entry.is_some()).count();
        if active < RACER_POOL
            && let Some(b) = self.bots.iter_mut().find(|b| b.entry.is_none() && !b.removed)
        {
            b.entry = Some(RacerEntry::activated());
        }
    }
}

#[cfg(test)]
mod tests;
