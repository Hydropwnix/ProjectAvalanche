use std::sync::Arc;

use ssx_audio::sfx::intro::{self as player, Shared, Timeline};

use crate::game::fe::menus::boot;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd, screens};
use crate::game::values::UiValues;

pub const AUTO_START_S: f64 = 1.5;
pub const TITLE_WAIT_S: f64 = 10.0;
pub const HOLD_LIMIT_S: f64 = 120.0;
pub const DONE_WAIT_S: f64 = 10.0;
pub const FADE_S: f64 = 0.5;
pub const PLAYER_LAG_S: f64 = 1.0;
pub const LONGEST_S: f64 = AUTO_START_S + PLAYER_LAG_S + HOLD_LIMIT_S + DONE_WAIT_S + FADE_S;
pub const SHORT_FADE_END_S: f64 = 6.78;
pub const SHORT_FADE_S: f64 = 1.68;
const EPS: f64 = 1e-9;
const MODEL_BLOCK: u64 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Waiting,
    Playing,
    Started,
    Ready,
    Fading(Fade),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fade {
    Sound,
    Plain { t: f64, from: f32 },
}

#[derive(Clone, Debug, Default)]
struct Model {
    shared: Arc<Shared>,
    timeline: Timeline,
}

impl Model {
    fn advance(&mut self, t: f64) {
        let target = (t.max(0.0) * f64::from(player::RATE)) as u64;
        while self.timeline.rendered() + MODEL_BLOCK <= target {
            self.timeline.advance(MODEL_BLOCK as usize, self.shared.is_loaded());
            self.shared.publish(0, &self.timeline);
        }
    }

    fn seconds(&self) -> f64 {
        self.timeline.rendered() as f64 / f64::from(player::RATE)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Intro {
    pub on: bool,
    phase: Phase,
    title: bool,
    time: f64,
    since_start: f64,
    since_ready: f64,
    host: Option<Arc<Shared>>,
    model: Model,
    player: Option<f64>,
    failed: Option<String>,
    held_sound: Option<i32>,
    ready_at: Option<f64>,
}

impl Intro {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn covers(&self) -> bool {
        self.on && matches!(self.phase, Phase::Playing | Phase::Started | Phase::Ready | Phase::Fading(_))
    }

    pub fn alpha(&self) -> f32 {
        match self.phase {
            Phase::Playing | Phase::Started if self.on => 1.0,
            Phase::Ready if self.on => self.sound_alpha(),
            Phase::Fading(Fade::Sound) if self.on => self.sound_alpha(),
            Phase::Fading(Fade::Plain { t, from }) if self.on => from * (1.0 - t / FADE_S).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    fn sound_alpha(&self) -> f32 {
        let t = self.clock();
        let shared = self.sound();
        match shared.path() {
            player::PATH_SHORT => smoothstep((SHORT_FADE_END_S - t) / SHORT_FADE_S),
            player::PATH_LONG => match shared.release_at() {
                Some(at) => {
                    let rate = f64::from(player::RATE);
                    1.0 - smoothstep((t - at as f64 / rate) / (f64::from(player::RELEASE - 1) / rate))
                }
                None => 1.0,
            },
            _ => 1.0,
        }
    }

    fn sound_end(&self) -> Option<f64> {
        let shared = self.sound();
        let rate = f64::from(player::RATE);
        match shared.path() {
            player::PATH_SHORT => Some(f64::from(player::ORIGINAL_END) / rate),
            player::PATH_LONG => shared.release_at().map(|at| (at + u64::from(player::RELEASE)) as f64 / rate),
            _ => None,
        }
    }

    pub fn holds_music(&self) -> bool {
        self.on && self.failed.is_none() && matches!(self.phase, Phase::Playing | Phase::Started | Phase::Ready)
    }

    pub fn holds_start(&self) -> bool {
        self.covers()
    }

    pub fn attach(&mut self, shared: Option<Arc<Shared>>) {
        if let Some(s) = &shared
            && self.is_loaded()
        {
            s.loaded();
        }
        if shared.is_none() {
            self.player = None;
        }
        self.host = shared;
    }

    pub fn player_time(&mut self, t: f64) {
        if self.host.is_some() && self.covers() && t.is_finite() {
            self.player = Some(t);
        }
    }

    pub fn player_failed(&mut self, why: &str) {
        if self.failed.is_none() {
            self.failed = Some(why.to_string());
        }
    }

    // PORT(choice): a test option sets when the game counts as ready for the intro's sound, so the runs can take the
    // composed mix's path or hold it for a minute whatever the boot takes on the test machine. The console has no
    // intro of the port's.
    pub fn ready_at(&mut self, t: f64) {
        if t.is_finite() {
            self.ready_at = Some(t.max(0.0));
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.model.shared.is_loaded()
    }

    pub fn clock(&self) -> f64 {
        self.player.unwrap_or(self.time)
    }

    fn sound(&self) -> &Shared {
        self.host.as_deref().unwrap_or(&self.model.shared)
    }

    fn due(&self) -> Option<String> {
        if self.host.is_none() {
            return (self.time + EPS >= AUTO_START_S)
                .then(|| format!("{:.2} s of the front end's clock (the host plays no sound)", self.time));
        }
        match self.player {
            Some(p) if p >= AUTO_START_S => Some(format!("the intro's sound at {p:.2} s")),
            _ if self.time + EPS >= AUTO_START_S + PLAYER_LAG_S => Some(format!(
                "the intro's sound lags ({:.2} s at {:.2} s of the front end's clock)",
                self.player.unwrap_or(0.0),
                self.time
            )),
            _ => None,
        }
    }
}

fn smoothstep(x: f64) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)) as f32
}

// PORT(choice): with the port's layer the game starts with the port's own intro (its picture drawn live by the host,
// its sound its author's player: 7.0 s, longer while the boot runs) and never with the disc's boot movie: the start
// hands the UI table the launch data of the game's restart after a sign-out (`BOOT_SkipIntro`, UI 0x31; the update's
// 0x35), so the boot logo's activation (0x8260DBD0; the update's 0x825DC3A0) takes its decoded branch without the
// movie (the screen listening, the attract timer armed, and in the update `dp_boot_esrb_ready` published at once), and
// the title update's notice (its 1 s, `A_BootESRBStart`, `go_to_title_screen`) and the start screen come up under the
// intro; the user's decision of 2026-12-27 ("Fully remove the original intro even in background. what the original
// intro does in the background now our intro does"). The console's start has no launch data: the activation asks for
// `boot_movie_eng` (`FLOW_PlayMovie`, message 0x079F8094, its stop byte cleared: it cannot be stopped), during which
// the FE manager's providers and the views stand still (0x8237E550), then the notice, then the start screen; only its
// restart after a sign-out (`XamLoaderSetLaunchData` of 1 at 0x82366F64) skips the movie.
pub fn turn_on(fe: &mut FrontEnd, values: &mut UiValues) {
    boot::set_launch_data(values);
    fe.ava.intro.on = true;
    if !fe.movie_queued() {
        begin(fe);
    }
}

fn begin(fe: &mut FrontEnd) {
    let i = &mut fe.ava.intro;
    if i.phase == Phase::Waiting {
        i.phase = Phase::Playing;
        i.time = 0.0;
        fe.note("the Project Avalanche intro plays (the boot runs under it: the notice, the start screen)");
    }
}

// PORT(choice): the start screen under the port's intro starts the boot flow itself 1.5 s into the intro once it
// listens (`A_BootStart` without a device: the keyboard's sign-in, device 4, the port choice in `boot::action`), the
// menu that follows (up at about 4 s in the window) calls the game ready for the intro's sound, which then goes to its
// end — the composed 7 s when ready by 3.57 s, else its long mix released over 1.5 s from 5.5 s at the earliest —, the
// intro's picture fades with it, the front end's music is held until that hand-over begins (the transition state, as
// under a movie; then the game's chain fades it in over the intro's last sound: `UnpauseMusic` 10 frames later, the
// menu's music event), and the start
// screen runs no attract timer; the user's decisions of 2026-12-19 (the player does not need to press START; the menu
// music with the hand-over), 2026-12-20 (the 7 s intro) and 2026-12-27 (the intro first, the boot under it; its sound
// held while a load takes longer). The console's start screen (`BootLogoPressStart`, provider `bootflow` 0x8260DE30:
// activation 0x8260DBD0, `A_BootStart` 0x8260DD48 → 0x8260D9D0) waits for START, and its update 0x8260DAD8 plays the
// attract movie `intromovie` after 30 s (+0xA4 = 0x41F00000).
pub fn attract(fe: &mut FrontEnd) -> bool {
    if !fe.ava.intro.on {
        return false;
    }
    if !fe.ava.intro.title {
        fe.ava.intro.title = true;
        let t = fe.ava.intro.time;
        fe.note(format!("the start screen listens {t:.2} s into the Project Avalanche intro (no attract timer)"));
    }
    true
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
// start, 2.4–2.6 s into the intro) is held and played at the hand-over, as the intro's picture begins to fade over the
// menu (the user's look of 2026-12-20). The
// console shows the start screen and the menu and plays both as they come in (play-sound 0x824048E0 → message
// 0xA80A89B7 {id}).
pub fn sound(fe: &FrontEnd, id: i32) -> Sound {
    let i = &fe.ava.intro;
    match i.phase {
        _ if !i.on => Sound::Play,
        Phase::Playing if id == PRESS_START_SHOW && fe.screen == screens::id::BOOT => Sound::Hide,
        Phase::Started | Phase::Ready if id == MENU_READY => Sound::Hold,
        _ => Sound::Play,
    }
}

pub fn hold_sound(fe: &mut FrontEnd, id: i32) {
    fe.ava.intro.held_sound = Some(id);
}

fn ready(fe: &mut FrontEnd, why: String) {
    let i = &mut fe.ava.intro;
    i.phase = Phase::Ready;
    i.since_ready = 0.0;
    i.model.shared.loaded();
    if let Some(host) = &i.host {
        host.loaded();
    }
    fe.note(why);
}

fn give_way(fe: &mut FrontEnd, fade: Fade, why: String) {
    fe.ava.intro.phase = Phase::Fading(fade);
    fe.note(why);
    if let Some(id) = fe.ava.intro.held_sound.take() {
        fe.play_sound(id);
    }
}

fn finish(fe: &mut FrontEnd, why: String) {
    fe.ava.intro.phase = Phase::Done;
    fe.note(why);
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv, dt: f64, menu_up: bool) {
    let i = &mut fe.ava.intro;
    if !i.on {
        return;
    }
    let dt = dt.max(0.0);
    if matches!(i.phase, Phase::Playing | Phase::Started | Phase::Ready | Phase::Fading(_)) {
        i.time += dt;
        i.model.advance(i.time);
        if i.host.is_none() {
            i.player = Some(i.model.seconds());
        }
    }
    match i.phase {
        Phase::Done => {}
        Phase::Waiting => {
            if boot::flow_started(env.values) {
                i.phase = Phase::Done;
                fe.note("the boot flow started before the Project Avalanche intro began: no intro");
            } else if !fe.movie_queued() {
                begin(fe);
            }
        }
        Phase::Playing => {
            if boot::flow_started(env.values) {
                i.phase = Phase::Started;
                i.since_start = 0.0;
                let t = i.time;
                fe.note(format!("the boot flow started by a press {t:.2} s into the Project Avalanche intro"));
            } else if !i.title {
                if i.time + EPS >= TITLE_WAIT_S {
                    let why = format!("no start screen {TITLE_WAIT_S:.0} s into the Project Avalanche intro");
                    ready(fe, format!("{why}: the game is called ready"));
                }
            } else if let Some(why) = i.failed.clone() {
                start(fe, env, &format!("the intro's picture cannot be drawn ({why}): at once"));
            } else if let Some(why) = i.due() {
                start(fe, env, &why);
            }
        }
        Phase::Started => {
            i.since_start += dt;
            let (t, fe_t) = (i.clock(), i.time);
            if let Some(at) = i.ready_at.filter(|_| i.failed.is_none()) {
                if t + EPS >= at {
                    ready(fe, format!("the game is called ready at {t:.2} s of the intro (the test run's {at:.2} s)"));
                } else if i.since_start + EPS >= HOLD_LIMIT_S {
                    ready(fe, format!("no menu {HOLD_LIMIT_S:.0} s after the start: the game is called ready"));
                }
            } else if menu_up && i.failed.is_some() {
                let why = format!("the menu is up at {fe_t:.2} s of the front end's clock (no picture)");
                ready(fe, why.clone());
                give_way(fe, Fade::Plain { t: 0.0, from: 1.0 }, format!("{why}: the intro gives way"));
            } else if menu_up {
                ready(
                    fe,
                    format!(
                        "the menu is up: the game is ready at {t:.2} s of the intro ({fe_t:.2} s of the front end's clock)"
                    ),
                );
            } else if i.since_start + EPS >= HOLD_LIMIT_S {
                ready(fe, format!("no menu {HOLD_LIMIT_S:.0} s after the start: the game is called ready"));
            }
        }
        Phase::Ready => {
            i.since_ready += dt;
            let t = i.clock();
            let shared = i.sound();
            let rate = f64::from(player::RATE);
            let from = match shared.path() {
                player::PATH_SHORT => Some(SHORT_FADE_END_S - SHORT_FADE_S),
                player::PATH_LONG => shared.release_at().map(|at| at as f64 / rate),
                _ => None,
            };
            let path = if shared.path() == player::PATH_SHORT { "the composed mix" } else { "the long mix's release" };
            if from.is_some_and(|from| t + EPS >= from) || shared.done() {
                give_way(
                    fe,
                    Fade::Sound,
                    format!("the Project Avalanche intro gives way with its sound at {t:.2} s ({path})"),
                );
            } else if i.since_ready + EPS >= DONE_WAIT_S {
                let why = format!("its sound did not end {DONE_WAIT_S:.0} s after the game was ready");
                let from = i.sound_alpha();
                give_way(fe, Fade::Plain { t: 0.0, from }, format!("the Project Avalanche intro gives way: {why}"));
            }
        }
        Phase::Fading(Fade::Sound) => {
            i.since_ready += dt;
            let alpha = i.sound_alpha();
            let t = i.clock();
            if alpha <= 0.0 && i.sound_end().is_some_and(|end| t + EPS >= end) {
                finish(fe, format!("the Project Avalanche intro is over at {t:.2} s (its sound's last frame heard)"));
            } else if i.since_ready + EPS >= DONE_WAIT_S {
                let why = format!("its sound did not end {DONE_WAIT_S:.0} s after the game was ready");
                give_way(
                    fe,
                    Fade::Plain { t: 0.0, from: alpha },
                    format!("the Project Avalanche intro gives way: {why}"),
                );
            }
        }
        Phase::Fading(Fade::Plain { t, from }) => {
            let t = t + dt;
            if t + EPS >= FADE_S {
                finish(fe, "the Project Avalanche intro is over".to_string());
            } else {
                i.phase = Phase::Fading(Fade::Plain { t, from });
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
