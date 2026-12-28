use std::sync::{Arc, Mutex};

use super::game_vars::fctiwz;
use super::vars::{Vars, id};
use crate::sfx_game::AudioTuning;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Race,
    Trick,
    Survive,
    SurviveToDeath,
    Other,
}

impl EventKind {
    pub fn from_kind(kind: i32) -> Self {
        match kind {
            1 | 5 => Self::Race,
            2 => Self::Trick,
            3 => Self::Survive,
            4 => Self::SurviveToDeath,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DeathCauses {
    pub health: bool,
    pub freezing: bool,
    pub asphyxia: bool,
    pub death_volume: bool,
    pub wingsuit_gap: bool,
    pub wingsuit_deployed: bool,
    pub ridge: bool,
    pub jump_short: bool,
    pub heli_grab: bool,
}

#[derive(Clone, Debug)]
pub struct Trigger {
    pub name: &'static str,
    pub params: Vec<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrickMsg {
    pub points_captured: bool,
    pub bad_landing: bool,
    pub air_bank: f32,
    pub grind_bank: f32,
    pub interactions_bank: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    Intro,
    Landing(TrickMsg),
    RaceTime,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CollisionMsg {
    pub impact: f32,
    pub side: i32,
    pub material: Option<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PassingMsg {
    pub rival: u32,
    pub side: i32,
    pub distance: f32,
}

pub fn passing_side(gap: f32, last: f32) -> (Option<i32>, f32) {
    if !matches!(gap.abs().partial_cmp(&1.0), Some(std::cmp::Ordering::Greater)) {
        return (None, last);
    }
    let side = if gap < 0.0 && last > 0.0 {
        Some(2)
    } else if gap > 0.0 && last < 0.0 {
        Some(1)
    } else {
        None
    };
    (side, gap)
}

pub fn impact_side(v: [f32; 3], board_particle: bool) -> i32 {
    let [x, y, z] = v;
    let (mut side, mut most) = (if y > 0.0 { 1 } else { 2 }, y.abs());
    if x.abs() > most {
        (side, most) = (if x > 0.0 { 3 } else { 4 }, x.abs());
    }
    if z.abs() > most {
        side = if z > 0.0 { 5 } else { 6 };
    }
    if board_particle { 2 } else { side }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpeechFrame {
    pub time: f32,
    pub speed: f32,
    pub distance: f32,
    pub track_length: f32,
    pub boost: f32,
    pub boost_enabled: bool,
    pub awesome: bool,
    pub dead: bool,
    pub tunnel: bool,
    pub rewinding: bool,
    pub vignette_temperature: f32,
    pub health: f32,
    pub vignette_oxygen: f32,
    pub internal_temperature: f32,
    pub in_shade: bool,
    pub jumped: bool,
    pub landed: usize,
    pub avalanche: Option<(f32, f32, f32, f32)>,
    pub race_ms: Option<i32>,
    pub points: f32,
    pub flight_distance: f32,
    pub paused: bool,
    pub rewind_speed: f32,
    pub split_gap: f32,
    pub weather: Option<WeatherMsg>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherMsg {
    pub wind_speed: f32,
    pub precipitation: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaceBlock {
    pub points: f32,
    pub position: i32,
    pub player: f32,
    pub rivals: [f32; 3],
}

pub const ALLOCATOR_FILL: u32 = 0xCDCD_CDCD;

impl Default for RaceBlock {
    fn default() -> Self {
        let f = f32::from_bits(ALLOCATOR_FILL);
        Self { points: f, position: ALLOCATOR_FILL as i32, player: f, rivals: [f; 3] }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GameInfoRace(Arc<Mutex<RaceBlock>>);

impl GameInfoRace {
    pub fn with<R>(&self, f: impl FnOnce(&mut RaceBlock) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Clone, Debug)]
pub struct SpeechGame {
    pub pilot: i32,
    pub rider: i32,
    pub weather: i32,
    pub kind: EventKind,
    pub tuning: AudioTuning,
    pub tutorial: i32,
    cause: i32,
    pub previous_cause: i32,
    pub dd: bool,
    pub dd_hold: bool,
    pub goals: [i32; 4],
    set_up: bool,
    pub race: GameInfoRace,
    timers: super::timers::TimerQueue<Call>,
    flight_param: i32,
    wingsuit_param: i32,
    run_started: bool,
    run_ended: bool,
    finished: bool,
    awesome_since: Option<f32>,
    in_avalanche: bool,
    jump_time: f32,
    air_time: f32,
    rivals: [Option<Rival>; 3],
    alive: i32,
    pub names: super::rivals::RivalNames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rival {
    pub audio: u32,
    pub speech_id: i32,
}

fn death_mask(code: i32) -> i32 {
    match code {
        0xB => 0x104,
        0xA => 0x204,
        7 => 0x44,
        6 => 0x14,
        9 => 0x24,
        8 => 6,
        5 => 5,
        4 => 0xC,
        _ => 4,
    }
}

impl SpeechGame {
    pub fn new(pilot: i32, rider: i32, weather: i32, kind: EventKind, tuning: AudioTuning) -> Self {
        Self {
            pilot,
            rider,
            weather,
            kind,
            tuning,
            tutorial: 0,
            cause: 0,
            previous_cause: 0,
            dd: false,
            dd_hold: false,
            goals: [0; 4],
            set_up: false,
            race: GameInfoRace::default(),
            timers: super::timers::TimerQueue::default(),
            flight_param: 0,
            wingsuit_param: 0,
            run_started: false,
            run_ended: false,
            finished: false,
            awesome_since: None,
            in_avalanche: false,
            jump_time: 0.0,
            air_time: 0.0,
            rivals: [None; 3],
            alive: 0,
            names: Default::default(),
        }
    }

    fn cause_code(&self, c: &DeathCauses) -> Option<i32> {
        Some(if c.death_volume {
            if c.wingsuit_gap {
                if c.wingsuit_deployed { 0xB } else { 0xA }
            } else if c.ridge {
                7
            } else if c.jump_short {
                6
            } else {
                3
            }
        } else if c.asphyxia {
            9
        } else if c.freezing {
            8
        } else if c.health {
            if self.in_avalanche { 5 } else { 4 }
        } else {
            return None;
        })
    }

    pub fn event_setup(&mut self, vars: &mut Vars, time: f32, avalanche_probability: f32) {
        self.set_up = true;
        vars.set(id::RACE_IS_ACTIVE, 0);
        vars.set(id::RIDER_IS_IN_DEATH_STATE, 0);
        if self.previous_cause != 0 {
            let reason = match self.previous_cause {
                0xB => 9,
                0xA => 10,
                7 => 7,
                6 => 5,
                3 => 3,
                9 => 6,
                8 => 2,
                5 => 1,
                4 => 4,
                _ => 0,
            };
            vars.set(id::PREVIOUS_DEATH_REASON, reason);
        }
        let win = match self.kind {
            EventKind::Race => 2,
            EventKind::Trick => 1,
            EventKind::Survive => 3,
            EventKind::SurviveToDeath | EventKind::Other => 4,
        };
        vars.set(id::TRACK_WIN_CONDITION, win);
        let [goal, _, _, bronze] = self.goals;
        let (race, trick) = match self.kind {
            EventKind::Race => ([goal, bronze], [0, 0]),
            EventKind::Trick => ([0, 0], [goal, bronze]),
            _ => ([0, 0], [0, 0]),
        };
        vars.set(id::GOAL_RACE_TIME_TO_BEAT, race[0]);
        vars.set(id::GOAL_RACE_MINIMUM_TIME_TO_BEAT, race[1]);
        vars.set(id::GOAL_TRICK_POINTS_TOTAL_TO_BEAT, trick[0]);
        vars.set(id::GOAL_TRICK_MINIMUM_POINTS_TO_BEAT, trick[1]);
        vars.set(id::DROP_AVALANCHE_PROBABILITY, (avalanche_probability * 100.0) as i32);
        self.run_ended = false;
        if !(self.dd && self.dd_hold && self.previous_cause == 0) {
            self.timers.queue(self.tuning.intro_delay(), Call::Intro, time);
        }
    }

    pub fn race_start(&mut self, vars: &mut Vars, time: f32, out: &mut Vec<Trigger>) {
        vars.set(id::BOTS_TOTAL_AT_START, self.alive);
        vars.set(id::BOTS_STILL_ALIVE_DURING_RUN, self.alive);
        vars.set(id::RACE_IS_ACTIVE, 1);
        vars.set(id::DEATH_REASON, 0);
        self.finished = false;
        if !self.run_started || self.kind == EventKind::SurviveToDeath {
            self.run_started = true;
            let _ = time;
            if matches!(self.tutorial, 1 | 2) {
                out.push(Trigger { name: "trigger_TUTORIAL", params: vec![1] });
            } else {
                out.push(Trigger { name: "trigger_RUN_START", params: vec![self.pilot, self.rider, self.weather] });
            }
        }
    }

    pub fn restart(&mut self) {
        self.timers.clear();
        self.run_started = false;
        if self.cause == 0 {
            self.cause = 1;
        }
        self.previous_cause = self.cause;
    }

    pub fn death(&mut self, vars: &mut Vars, c: &DeathCauses, out: &mut Vec<Trigger>) {
        vars.set(id::RACE_IS_ACTIVE, 0);
        let reason = if c.death_volume {
            if c.wingsuit_gap {
                if c.wingsuit_deployed { 9 } else { 10 }
            } else if c.ridge {
                7
            } else if c.jump_short {
                5
            } else {
                3
            }
        } else if c.asphyxia {
            6
        } else if c.freezing {
            2
        } else if !c.health {
            0
        } else if vars.raw(id::IS_RIDING_IN_AVALANCHE) == 1 {
            1
        } else {
            4
        };
        vars.set(id::DEATH_REASON, reason);
        if let Some(code) = self.cause_code(c) {
            self.cause = code;
        }
        out.push(Trigger { name: "trigger_DEATH", params: vec![self.pilot, self.rider, 0, death_mask(self.cause)] });
    }

    pub fn collision(&mut self, vars: &mut Vars, m: &CollisionMsg, out: &mut Vec<Trigger>) {
        let counted = self.tuning.collision_impact() <= m.impact;
        if counted && m.material != Some(0x1A) {
            let n = vars.raw(id::RIDER_CUMULATIVE_COLLISIONS);
            vars.set(id::RIDER_CUMULATIVE_COLLISIONS, n.wrapping_add(1));
        }
        if !counted || m.side == 1 {
            return;
        }
        let kind = match m.material {
            Some(0x11..=0x13) => 1,
            Some(0x15..=0x17 | 0x1A) => return,
            _ => 2,
        };
        out.push(Trigger { name: "trigger_COLLISION", params: vec![self.pilot, self.rider, kind, -1, -1] });
    }

    pub fn split(&mut self, time: f32) {
        self.timers.queue(self.tuning.race_time_delay(), Call::RaceTime, time);
    }

    pub fn rival_joined(&mut self, audio: u32, character: u32) {
        self.alive = self.alive.wrapping_add(1);
        let speech_id = self.names.speech_id(character);
        // PORT(choice): a fourth rival gets no slot and writes nothing. Every event on the disc has at most three bots
        // (`bot_race`: 19 of the 37 bot events race 3, 17 race 1, one none), so only a mod's event or the port's online race brings a
        // fourth. The console's slot search (0x830D3970) gave it slot 6, whose stores (0x830D2680) land on the game
        // info's +0x290…+0x2BC (the level's set-up block, the event kind +0x294 among it) and +0x330 (the first word
        // of the weather name that the trigger module's set-up 0x830D63F8 compares with "wind").
        if let Some(slot) = self.rivals.iter_mut().find(|r| r.is_none()) {
            *slot = Some(Rival { audio, speech_id });
        }
    }

    pub fn rivals_removed(&mut self) {
        self.rivals = [None; 3];
        self.alive = 0;
    }

    pub fn passing(&mut self, m: &PassingMsg, out: &mut Vec<Trigger>) {
        let near = m.distance < self.tuning.passing_distance();
        let found = self.rivals.iter().enumerate().find_map(|(k, r)| r.filter(|r| r.audio == m.rival).map(|r| (k, r)));
        let Some((k, r)) = found.filter(|_| near) else { return };
        let side = match m.side {
            2 => 1,
            1 => 2,
            _ => return,
        };
        out.push(Trigger {
            name: "trigger_RACE_PASSING_OPPONENT",
            params: vec![self.pilot, self.rider, r.speech_id, k as i32 + 2, side],
        });
    }

    pub fn rival_progress(&mut self, audio: u32, descent: f32) {
        if let Some(k) = self.rivals.iter().position(|r| r.is_some_and(|r| r.audio == audio)) {
            self.race.with(|b| b.rivals[k] = descent);
        }
    }

    pub fn weather_message(vars: &mut Vars, m: &WeatherMsg) {
        for (var, max, x) in [
            (id::WIND_SPEED, id::WIND_SPEED_MAX_THIS_RUN, m.wind_speed),
            (id::PRECIPITATION_INTENSITY, id::PRECIPITATION_INTENSITY_MAX_THIS_RUN, m.precipitation),
        ] {
            let v = fctiwz(x * 100.0);
            vars.set(var, v);
            if vars.get(max) < v {
                vars.set(max, v);
            }
        }
    }

    pub fn race_position(&self, b: &RaceBlock) -> Option<i32> {
        if !self.set_up {
            return None;
        }
        Some(match self.kind {
            EventKind::Race => {
                let ahead = self
                    .rivals
                    .iter()
                    .zip(b.rivals)
                    .filter(|(r, descent)| r.is_some_and(|r| r.speech_id != -1) && b.player < *descent);
                1 + ahead.count() as i32
            }
            EventKind::Trick => {
                let goal = |g: i32| f64::from(g as u32) as f32;
                let [_, gold, silver, bronze] = self.goals;
                if b.points < goal(bronze) {
                    4
                } else if b.points < goal(silver) {
                    3
                } else if b.points < goal(gold) {
                    2
                } else {
                    1
                }
            }
            EventKind::Survive | EventKind::SurviveToDeath | EventKind::Other => 1,
        })
    }

    pub fn hazard(&self, advice: super::hazard::Advice, parameter: u32, reverse_camera: bool, out: &mut Vec<Trigger>) {
        let flags = super::hazard::flags(advice, parameter, reverse_camera);
        out.push(Trigger { name: advice.trigger(), params: vec![self.pilot, self.rider, flags] });
    }

    pub fn crash(&mut self, vars: &mut Vars, start: bool, out: &mut Vec<Trigger>) {
        vars.set(id::RIDER_IS_TUMBLING, i32::from(start));
        let name = if start { "trigger_RIDER_TUMBLING_START" } else { "trigger_RIDER_TUMBLING_END" };
        out.push(Trigger { name, params: Vec::new() });
    }

    pub fn run_end(&mut self, vars: &mut Vars, end: &ssx_rules::results::RunEnd, out: &mut Vec<Trigger>) {
        vars.set(id::RACE_IS_ACTIVE, 0);
        self.finished = true;
        let gold = end.gold || (end.code == 1 && self.alive >= 1);
        let (silver, bronze, won) = (end.silver, end.bronze, end.won);
        let (result_var, flags) = match self.kind {
            _ if end.failed => (0, 0),
            EventKind::Race => {
                let var = if gold {
                    4
                } else if silver {
                    5
                } else if bronze {
                    6
                } else {
                    3
                };
                let medal_flag = if gold {
                    8
                } else if silver {
                    0x10
                } else if bronze {
                    0x20
                } else {
                    0
                };
                (var, if won { medal_flag | 0x40 } else { 4 })
            }
            EventKind::Trick => (if won { 2 } else { 1 }, if won { 1 } else { 2 }),
            _ => (0, if won { 0x40 } else { 0 }),
        };
        vars.set(id::RUN_COMPLETE_RESULT, result_var);
        if !end.failed {
            let lost = !won && matches!(self.kind, EventKind::Race | EventKind::Trick);
            self.cause = if lost { 2 } else { 1 };
        }
        if !self.run_ended {
            out.push(Trigger { name: "trigger_RUN_END", params: vec![self.pilot, self.rider, self.weather, flags] });
            self.run_ended = true;
        }
    }
}

impl SpeechGame {
    pub fn frame(
        &mut self,
        vars: &mut Vars,
        f: &SpeechFrame,
        voices_ms: (i32, i32),
        random: i32,
        out: &mut Vec<Trigger>,
    ) {
        if !f.paused {
            self.messages(vars, f);
            if f.rewind_speed != 0.0 && f.rewind_speed != 1.0 {
                self.timers.clear();
            }
            if let Some(m) = &f.weather {
                Self::weather_message(vars, m);
            }
        }
        vars.set(id::PILOT_VOICE_MILLISECONDS_REMAINING, voices_ms.0);
        vars.set(id::RIDER_VOICE_MILLISECONDS_REMAINING, voices_ms.1);
        vars.set(id::RANDOM_NUMBER, random);
        if !self.finished {
            vars.set(id::BOTS_STILL_ALIVE_DURING_RUN, self.alive);
            vars.set(id::RIDER_CURRENT_RACE_POSITION, self.race.with(|b| b.position));
            let split = if self.kind == EventKind::Race { f.split_gap as i32 } else { 0 };
            vars.set(id::RIDER_ELAPSED_SPLIT_TIME, split);
        }
        if let Some(ms) = f.race_ms.filter(|_| !self.finished) {
            vars.set(id::RIDER_CURRENT_TIME, ms);
        }
        self.race.with(|b| {
            if let Some(p) = self.race_position(b) {
                b.position = p;
            }
        });
        if !f.paused {
            vars.set(id::TRICK_POINTS_TOTAL_FOR_RUN, f.points as i32);
            vars.set(id::RIDER_SCORING_FLIGHT_DISTANCE, f.flight_distance as i32);
            if f.jumped {
                self.jump_time = f.time;
            }
            for _ in 0..f.landed {
                self.air_time = f.time - self.jump_time;
                self.jump_time = 0.0;
            }
        }
        for call in self.timers.due(f.time) {
            match call {
                Call::Intro => out.push(self.intro()),
                Call::Landing(m) => out.extend(self.trick_delayed(&m)),
                Call::RaceTime => out.push(Trigger { name: "trigger_RACE_TIME_UPDATE", params: Vec::new() }),
            }
        }
    }

    fn messages(&mut self, vars: &mut Vars, f: &SpeechFrame) {
        let pct = |x: f32| (x * 100.0) as i32;
        vars.set(id::RIDER_IS_REWINDING, i32::from(f.rewinding));
        vars.set(id::RIDER_EFFECT_TEMPERATURE, pct(f.vignette_temperature));
        vars.set(id::RIDER_EFFECT_HEALTH, pct(f.health));
        vars.set(id::RIDER_EFFECT_OXYGEN, pct(f.vignette_oxygen));
        vars.set(id::RIDER_INTERNAL_TEMPERATURE, pct(f.internal_temperature));
        vars.set(id::RIDER_EFFECT_TEMPERATURE_IS_IN_SUNLIGHT, i32::from(f.in_shade));
        let length = f.track_length;
        let (left_pct, left) = if self.finished || length <= 0.0 {
            (0, 0)
        } else {
            let q = (length - f.distance) / length;
            ((f64::from(q) * 100.0) as i32, (f64::from(length) - f64::from(f.distance)) as i32)
        };
        vars.set(id::TRACK_PERCENT_REMAINING, left_pct);
        vars.set(id::TRACK_LENGTH_REMAINING, left);
        self.race.with(|b| {
            b.player = f.distance;
            b.points = f.points;
        });
        let kmh = (f.speed * 3.6) as i32;
        vars.set(id::RIDER_CURRENT_SPEED, kmh);
        let still = if kmh == 0 { (vars.raw(id::RIDER_STANDSTILL_TIME_MS) + 33).clamp(0, 0x7FFF_FF9B) } else { 0 };
        vars.set(id::RIDER_STANDSTILL_TIME_MS, still);
        vars.set(id::RIDER_AVAILABLE_BOOST, f.boost as i32);
        vars.set(id::RIDER_BOOST_ENABLED, i32::from(f.boost_enabled));
        vars.set(id::IS_AWESOME, i32::from(f.awesome));
        let awesome_ms = if f.awesome {
            match self.awesome_since {
                Some(t) => ((f.time - t) * 1000.0) as i32,
                None => {
                    self.awesome_since = Some(f.time);
                    0
                }
            }
        } else {
            self.awesome_since = None;
            0
        };
        vars.set(id::TIME_IN_SUPER_AWESOME, awesome_ms);
        vars.set(id::RIDER_IS_IN_DEATH_STATE, i32::from(f.dead));
        vars.set(id::RIDER_IS_IN_A_TUNNEL, i32::from(f.tunnel));
        if let Some((distance, mass, speed, probe)) = f.avalanche {
            vars.set(id::AVALANCHE_DISTANCE_TO_RIDER, distance as i32);
            let (size_mass, probe_mass) = (self.tuning.avalanche_size_mass(), self.tuning.avalanche_probe_mass());
            vars.set(id::AVALANCHE_SIZE, (mass / size_mass * 100.0).min(100.0) as i32);
            vars.set(id::AVALANCHE_SPEED, (speed * 3.6) as i32);
            vars.set(id::IS_RIDING_IN_AVALANCHE, i32::from(probe_mass < probe));
            self.in_avalanche = probe_mass < probe;
        }
    }

    fn intro(&self) -> Trigger {
        if matches!(self.tutorial, 1 | 2) {
            return Trigger { name: "trigger_TUTORIAL", params: vec![1] };
        }
        match self.previous_cause {
            0 => Trigger { name: "trigger_INTRO", params: vec![self.pilot, self.rider, self.weather] },
            code => {
                let mask = if matches!(code, 1 | 2 | 0xC | 0xD) { 0 } else { death_mask(code) };
                Trigger { name: "trigger_RUN_RESTART", params: vec![self.pilot, self.rider, mask] }
            }
        }
    }

    pub fn trick_message(&mut self, vars: &mut Vars, time: f32, m: &TrickMsg) {
        let points = if m.points_captured { m.air_bank as i32 } else { 0 };
        vars.set(id::TRICK_POINTS_TOTAL_FOR_TRICK, points);
        if self.tutorial == 1 {
            return;
        }
        if time - self.jump_time > self.tuning.landing_air_time() {
            self.wingsuit_param = 0;
            self.flight_param = vars.get(id::RIDER_SCORING_FLIGHT_DISTANCE);
        }
        self.timers.cancel(|c| matches!(c, Call::Landing(_)));
        self.timers.queue(self.tuning.landing_delay(), Call::Landing(*m), time);
    }

    fn trick_delayed(&mut self, m: &TrickMsg) -> Option<Trigger> {
        if m.grind_bank > 0.0 {
            return Some(Trigger {
                name: "trigger_TRICK_GRINDING",
                params: vec![self.pilot, self.rider, m.grind_bank as i32],
            });
        }
        if m.interactions_bank != 0.0 || self.air_time <= self.tuning.landing_air_time() {
            return None;
        }
        self.air_time = 0.0;
        Some(Trigger {
            name: "trigger_RIDER_LANDING",
            params: vec![
                self.pilot,
                self.rider,
                0,
                m.air_bank as i32,
                1 + i32::from(m.bad_landing),
                self.flight_param,
                self.wingsuit_param,
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc_tuning() -> AudioTuning {
        let w = |offset: usize, v: f32| (offset, v.to_bits());
        AudioTuning::from_words(
            &[
                w(0x00, 6.0),
                w(0x08, 1.0),
                w(0x0C, 0.5),
                w(0x10, 3.0),
                w(0x14, 2.0),
                w(0x18, 2.0),
                w(0x1C, 0.01),
                w(0x24, 35.0),
            ],
            [0; 3],
        )
    }

    #[test]
    fn a_paused_frame_holds_the_messages_but_not_the_clock() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 2, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        g.event_setup(&mut vars, 0.0, 0.0);
        let still = |f: SpeechFrame, g: &mut SpeechGame, vars: &mut Vars, out: &mut Vec<Trigger>| {
            g.frame(vars, &f, (0, 0), 0, out);
            vars.raw(id::RIDER_STANDSTILL_TIME_MS)
        };
        let f = SpeechFrame { time: 1.0, ..SpeechFrame::default() };
        let s1 = still(f, &mut g, &mut vars, &mut out);
        let s2 = still(SpeechFrame { time: 1.033, paused: true, ..f }, &mut g, &mut vars, &mut out);
        assert_eq!(s1, s2, "held while paused");
        assert!(out.is_empty());
        still(SpeechFrame { time: 6.0, paused: true, ..f }, &mut g, &mut vars, &mut out);
        assert!(out.iter().any(|t| t.name == "trigger_INTRO"), "the pending intro on the audio clock");
        let s3 = still(SpeechFrame { time: 6.033, ..f }, &mut g, &mut vars, &mut out);
        assert_eq!(s3, s2 + 33, "the messages again after the pause");
    }

    #[test]
    fn the_landing_message_takes_the_air_time_from_the_jump_message() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 2, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        let f = |time, jumped, landed| SpeechFrame { time, jumped, landed, ..SpeechFrame::default() };
        g.frame(&mut vars, &f(10.0, true, 0), (0, 0), 0, &mut out);
        assert_eq!(g.jump_time, 10.0);
        g.frame(&mut vars, &f(12.5, false, 1), (0, 0), 0, &mut out);
        assert_eq!((g.air_time, g.jump_time), (2.5, 0.0));
        g.frame(&mut vars, &f(20.0, false, 1), (0, 0), 0, &mut out);
        assert_eq!((g.air_time, g.jump_time), (20.0, 0.0), "no jump: the whole clock");
        g.frame(&mut vars, &f(21.0, true, 0), (0, 0), 0, &mut out);
        g.frame(&mut vars, &SpeechFrame { paused: true, ..f(22.0, false, 1) }, (0, 0), 0, &mut out);
        assert_eq!((g.air_time, g.jump_time), (20.0, 21.0), "a paused frame holds the messages");
    }

    #[test]
    fn the_tutorials_speak_their_own_line() {
        for (t, line) in [(0, "trigger_RUN_START"), (1, "trigger_TUTORIAL"), (2, "trigger_TUTORIAL")] {
            let (mut g, mut vars, mut out) =
                (SpeechGame::new(1, 2, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
            g.tutorial = t;
            g.race_start(&mut vars, 0.0, &mut out);
            assert_eq!(out.first().map(|x| x.name), Some(line), "presentation {t}");
            assert_eq!(g.intro().name == "trigger_TUTORIAL", t != 0);
            g.trick_message(&mut vars, 1.0, &TrickMsg::default());
            let landing = g.timers.pending().any(|c| matches!(c, Call::Landing(_)));
            assert_eq!(!landing, t == 1, "the trick message at {t}");
        }
    }

    #[test]
    fn the_goals_go_to_the_pair_of_the_events_kind() {
        let read = |kind| {
            let (mut g, mut vars) = (SpeechGame::new(1, 2, 0, kind, disc_tuning()), Vars::default());
            g.goals = [93_500, 93_500, 110_000, 120_000];
            g.event_setup(&mut vars, 0.0, 0.0);
            [
                id::GOAL_RACE_TIME_TO_BEAT,
                id::GOAL_RACE_MINIMUM_TIME_TO_BEAT,
                id::GOAL_TRICK_POINTS_TOTAL_TO_BEAT,
                id::GOAL_TRICK_MINIMUM_POINTS_TO_BEAT,
            ]
            .map(|v| vars.raw(v))
        };
        assert_eq!(read(EventKind::Race), [93_500, 120_000, 0, 0]);
        assert_eq!(read(EventKind::Trick), [0, 0, 93_500, 120_000]);
        assert_eq!(read(EventKind::Survive), [0; 4]);
    }

    #[test]
    fn the_race_position_counts_the_named_rivals_further_down() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 7, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        g.rivals = [(11, 3), (12, 5), (13, -1)].map(|(audio, speech_id)| Some(Rival { audio, speech_id }));
        let frame = |distance| SpeechFrame { time: 1.0, distance, ..SpeechFrame::default() };
        g.rival_progress(11, 120.0);
        g.rival_progress(12, 80.0);
        g.rival_progress(13, 500.0);
        g.rival_progress(99, 900.0);
        g.frame(&mut vars, &frame(100.0), (0, 0), 0, &mut out);
        let fill = ALLOCATOR_FILL as i32;
        assert_eq!(g.race.with(|b| (b.rivals, b.position)), ([120.0, 80.0, 500.0], fill), "nothing before the set-up");
        assert_eq!(vars.raw(id::RIDER_CURRENT_RACE_POSITION), fill, "the allocator's fill, as in the original");
        g.event_setup(&mut vars, 1.0, 0.0);
        g.frame(&mut vars, &frame(100.0), (0, 0), 0, &mut out);
        assert_eq!(g.race.with(|b| b.position), 2, "the third rival's character has no speech id");
        assert_eq!(vars.raw(id::RIDER_CURRENT_RACE_POSITION), fill, "the variable a frame behind");
        g.frame(&mut vars, &frame(130.0), (0, 0), 0, &mut out);
        assert_eq!(vars.raw(id::RIDER_CURRENT_RACE_POSITION), 2);
        assert_eq!(g.race.with(|b| b.position), 1);
        g.rival_progress(12, f32::NAN);
        g.rival_progress(11, 130.0);
        assert_eq!(g.race.with(|b| g.race_position(b)), Some(1), "equal or NaN is not ahead");
        g.rivals_removed();
        g.rival_progress(11, 1000.0);
        assert_eq!(g.race.with(|b| (b.rivals[0], g.race_position(b))), (130.0, Some(1)), "free slots: kept, not read");
    }

    #[test]
    fn the_trick_position_is_the_medal_band_of_the_points() {
        let mut g = SpeechGame::new(1, 7, 0, EventKind::Trick, disc_tuning());
        g.goals = [0, 30_000, 20_000, 10_000];
        g.event_setup(&mut Vars::default(), 0.0, 0.0);
        let at = |g: &SpeechGame, points| g.race_position(&RaceBlock { points, ..RaceBlock::default() });
        let bands = [9_999.0, 10_000.0, 19_999.5, 20_000.0, 29_999.0, 30_000.0, f32::NAN];
        assert_eq!(bands.map(|p| at(&g, p)), [4, 3, 3, 2, 2, 1, 1].map(Some));
        g.goals[3] = -1;
        assert_eq!(at(&g, 1.0e9), Some(4), "a negative goal reads as 4 294 967 295");
        for kind in [EventKind::Survive, EventKind::SurviveToDeath, EventKind::Other] {
            let mut g = SpeechGame::new(1, 7, 0, kind, disc_tuning());
            g.event_setup(&mut Vars::default(), 0.0, 0.0);
            assert_eq!(at(&g, 0.0), Some(1), "{kind:?}");
        }
    }

    #[test]
    fn the_weather_message_writes_wind_and_precipitation_and_their_highest() {
        let mut vars = Vars::default();
        let read = |vars: &Vars| {
            [
                id::WIND_SPEED,
                id::WIND_SPEED_MAX_THIS_RUN,
                id::PRECIPITATION_INTENSITY,
                id::PRECIPITATION_INTENSITY_MAX_THIS_RUN,
            ]
            .map(|v| vars.get(v))
        };
        assert_eq!(read(&vars), [0; 4]);
        SpeechGame::weather_message(&mut vars, &WeatherMsg { wind_speed: 0.759, precipitation: 0.5 });
        assert_eq!(read(&vars), [75, 75, 50, 50]);
        SpeechGame::weather_message(&mut vars, &WeatherMsg { wind_speed: 0.2, precipitation: 1.0 });
        assert_eq!(read(&vars), [20, 75, 100, 100]);
        SpeechGame::weather_message(&mut vars, &WeatherMsg { wind_speed: f32::NAN, precipitation: -0.019 });
        assert_eq!(read(&vars), [i32::MIN, 75, -1, 100]);
    }

    #[test]
    fn the_weather_message_waits_out_a_pause() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 7, 2, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        let weather = Some(WeatherMsg { wind_speed: 0.3, precipitation: 0.6 });
        let paused = SpeechFrame { time: 1.0, paused: true, weather, ..SpeechFrame::default() };
        g.frame(&mut vars, &paused, (0, 0), 0, &mut out);
        assert_eq!((vars.get(id::WIND_SPEED), vars.get(id::PRECIPITATION_INTENSITY)), (0, 0));
        g.frame(&mut vars, &SpeechFrame { time: 1.033, paused: false, ..paused }, (0, 0), 0, &mut out);
        assert_eq!((vars.get(id::WIND_SPEED), vars.get(id::PRECIPITATION_INTENSITY)), (30, 60));
    }

    fn names(out: &[Trigger]) -> Vec<&'static str> {
        out.iter().map(|t| t.name).collect()
    }

    #[test]
    fn a_collision_counts_and_speaks_by_its_impact_side_and_material() {
        let (mut g, mut vars) = (SpeechGame::new(1, 7, 0, EventKind::Race, disc_tuning()), Vars::default());
        let hit = |impact, side, material| CollisionMsg { impact, side, material };
        let mut run = |m: CollisionMsg| {
            let mut out = Vec::new();
            g.collision(&mut vars, &m, &mut out);
            (out.first().map(|t| t.params.clone()), vars.raw(id::RIDER_CUMULATIVE_COLLISIONS))
        };
        assert_eq!(run(hit(0.009, 3, None)), (None, 0), "below the least impact");
        assert_eq!(run(hit(0.01, 3, None)), (Some(vec![1, 7, 2, -1, -1]), 1), "from the least impact on, no material");
        assert_eq!(run(hit(5.0, 1, Some(0x11))), (None, 2), "side 1 counts, silently");
        assert_eq!(run(hit(5.0, 4, Some(0x12))), (Some(vec![1, 7, 1, -1, -1]), 3), "a tree");
        assert_eq!(run(hit(5.0, 4, Some(0x16))), (None, 4), "a branch counts, silently");
        assert_eq!(run(hit(5.0, 2, Some(0x1A))), (None, 4), "the flare's material: neither");
        assert_eq!(run(hit(5.0, 2, Some(0x14))), (Some(vec![1, 7, 2, -1, -1]), 5), "between the tree ranges: type 2");
        assert_eq!(run(hit(f32::NAN, 2, None)), (None, 5), "a NaN impact fails the ordered test");
    }

    #[test]
    fn the_collision_side_is_the_largest_axis_and_its_sign() {
        assert_eq!(impact_side([0.0, 2.0, 0.0], false), 1);
        assert_eq!(impact_side([0.0, -2.0, 0.0], false), 2);
        assert_eq!(impact_side([3.0, -2.0, 0.0], false), 3);
        assert_eq!(impact_side([-3.0, 2.0, 1.0], false), 4);
        assert_eq!(impact_side([1.0, 0.0, 4.0], false), 5);
        assert_eq!(impact_side([1.0, 0.0, -4.0], false), 6);
        assert_eq!(impact_side([2.0, 2.0, 2.0], false), 1, "a tie keeps y");
        assert_eq!(impact_side([0.0, 0.0, 0.0], false), 2, "no velocity: y not positive");
        assert_eq!(impact_side([0.0, 0.0, 4.0], true), 2, "the board particle");
    }

    #[test]
    fn a_pass_is_a_sign_change_of_the_lead_past_one_metre() {
        assert_eq!(passing_side(0.5, 0.0), (None, 0.0));
        assert_eq!(passing_side(3.0, 0.0), (None, 3.0), "the first value arms it");
        assert_eq!(passing_side(-0.9, 3.0), (None, 3.0), "within the metre: kept");
        assert_eq!(passing_side(-1.5, 3.0), (Some(2), -1.5), "the player passed");
        assert_eq!(passing_side(-4.0, -1.5), (None, -4.0));
        assert_eq!(passing_side(2.0, -4.0), (Some(1), 2.0), "the rival passed");
        assert_eq!(passing_side(f32::NAN, 2.0), (None, 2.0));
    }

    #[test]
    fn a_pass_speaks_the_rivals_slot_and_speech_id() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 7, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        for audio in [11, 12, 13, 14] {
            g.rival_joined(audio, 0xABCD);
        }
        assert_eq!(g.alive, 4);
        g.race_start(&mut vars, 0.0, &mut out);
        assert_eq!(vars.raw(id::BOTS_TOTAL_AT_START), 4);
        out.clear();
        let pass = |rival, side, distance| PassingMsg { rival, side, distance };
        g.passing(&pass(12, 2, 34.9), &mut out);
        assert_eq!(
            out.first().map(|t| (t.name, t.params.clone())),
            Some(("trigger_RACE_PASSING_OPPONENT", vec![1, 7, -1, 3, 1]))
        );
        out.clear();
        g.passing(&pass(13, 1, 0.0), &mut out);
        assert_eq!(out.first().map(|t| t.params.clone()), Some(vec![1, 7, -1, 4, 2]));
        out.clear();
        g.passing(&pass(11, 2, 35.0), &mut out);
        g.passing(&pass(14, 2, 1.0), &mut out);
        g.passing(&pass(11, 0, 1.0), &mut out);
        assert!(out.is_empty(), "too far, no slot, no side");
        g.rivals_removed();
        g.passing(&pass(11, 2, 1.0), &mut out);
        assert!(out.is_empty() && g.alive == 0);
    }

    #[test]
    fn a_splits_time_update_is_delayed_and_dropped_by_a_rewind_or_a_restart() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 7, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        let frame = |time, rewind_speed| SpeechFrame { time, rewind_speed, ..SpeechFrame::default() };
        g.split(10.0);
        g.frame(&mut vars, &frame(10.99, 1.0), (0, 0), 0, &mut out);
        assert!(out.is_empty(), "a normal speed keeps it");
        g.frame(&mut vars, &frame(11.0, 0.0), (0, 0), 0, &mut out);
        assert_eq!(names(&out), ["trigger_RACE_TIME_UPDATE"]);
        assert!(out[0].params.is_empty());
        out.clear();
        g.split(20.0);
        g.frame(&mut vars, &frame(20.5, 0.5), (0, 0), 0, &mut out);
        g.frame(&mut vars, &frame(22.0, 0.0), (0, 0), 0, &mut out);
        assert!(out.is_empty(), "the rewind dropped it");
        g.split(30.0);
        g.restart();
        g.frame(&mut vars, &frame(32.0, 0.0), (0, 0), 0, &mut out);
        assert!(out.is_empty(), "the restart dropped it");
    }

    #[test]
    fn the_split_time_variable_is_the_races_gap() {
        for (kind, want) in [(EventKind::Race, -1234), (EventKind::Trick, 0)] {
            let (mut g, mut vars, mut out) =
                (SpeechGame::new(1, 7, 0, kind, disc_tuning()), Vars::default(), Vec::new());
            let f = SpeechFrame { time: 1.0, split_gap: -1234.9, ..SpeechFrame::default() };
            g.frame(&mut vars, &f, (0, 0), 0, &mut out);
            assert_eq!(vars.raw(id::RIDER_ELAPSED_SPLIT_TIME), want, "{kind:?}");
        }
    }

    #[test]
    fn a_restart_hands_the_attempts_end_to_the_next_intro() {
        let (mut g, mut vars, mut out) =
            (SpeechGame::new(1, 7, 0, EventKind::Race, disc_tuning()), Vars::default(), Vec::new());
        assert_eq!(g.intro().name, "trigger_INTRO");
        g.race_start(&mut vars, 0.0, &mut out);
        g.restart();
        assert_eq!(g.previous_cause, 1, "a restart before any end");
        assert_eq!((g.intro().name, g.intro().params), ("trigger_RUN_RESTART", vec![1, 7, 0]));
        let c = DeathCauses { health: true, ..DeathCauses::default() };
        g.death(&mut vars, &c, &mut out);
        g.restart();
        assert_eq!(g.previous_cause, 4);
        assert_eq!(g.intro().params, [1, 7, 0xC]);
        g.event_setup(&mut vars, 0.0, 0.0);
        assert_eq!(vars.raw(id::PREVIOUS_DEATH_REASON), 4);
        out.clear();
        g.race_start(&mut vars, 6.0, &mut out);
        assert_eq!(names(&out), ["trigger_RUN_START"]);
    }
}
