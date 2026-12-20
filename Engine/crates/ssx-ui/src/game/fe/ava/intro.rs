use crate::game::fe::menus::boot;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd, screens};

pub const AUTO_START_S: f64 = 1.5;
pub const MUSIC_S: f64 = 5.0;
pub const MIN_SHOWN_S: f64 = 5.0;
pub const FADE_S: f64 = 0.5;
pub const MENU_WAIT_S: f64 = 10.0;
pub const PLAYER_LAG_S: f64 = 1.0;
const EPS: f64 = 1e-9;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Waiting,
    Playing,
    Started,
    Fading(f64),
    Done,
}

#[derive(Clone, Debug, Default)]
pub struct Intro {
    pub on: bool,
    phase: Phase,
    time: f64,
    since_start: f64,
    player: Option<f64>,
    failed: Option<String>,
    held_sound: Option<i32>,
}

impl Intro {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn covers(&self) -> bool {
        self.on && matches!(self.phase, Phase::Playing | Phase::Started | Phase::Fading(_))
    }

    pub fn alpha(&self) -> f32 {
        match self.phase {
            Phase::Playing | Phase::Started if self.on => 1.0,
            Phase::Fading(t) if self.on => (1.0 - t / FADE_S).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    pub fn holds_music(&self) -> bool {
        self.on
            && self.failed.is_none()
            && match self.phase {
                Phase::Playing => true,
                Phase::Started => self.clock() + EPS < MUSIC_S,
                _ => false,
            }
    }

    pub fn holds_start(&self) -> bool {
        self.covers()
    }

    pub fn player_time(&mut self, t: f64) {
        if matches!(self.phase, Phase::Playing | Phase::Started) && t.is_finite() {
            self.player = Some(t);
        }
    }

    pub fn player_failed(&mut self, why: &str) {
        if self.failed.is_none() {
            self.failed = Some(why.to_string());
        }
    }

    fn clock(&self) -> f64 {
        self.player.map_or(self.time, |p| p.max(self.time - PLAYER_LAG_S))
    }

    fn due(&self) -> Option<String> {
        match self.player {
            Some(p) if p >= AUTO_START_S => Some(format!("the intro's picture at {p:.2} s")),
            Some(p) if self.time + EPS >= AUTO_START_S + PLAYER_LAG_S => {
                Some(format!("the intro's picture lags ({p:.2} s at {:.2} s of the front end's clock)", self.time))
            }
            None if self.time + EPS >= AUTO_START_S => {
                Some(format!("{:.2} s of the front end's clock (no picture of the intro yet)", self.time))
            }
            _ => None,
        }
    }
}

// PORT(choice): the port plays its own intro (`Engine/assets/branding/project-avalanche-intro.webm`, 7.0 s) where the
// start screen would wait for START, starts the boot flow itself 1.5 s into it (`A_BootStart` without a device: the
// keyboard's sign-in, device 4, the port choice in `boot::action`) so that the menu is up long before the hand-over,
// holds the front end's music until 5.0 s (the transition state, as under a movie; then the game's chain fades it in:
// `UnpauseMusic` 10 frames later, the menu's music event), shows it 5.0 s at least and gives way to the menu from
// there (the movie fades itself to black from 5.5 s), and runs no attract timer; the user's decisions of 2026-12-19
// (the player does not need to press START; the menu music with the hand-over) and 2026-12-20 (the 7 s intro, the
// fade at 5 s). The console's start screen (`BootLogoPressStart`, provider
// `bootflow` 0x8260DE30: activation 0x8260DBD0, `A_BootStart` 0x8260DD48 → 0x8260D9D0) waits for START, and its update
// 0x8260DAD8 plays the attract movie `intromovie` after 30 s (+0xA4 = 0x41F00000).
pub fn attract(fe: &mut FrontEnd) -> bool {
    let i = &mut fe.ava.intro;
    if !i.on {
        return false;
    }
    match i.phase {
        Phase::Waiting => {
            i.phase = Phase::Playing;
            i.time = 0.0;
            fe.note("the Project Avalanche intro plays (the start screen waits under it; no attract timer)");
            true
        }
        Phase::Playing | Phase::Started | Phase::Fading(_) => true,
        Phase::Done => false,
    }
}

pub const PRESS_START_SHOW: i32 = 47;
pub const MENU_READY: i32 = 46;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Play,
    Hide,
    Hold,
}

// PORT(choice): while the port's intro covers the front end, two of the game's UI sounds are not played as they are
// asked for. The start screen's `press_start_show` (47, its view's `A_AudioPlaySFX` as the START prompt appears, 0.04 s
// into the intro, before the boot flow starts) is not played: the prompt it announces is never seen, and it fell on the
// intro's own sound. The main menu's `eg_ready_select` (46, as its views come in under the intro after the automatic
// start, 2.4–2.6 s into the intro) is held and played at the hand-over (from 5.0 s), when the menu is seen. The
// console shows the start screen and the menu and plays both as they come in (play-sound 0x824048E0 → message
// 0xA80A89B7 {id}).
pub fn sound(fe: &FrontEnd, id: i32) -> Sound {
    let i = &fe.ava.intro;
    match i.phase {
        _ if !i.on => Sound::Play,
        Phase::Playing if id == PRESS_START_SHOW && fe.screen == screens::id::BOOT => Sound::Hide,
        Phase::Started if id == MENU_READY => Sound::Hold,
        _ => Sound::Play,
    }
}

pub fn hold_sound(fe: &mut FrontEnd, id: i32) {
    fe.ava.intro.held_sound = Some(id);
}

fn give_way(fe: &mut FrontEnd, why: String) {
    fe.ava.intro.phase = Phase::Fading(0.0);
    fe.note(why);
    if let Some(id) = fe.ava.intro.held_sound.take() {
        fe.play_sound(id);
    }
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv, dt: f64, menu_up: bool) {
    let i = &mut fe.ava.intro;
    if !i.on {
        return;
    }
    let dt = dt.max(0.0);
    match i.phase {
        Phase::Done => {}
        Phase::Waiting => {
            if boot::flow_started(env.values) {
                i.phase = Phase::Done;
                fe.note("the boot flow started before the Project Avalanche intro began: no intro");
            }
        }
        Phase::Playing => {
            i.time += dt;
            if boot::flow_started(env.values) {
                i.phase = Phase::Started;
                let t = i.time;
                fe.note(format!("the boot flow started by a press {t:.2} s into the Project Avalanche intro"));
            } else if let Some(why) = i.failed.clone() {
                start(fe, env, &format!("the intro does not play ({why}): at once"));
            } else if let Some(why) = i.due() {
                start(fe, env, &why);
            }
        }
        Phase::Started => {
            i.time += dt;
            i.since_start += dt;
            let shown = i.clock() + EPS >= MIN_SHOWN_S || i.failed.is_some();
            if shown && menu_up {
                let (t, fe_t) = (i.clock(), i.time);
                give_way(
                    fe,
                    format!(
                        "the menu is up: the Project Avalanche intro gives way at {t:.2} s ({fe_t:.2} s of the front \
                         end's clock)"
                    ),
                );
            } else if i.since_start + EPS >= MENU_WAIT_S {
                give_way(
                    fe,
                    format!("no menu {MENU_WAIT_S:.0} s after the start: the Project Avalanche intro gives way"),
                );
            }
        }
        Phase::Fading(t) => {
            let t = t + dt;
            if t + EPS >= FADE_S {
                i.phase = Phase::Done;
                fe.note("the Project Avalanche intro is over");
            } else {
                i.phase = Phase::Fading(t);
            }
        }
    }
}

fn start(fe: &mut FrontEnd, env: &mut FeEnv, why: &str) {
    fe.ava.intro.phase = Phase::Started;
    fe.ava.intro.since_start = 0.0;
    fe.note(format!("the Project Avalanche intro starts the boot flow: {why}"));
    fe.action(env, "bootflow", "A_BootStart", &ActionParam::number(f64::NAN));
}

#[cfg(test)]
mod tests;
